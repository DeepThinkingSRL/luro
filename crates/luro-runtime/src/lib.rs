//! Lightweight standalone game runtime (zero editor UI code).
//!
//! Supports:
//! - Headless deterministic smoke testing (`run_headless_smoke_test`) for CI & AI Director Quality Gates
//! - `.lpak` compressed game bundle packing & loading with SHA-256 verification
//! - Native standalone `winit` + `wgpu` window player (`run_standalone_window`) for Steam & Desktop builds

pub mod cdn_packs;
pub mod cooker;
pub mod mods;
pub mod steam;
pub mod telemetry;
pub mod wasm;

pub use cdn_packs::{
    pack_modular_lpak_v3, sha256_hex, CdnPackCache, CdnSyncReport, ContentManifestV3,
    ContentPackKind, ContentPackRecord,
};
pub use cooker::{
    cook_and_export, inspect_lpak_index, CookReport, ExportTarget, StreamingChunkEntry,
    StreamingLpakIndex,
};
pub use luro_net::{
    coop_color_for_peer, AuthoritativeMatchServer, ClientWireMessage, LanBrowser,
    LanDiscoveredHost, LiveMatchRoom, MatchRoomConfig, MatchWsClient, NetEnemyState, NetLaunchMode,
    NetPlayerState, NetProjectileState, NetSession, NetworkRole, PlatformApiClient,
    ReconnectPolicy, ServerWireMessage,
};
pub use mods::{load_workshop_mods, ModLoadReport};
pub use steam::{SteamPlatform, SteamProfileState};
pub use telemetry::{ClientTelemetryTracker, TelemetryReport};
pub use wasm::{WebFrameSummary, WebRuntimeBridge};

use glam::{Quat, Vec3};
use luro_audio::{AmbientMusicMood, AudioEngine, ProceduralSfxPreset};
use luro_core::{
    EntityBlueprint, EventBus, GameClock, LuroWorld, MeshComponent, SceneDocument, SceneMode,
    StableId, Tag, Transform3D, UiWidgetKind,
};
use luro_input::{HardwareGamepadPoller, InputMap, InputSource, InputState};
use luro_physics::PhysicsWorld;
use luro_render::{
    EditableTerrain, FrameStats, GpuHudRenderer, HeadlessRenderer, RenderBackend, RenderError,
    RenderOverlayOptions, StandaloneHudState, ViewportCamera, WgpuSceneRenderer,
};
use luro_scripting::{SandboxPolicy, ScriptError, ScriptHost};
use luro_stdlib::{GamePlayStatus, StdlibRuntimeState};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use thiserror::Error;
use uuid::Uuid;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{Window, WindowId};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("Render error: {0}")]
    Render(#[from] RenderError),
    #[error("Script error: {0}")]
    Script(#[from] ScriptError),
    #[error("Bundle I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Bundle ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Scene error: {0}")]
    Scene(#[from] luro_core::SceneError),
    #[error("Windowing error: {0}")]
    Window(String),
    #[error("Network error: {0}")]
    Net(#[from] luro_net::NetError),
}

/// Serializable player save slot persisted through Steam Cloud (or local mirror).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SaveGameSlot {
    pub scene_name: String,
    pub score: u32,
    pub collected_count: u32,
    pub enemies_defeated: u32,
    pub player_hp: f32,
    pub player_position: [f32; 3],
}

pub struct LuroRuntime {
    pub world: LuroWorld,
    pub clock: GameClock,
    pub events: EventBus,
    pub physics: PhysicsWorld,
    pub terrain: EditableTerrain,
    terrain_dirty: bool,
    pub input: InputState,
    pub gamepad: HardwareGamepadPoller,
    pub audio: AudioEngine,
    pub scripts: ScriptHost,
    pub stdlib: StdlibRuntimeState,
    pub camera: ViewportCamera,
    pub steam: SteamPlatform,
    pub loaded_mods: ModLoadReport,
    pub net: Option<NetSession>,
    pub cinematic_time: Option<f32>,
    pub cinematic_subtitle: Option<String>,
    remote_avatars: HashMap<u32, Uuid>,
    remote_projectiles: Vec<Uuid>,
}

impl LuroRuntime {
    pub fn from_scene(doc: &SceneDocument, fixed_hz: u32) -> Self {
        let world = LuroWorld::from_scene(doc);
        let mut physics = PhysicsWorld::new(doc.mode);
        let terrain = EditableTerrain::from_data(doc.terrain_data.as_ref(), 64);
        if doc.mode == SceneMode::D3 {
            physics.sync_terrain_heightfield(terrain.grid_size, terrain.world_size, &terrain.heights);
        }
        let camera = match doc.mode {
            SceneMode::D2 => ViewportCamera::default_2d(),
            SceneMode::D3 => ViewportCamera::default(),
        };
        let mut steam = SteamPlatform::init(".");
        steam.set_rich_presence("status", &format!("Playing {}", doc.name));
        let input_map = InputMap::load_from_file("controls.json")
            .unwrap_or_else(|_| InputMap::default_action_map());
        let mut scripts = ScriptHost::new(SandboxPolicy::default());
        let loaded_mods = load_workshop_mods("workshop_mods", &mut scripts);
        let cinematic_time = world
            .cinematic_track
            .as_ref()
            .filter(|c| c.autoplay_on_enter && !c.keyframes.is_empty())
            .map(|_| 0.0_f32);
        Self {
            world,
            clock: GameClock::new(fixed_hz),
            events: EventBus::new(),
            physics,
            terrain,
            terrain_dirty: false,
            input: InputState::new(input_map),
            gamepad: HardwareGamepadPoller::new(),
            audio: AudioEngine::new_silent(),
            scripts,
            stdlib: StdlibRuntimeState::default(),
            camera,
            steam,
            loaded_mods,
            net: None,
            cinematic_time,
            cinematic_subtitle: None,
            remote_avatars: HashMap::new(),
            remote_projectiles: Vec::new(),
        }
    }

    pub fn start_coop_host(&mut self, bind_addr: &str) -> Result<String, RuntimeError> {
        let session = NetSession::host(bind_addr, "HostHero", &self.world.scene_name)?;
        let summary = session.status_summary();
        self.net = Some(session);
        Ok(summary)
    }

    pub fn join_coop_server(&mut self, server_addr: &str) -> Result<String, RuntimeError> {
        let session = NetSession::join(server_addr, "CoopAlly")?;
        let summary = session.status_summary();
        self.net = Some(session);
        Ok(summary)
    }

    pub fn disconnect_coop(&mut self) {
        if let Some(session) = self.net.take() {
            session.disconnect();
        }
        for (_, uuid) in self.remote_avatars.drain() {
            let _ = self.world.despawn_by_uuid(uuid);
        }
        for uuid in self.remote_projectiles.drain(..) {
            let _ = self.world.despawn_by_uuid(uuid);
        }
    }

    fn sync_coop_network(&mut self, dt_f: f32) {
        let Some(net) = self.net.as_mut() else {
            return;
        };

        let (player_pos, player_yaw) = self
            .world
            .ecs
            .query::<(&Tag, &Transform3D)>()
            .iter()
            .find(|(_, (tag, _))| tag.0 == "Player")
            .map(|(_, (_, t))| {
                let (yaw, _, _) = t.rotation.to_euler(glam::EulerRot::YXZ);
                (t.position, yaw)
            })
            .unwrap_or((Vec3::new(0.0, 0.85, 0.0), 0.0));

        let attacked = self
            .stdlib
            .events_emitted
            .iter()
            .any(|ev| ev == "sfx:slash" || ev == "sfx:laser");
        if attacked {
            net.send_coop_damage(player_pos.to_array(), self.stdlib.player_melee_damage);
        }

        let local_state = NetPlayerState {
            peer_id: net.local_peer_id(),
            name: if net.role() == NetworkRole::Host {
                "HostHero".into()
            } else {
                format!("Ally#{}", net.local_peer_id())
            },
            position: player_pos.to_array(),
            yaw: player_yaw,
            hp: self.stdlib.player_hp,
            max_hp: self.stdlib.player_max_hp,
            score: self.stdlib.score,
            attacking: attacked,
            color: coop_color_for_peer(net.local_peer_id()),
        };

        let host_enemies: Vec<NetEnemyState> = if net.role() == NetworkRole::Host {
            self.world
                .ecs
                .query::<(&StableId, &Tag, &Transform3D, Option<&luro_core::Name>)>()
                .iter()
                .filter(|(_, (_, tag, _, _))| tag.0 == "Enemy")
                .map(|(_, (sid, _, t, name_opt))| {
                    let (yaw, _, _) = t.rotation.to_euler(glam::EulerRot::YXZ);
                    NetEnemyState {
                        name: name_opt.map(|n| n.0.clone()).unwrap_or_else(|| "Enemy".into()),
                        position: t.position.to_array(),
                        yaw,
                        hp: *self.stdlib.enemy_hp.get(&sid.0).unwrap_or(&60.0),
                        alive: true,
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        let host_projectiles: Vec<NetProjectileState> = if net.role() == NetworkRole::Host {
            self.stdlib
                .projectiles
                .iter()
                .filter_map(|p| {
                    let ent = self.world.entity_by_uuid(p.entity_uuid)?;
                    let pos = self.world.ecs.get::<&Transform3D>(ent).ok()?.position;
                    Some(NetProjectileState {
                        position: pos.to_array(),
                        velocity: p.velocity.to_array(),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };

        let boss_hp = self.stdlib.active_boss_hud.as_ref().map(|(_, hp, _, _)| *hp);
        let sync = net.poll_and_sync_full(
            dt_f,
            local_state,
            self.stdlib.score,
            self.stdlib.enemies_defeated,
            boss_hp,
            &host_enemies,
            &host_projectiles,
        );

        // Authoritative Co-Op combat sync on Host
        if net.role() == NetworkRole::Host && !sync.incoming_damage.is_empty() {
            let mut defeated = Vec::new();
            for (hit_origin, dmg) in sync.incoming_damage {
                let origin = Vec3::from_array(hit_origin);
                for (_e, (stable, tag, t)) in
                    self.world.ecs.query::<(&StableId, &Tag, &Transform3D)>().iter()
                {
                    if tag.0 == "Enemy" && t.position.distance(origin) <= 4.2 {
                        let hp = self.stdlib.enemy_hp.entry(stable.0).or_insert(100.0);
                        *hp -= dmg;
                        if *hp <= 0.0 {
                            defeated.push(stable.0);
                        }
                    }
                }
            }
            for id in defeated {
                if self.world.despawn_by_uuid(id) {
                    self.stdlib.enemy_hp.remove(&id);
                    self.stdlib.enemies_defeated += 1;
                    self.stdlib.score += 50;
                }
            }
        }

        // Mirror authoritative score, boss HP, enemies & projectiles on Client
        if net.role() == NetworkRole::Client {
            if let Some(sc) = sync.authoritative_score {
                self.stdlib.score = sc;
            }
            if let Some(ko) = sync.authoritative_enemies_defeated {
                self.stdlib.enemies_defeated = ko;
            }
            if let Some(auth_enemies) = sync.authoritative_enemies {
                let mut alive_names = HashSet::new();
                for ae in &auth_enemies {
                    if ae.alive {
                        alive_names.insert(ae.name.clone());
                    }
                }
                let mut to_despawn = Vec::new();
                for (_e, (sid, tag, name)) in
                    self.world.ecs.query::<(&StableId, &Tag, &luro_core::Name)>().iter()
                {
                    if tag.0 == "Enemy" && !alive_names.contains(&name.0) {
                        to_despawn.push(sid.0);
                    }
                }
                for id in to_despawn {
                    let _ = self.world.despawn_by_uuid(id);
                    self.stdlib.enemy_hp.remove(&id);
                }
                for ae in &auth_enemies {
                    for (_e, (sid, tag, name, t)) in self
                        .world
                        .ecs
                        .query_mut::<(&StableId, &Tag, &luro_core::Name, &mut Transform3D)>()
                    {
                        if tag.0 == "Enemy" && name.0 == ae.name {
                            let target_p = Vec3::from_array(ae.position);
                            t.position = t.position.lerp(target_p, 0.35);
                            t.rotation = Quat::from_rotation_y(ae.yaw);
                            self.stdlib.enemy_hp.insert(sid.0, ae.hp);
                            break;
                        }
                    }
                }
            }
            if let Some(auth_projs) = sync.authoritative_projectiles {
                for old in self.remote_projectiles.drain(..) {
                    let _ = self.world.despawn_by_uuid(old);
                }
                for (pi, p) in auth_projs.iter().enumerate() {
                    let mut bolt = EntityBlueprint::new(format!("CoOpBolt_{pi}"));
                    bolt.transform = Transform3D::from_xyz(p.position[0], p.position[1], p.position[2]);
                    bolt.transform.scale = Vec3::splat(0.24);
                    bolt.mesh = Some(MeshComponent {
                        mesh_uri: "builtin://sphere".into(),
                        material_uri: None,
                        base_color: [0.20, 0.96, 1.0, 1.0],
                        metallic: 0.9,
                        roughness: 0.1,
                        cast_shadows: false,
                    });
                    let bid = bolt.uuid;
                    self.world.spawn_blueprint(&bolt);
                    self.remote_projectiles.push(bid);
                }
            }
        }

        let remotes = net.interpolated_remote_players();
        let active_ids: HashSet<u32> = remotes.iter().map(|p| p.peer_id).collect();
        let stale_ids: Vec<u32> = self
            .remote_avatars
            .keys()
            .copied()
            .filter(|id| !active_ids.contains(id))
            .collect();
        for id in stale_ids {
            if let Some(uuid) = self.remote_avatars.remove(&id) {
                let _ = self.world.despawn_by_uuid(uuid);
            }
        }

        for remote in remotes {
            if let Some(&uuid) = self.remote_avatars.get(&remote.peer_id) {
                if let Some(ent) = self.world.entity_by_uuid(uuid) {
                    if let Ok(mut t) = self.world.ecs.get::<&mut Transform3D>(ent) {
                        t.position = Vec3::from_array(remote.position);
                        t.rotation = Quat::from_rotation_y(remote.yaw);
                    }
                    continue;
                }
            }
            let mut bp = EntityBlueprint::new(format!("CoOp_{}", remote.name));
            bp.tag = Some("CoopAlly".into());
            bp.transform = Transform3D {
                position: Vec3::from_array(remote.position),
                rotation: Quat::from_rotation_y(remote.yaw),
                scale: Vec3::ONE,
            };
            let mut mesh = MeshComponent::primitive(
                "builtin://hero",
                [remote.color[0], remote.color[1], remote.color[2], 1.0],
            );
            mesh.metallic = 0.35;
            mesh.roughness = 0.28;
            bp.mesh = Some(mesh);
            let avatar_uuid = bp.uuid;
            self.world.spawn_blueprint(&bp);
            self.remote_avatars.insert(remote.peer_id, avatar_uuid);
        }
    }

    pub fn enable_hardware_audio(&mut self) {
        self.audio = AudioEngine::new_with_hardware();
    }

    pub fn save_game_slot(&self, slot_name: &str) -> Result<SaveGameSlot, RuntimeError> {
        let player_pos = self
            .world
            .ecs
            .query::<(&Tag, &Transform3D)>()
            .iter()
            .find(|(_, (tag, _))| tag.0 == "Player")
            .map(|(_, (_, t))| t.position.to_array())
            .unwrap_or([0.0, 0.85, 0.0]);
        let slot = SaveGameSlot {
            scene_name: self.world.scene_name.clone(),
            score: self.stdlib.score,
            collected_count: self.stdlib.collected_count,
            enemies_defeated: self.stdlib.enemies_defeated,
            player_hp: self.stdlib.player_hp,
            player_position: player_pos,
        };
        let json = serde_json::to_vec_pretty(&slot)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        self.steam.cloud_write(slot_name, &json)?;
        Ok(slot)
    }

    pub fn load_game_slot(&mut self, slot_name: &str) -> Result<SaveGameSlot, RuntimeError> {
        let bytes = self.steam.cloud_read(slot_name)?;
        let slot: SaveGameSlot = serde_json::from_slice(&bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        self.stdlib.score = slot.score;
        self.stdlib.collected_count = slot.collected_count;
        self.stdlib.enemies_defeated = slot.enemies_defeated;
        self.stdlib.player_hp = slot.player_hp;
        for (_e, (tag, t)) in self.world.ecs.query_mut::<(&Tag, &mut Transform3D)>() {
            if tag.0 == "Player" {
                t.position = Vec3::from_array(slot.player_position);
                break;
            }
        }
        self.stdlib.sync_ui_canvas(&mut self.world);
        Ok(slot)
    }

    fn dispatch_sfx_event(&mut self, ev: &str, listener_pos: Vec3, cam_right: Vec3, source_pos: Vec3) {
        let preset = match ev {
            "sfx:jump" => Some((ProceduralSfxPreset::Jump, 0.48)),
            "sfx:coin" => Some((ProceduralSfxPreset::CoinPickup, 0.55)),
            "sfx:slash" => Some((ProceduralSfxPreset::SwordSlash, 0.58)),
            "sfx:laser" => Some((ProceduralSfxPreset::LaserHit, 0.52)),
            "sfx:enemy_hit" | "sfx:enemy_defeated" => Some((ProceduralSfxPreset::EnemyHit, 0.62)),
            "sfx:player_hurt" => Some((ProceduralSfxPreset::PlayerHurt, 0.65)),
            "sfx:victory" => Some((ProceduralSfxPreset::VictoryFanfare, 0.72)),
            "sfx:nova" => Some((ProceduralSfxPreset::Nova, 0.70)),
                "sfx:lightning" => Some((ProceduralSfxPreset::Lightning, 0.61)),
                "sfx:dash" => Some((ProceduralSfxPreset::Dash, 0.58)),
                "sfx:parry" => Some((ProceduralSfxPreset::ShieldParry, 0.70)),
            "sfx:crate_break" => Some((ProceduralSfxPreset::CrateBreak, 0.62)),
            _ => None,
        };
        if let Some((p, vol)) = preset {
            self.audio
                .play_procedural_3d(p, listener_pos, cam_right, source_pos, 30.0, vol);
        }
    }

    pub fn step_simulation(&mut self, dt: f64) -> Result<(), RuntimeError> {
        let fixed_steps = self.clock.advance(dt);
        let fixed_dt = self.clock.fixed_dt() as f32;
        let has_terrain = self.world.mode == SceneMode::D3;

        for _ in 0..fixed_steps {
            let terrain_ref = &self.terrain;
            self.stdlib.tick_with_physics(
                &mut self.world,
                &mut self.physics,
                &self.input,
                fixed_dt,
                |x, z| {
                    if has_terrain {
                        terrain_ref.sample_height(x, z)
                    } else {
                        0.0
                    }
                },
            );

            let player_pos = self
                .world
                .ecs
                .query::<(&Tag, &Transform3D)>()
                .iter()
                .find(|(_, (tag, _))| tag.0 == "Player")
                .map(|(_, (_, t))| t.position)
                .unwrap_or(self.camera.target);
            let (cam_right, _, _) = self.camera.camera_basis();
            let emitted = self.stdlib.events_emitted.clone();
            for ev in &emitted {
                self.dispatch_sfx_event(ev, self.camera.position, cam_right, player_pos);
                match ev.as_str() {
                    "sfx:coin" => {
                        self.steam.unlock_achievement("ACH_FIRST_COLLECTIBLE");
                    }
                    "sfx:enemy_defeated" => {
                        self.steam.unlock_achievement("ACH_ENEMY_DEFEATED");
                    }
                    "game:victory" => {
                        self.steam.unlock_achievement("ACH_LEVEL_CLEAR");
                        self.steam
                            .set_rich_presence("status", &format!("Cleared {} ({} pts)", self.world.scene_name, self.stdlib.score));
                    }
                    _ => {}
                }
            }
            self.physics.step(&mut self.world, fixed_dt);
        }

        let report = self
            .scripts
            .tick_custom_scripts(&mut self.world, &self.input, dt as f32);
        if !report.sfx_events.is_empty() {
            let (cam_right, _, _) = self.camera.camera_basis();
            for ev in &report.sfx_events {
                self.dispatch_sfx_event(ev, self.camera.position, cam_right, self.camera.target);
            }
        }
        if let Some(first_err) = report.errors.first() {
            return Err(RuntimeError::Script(ScriptError::Runtime(
                first_err.clone(),
            )));
        }

        // Handle multi-level Portal transitions seamlessly (preserving player HP/Score/Inventory)
        if let Some(target_uri) = self.stdlib.pending_scene_transition.take() {
            if let Ok(next_doc) = luro_stdlib::procedural::resolve_scene_target(&target_uri) {
                self.world = LuroWorld::from_scene(&next_doc);
                self.physics.reset(next_doc.mode);
                if next_doc.mode == SceneMode::D3 {
                    self.terrain = EditableTerrain::from_data(next_doc.terrain_data.as_ref(), 64);
                    self.terrain_dirty = true;
                    self.physics.sync_terrain_heightfield(
                        self.terrain.grid_size,
                        self.terrain.world_size,
                        &self.terrain.heights,
                    );
                }
                self.camera = match next_doc.mode {
                    SceneMode::D2 => ViewportCamera::default_2d(),
                    SceneMode::D3 => ViewportCamera::default(),
                };
                self.stdlib.reset_for_scene_transition();
                self.scripts.reset_runtime_state();
                self.cinematic_time = self
                    .world
                    .cinematic_track
                    .as_ref()
                    .filter(|c| c.autoplay_on_enter && !c.keyframes.is_empty())
                    .map(|_| 0.0_f32);
                self.cinematic_subtitle = None;
                self.steam
                    .set_rich_presence("status", &format!("Playing {}", self.world.scene_name));
            }
        }

        // Directed Cinematic Sequencer playback (overrides camera until finished or skipped with Space)
        let dt_f = (dt as f32).clamp(0.0, 0.05);
        let mut cinematic_active = false;
        self.world.cinematic_cursor = None;
        if let Some(t) = self.cinematic_time {
            if self.input.is_action_just_pressed("jump") {
                self.cinematic_time = None;
                self.cinematic_subtitle = None;
            } else if let Some(track) = &self.world.cinematic_track {
                let next_t = luro_render::soundstage::sync(&mut self.audio,track,t,dt_f);
                if let Some(sample) = track.sample(next_t) {
                    self.world.cinematic_cursor = Some(next_t);
                    self.camera.position = Vec3::from_array(sample.camera_pos);
                    self.camera.target = Vec3::from_array(sample.camera_target);
                    self.camera.fov_degrees = sample.fov_degrees;
                    if let Some(w) = sample.weather {
                        self.world.environment.weather = w;
                    }
                    self.cinematic_subtitle = if sample.subtitle.is_empty() {
                        None
                    } else {
                        Some(sample.subtitle)
                    };
                    if sample.finished {
                        self.cinematic_time = None;
                        self.cinematic_subtitle = None;
                    } else {
                        self.cinematic_time = Some(next_t);
                        cinematic_active = true;
                    }
                } else {
                    self.cinematic_time = None;
                    self.cinematic_subtitle = None;
                }
            } else {
                self.cinematic_time = None;
                self.cinematic_subtitle = None;
            }
        }

        // Smooth 3rd-person / 2D follow camera + Trauma Screen Shake
        let shake_amp = self.stdlib.camera_shake * self.stdlib.camera_shake * 0.42;
        let shake_vec = if shake_amp > 0.002 {
            let t = self.stdlib.elapsed * 42.0;
            Vec3::new((t * 1.3).sin() * shake_amp, (t * 1.7).cos() * shake_amp * 0.7, 0.0)
        } else {
            Vec3::ZERO
        };
        let locked_pos = self.stdlib.locked_target_world_pos(&self.world).map(|(p, _)| p);
        if !cinematic_active {
            for (_e, (tag, t)) in self.world.ecs.query::<(&Tag, &Transform3D)>().iter() {
                if tag.0 == "Player" {
                    match self.world.mode {
                        SceneMode::D3 => {
                            if let Some((eye, target)) = self.world.ecs.get::<&luro_core::ScriptList>(_e)
                                .ok().and_then(|s| luro_stdlib::first_person_view(t, &s)) {
                                self.camera.position = eye + shake_vec;
                                self.camera.target = target + shake_vec;
                                break;
                            }
                            let (desired_target, desired_pos) = if let Some(tp) = locked_pos {
                                let to_target = Vec3::new(tp.x - t.position.x, 0.0, tp.z - t.position.z).normalize_or_zero();
                                let back = if to_target.length_squared() > 0.01 { -to_target } else { Vec3::Z };
                                (
                                    t.position.lerp(tp, 0.35) + Vec3::new(0.0, 1.15, 0.0) + shake_vec,
                                    t.position + back * 8.6 + Vec3::new(0.0, 4.9, 0.0) + shake_vec,
                                )
                            } else {
                                let scripts = self.world.ecs.get::<&luro_core::ScriptList>(_e).ok();
                                let (eye, target) = luro_stdlib::third_person_view(t, scripts.as_deref());
                                (target + shake_vec, eye + shake_vec)
                            };
                            let smooth = 1.0 - (-dt_f * 8.5).exp();
                            self.camera.target = self.camera.target.lerp(desired_target, smooth);
                            self.camera.position = self.camera.position.lerp(desired_pos, smooth);
                        }
                        SceneMode::D2 => {
                            if luro_stdlib::is_fixed_camera_2d(&self.world) {
                                let target_w = 8.0 * (16.0 / 9.0);
                                self.camera.ortho_size =
                                    (target_w / self.camera.aspect_ratio.max(0.25)).max(8.0);
                                self.camera.target.x = shake_vec.x;
                                self.camera.target.y = shake_vec.y;
                            } else {
                                let smooth = 1.0 - (-dt_f * 9.0).exp();
                                self.camera.target.x +=
                                    (t.position.x + shake_vec.x - self.camera.target.x) * smooth;
                                self.camera.target.y +=
                                    (t.position.y + shake_vec.y - self.camera.target.y) * smooth;
                            }
                        }
                    }
                    break;
                }
            }
        }

        // Sync multiplayer Co-Op session (if Host or Client is active)
        self.sync_coop_network(dt_f);

        self.world.propagate_transforms();
        let _ = self.events.drain();
        if !cinematic_active {self.audio.stop_movie();}
        if fixed_steps > 0 { self.input.begin_frame(); }
        Ok(())
    }

    pub fn step_frame<R: RenderBackend>(
        &mut self,
        dt: f64,
        renderer: &mut R,
    ) -> Result<FrameStats, RuntimeError> {
        self.step_simulation(dt)?;
        let stats = renderer.render_world(&self.world, &self.camera)?;
        Ok(stats)
    }

    /// Runs `frames` deterministic headless ticks — used by CI and AI Director Quality Gates.
    pub fn run_headless_smoke_test(&mut self, frames: u32) -> Result<FrameStats, RuntimeError> {
        let mut renderer = HeadlessRenderer::default();
        let mut last_stats = FrameStats::default();
        for _ in 0..frames {
            last_stats = self.step_frame(1.0 / 60.0, &mut renderer)?;
        }
        Ok(last_stats)
    }
}

/// Resolve each required project GLB once before opening the destination archive.
/// An invalid reference must not truncate a previous working build.
fn project_models<'a>(
    scene: &'a SceneDocument,
    fallback: Option<&Path>,
) -> Result<std::collections::BTreeMap<&'a str, Vec<u8>>, RuntimeError> {
    let root = scene.asset_root.as_deref().or(fallback).unwrap_or(Path::new("."));
    let mut models = std::collections::BTreeMap::new();
    for mesh in scene.entities.iter().filter_map(|e| e.mesh.as_ref()) {
        let uri = mesh.mesh_uri.as_str();
        if !uri.starts_with("assets/models/") || !uri.ends_with(".glb") || models.contains_key(uri) {
            continue;
        }
        if uri.contains('\\') || !Path::new(uri).components().all(|p| matches!(p, std::path::Component::Normal(_))) {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("Invalid model path {uri}")).into());
        }
        let data = if root.extension().is_some_and(|e| e == "lpak") {
            let mut archive = ZipArchive::new(File::open(root)?)?;
            let mut bytes = Vec::new();
            archive.by_name(uri)?.read_to_end(&mut bytes)?;
            bytes
        } else {
            std::fs::read(root.join(uri))
                .map_err(|e| std::io::Error::new(e.kind(), format!("Cannot pack {uri}: {e}")))?
        };
        models.insert(uri, data);
    }
    Ok(models)
}

/// Packs a scene (and optional project metadata) into a compressed `.lpak` game bundle with SHA-256.
pub fn pack_scene_to_lpak(
    scene: &SceneDocument,
    out_path: impl AsRef<Path>,
) -> Result<String, RuntimeError> {
    let models = project_models(scene, None)?;
    let scene_ron = scene.to_ron_pretty()?;
    let mut hasher = Sha256::new();
    hasher.update(scene_ron.as_bytes());
    let sha = format!("{:x}", hasher.finalize());

    let file = File::create(out_path)?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    zip.start_file("main.lscene", opts)?;
    zip.write_all(scene_ron.as_bytes())?;

    for (uri, bytes) in models {
        zip.start_file(uri, opts)?;
        zip.write_all(&bytes)?;
    }
    zip.start_file("bundle.sha256", opts)?;
    zip.write_all(sha.as_bytes())?;
    zip.finish()?;
    Ok(sha)
}

/// Loads a `SceneDocument` back from a `.lpak` game bundle.
pub fn load_scene_from_lpak(path: impl AsRef<Path>) -> Result<SceneDocument, RuntimeError> {
    let path = path.as_ref();
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut scene_ron = String::new();
    archive.by_name("main.lscene")?.read_to_string(&mut scene_ron)?;
    let mut doc = SceneDocument::from_ron_str(&scene_ron)?;
    doc.asset_root = Some(path.to_owned());
    Ok(doc)
}

/// Launches a standalone native `winit` + `wgpu` window (zero editor overhead) to play a scene.
pub fn run_standalone_window(doc: SceneDocument, window_title: String) -> Result<(), RuntimeError> {
    run_standalone_window_with_net(doc, window_title, NetLaunchMode::Offline)
}

/// Launches a standalone native `winit` + `wgpu` window with optional UDP Co-Op Host/Client mode.
pub fn run_standalone_window_with_net(
    doc: SceneDocument,
    window_title: String,
    net_mode: NetLaunchMode,
) -> Result<(), RuntimeError> {
    let event_loop = EventLoop::new().map_err(|e| RuntimeError::Window(e.to_string()))?;
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut runtime = LuroRuntime::from_scene(&doc, 60);
    match net_mode {
        NetLaunchMode::Offline => {}
        NetLaunchMode::Host { bind_addr } => {
            let status = runtime.start_coop_host(&bind_addr)?;
            println!("[Luro Co-Op] Hosting on {bind_addr} ({status})");
        }
        NetLaunchMode::Join { server_addr } => {
            let status = runtime.join_coop_server(&server_addr)?;
            println!("[Luro Co-Op] Joining {server_addr} ({status})");
        }
    }
    runtime.enable_hardware_audio();
    let mood = if doc.name.to_lowercase().contains("neon") || doc.name.to_lowercase().contains("fps") {
        AmbientMusicMood::NeonArena
    } else if doc.mode == SceneMode::D2 {
        AmbientMusicMood::Dungeon
    } else {
        AmbientMusicMood::Adventure
    };
    runtime.audio.start_ambient_music(mood);

    let mut app = StandaloneApp {
        title: window_title,
        runtime,
        window: None,
        gpu: None,
        last_frame: Instant::now(),
        title_refresh_timer: 0.0,
        paused: false,
        cursor_pos: (0.0, 0.0),
    };
    event_loop
        .run_app(&mut app)
        .map_err(|e| RuntimeError::Window(e.to_string()))
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: WgpuSceneRenderer,
    hud_renderer: GpuHudRenderer,
}

struct StandaloneApp {
    title: String,
    runtime: LuroRuntime,
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    last_frame: Instant,
    title_refresh_timer: f32,
    paused: bool,
    cursor_pos: (f32, f32),
}

impl ApplicationHandler for StandaloneApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(&self.title)
            .with_inner_size(LogicalSize::new(1280.0, 720.0));
        let Ok(win) = event_loop.create_window(attrs) else {
            event_loop.exit();
            return;
        };
        let window = Arc::new(win);
        let size = window.inner_size();

        let instance = wgpu::Instance::default();
        let Ok(surface) = instance.create_surface(window.clone()) else {
            event_loop.exit();
            return;
        };
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        })) else {
            event_loop.exit();
            return;
        };

        let Ok((device, queue)) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor::default(),
            None,
        )) else {
            event_loop.exit();
            return;
        };

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let mut renderer = WgpuSceneRenderer::new(&device, &queue, format);
        let hud_renderer = GpuHudRenderer::new(&device, format);
        if self.runtime.world.mode == SceneMode::D3 {
            let terrain_mesh = self.runtime.terrain.build_mesh();
            renderer.upload_mesh(&device, "procedural://terrain", &terrain_mesh);
        }
        self.runtime.camera.aspect_ratio = config.width as f32 / config.height.max(1) as f32;
        if luro_stdlib::is_fixed_camera_2d(&self.runtime.world) {
            self.runtime.camera.ortho_size =
                (8.0 * (16.0 / 9.0) / self.runtime.camera.aspect_ratio.max(0.25)).max(8.0);
            self.runtime.camera.target = Vec3::ZERO;
        }
        self.gpu = Some(GpuState {
            surface,
            device,
            queue,
            config,
            renderer,
            hud_renderer,
        });
        self.window = Some(window);
        self.last_frame = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(new_size) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.config.width = new_size.width.max(1);
                    gpu.config.height = new_size.height.max(1);
                    gpu.surface.configure(&gpu.device, &gpu.config);
                    self.runtime.camera.aspect_ratio =
                        gpu.config.width as f32 / gpu.config.height.max(1) as f32;
                    if luro_stdlib::is_fixed_camera_2d(&self.runtime.world) {
                        self.runtime.camera.ortho_size =
                            (8.0 * (16.0 / 9.0) / self.runtime.camera.aspect_ratio.max(0.25)).max(8.0);
                    }
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let down = event.state == ElementState::Pressed;
                if let PhysicalKey::Code(code) = event.physical_key {
                    let key_name = match code {
                        KeyCode::KeyW | KeyCode::ArrowUp => Some("W"),
                        KeyCode::KeyS | KeyCode::ArrowDown => Some("S"),
                        KeyCode::KeyA | KeyCode::ArrowLeft => Some("A"),
                        KeyCode::KeyD | KeyCode::ArrowRight => Some("D"),
                        KeyCode::Space => Some("Space"),
                        KeyCode::ShiftLeft | KeyCode::ShiftRight => Some("Shift"),
                        KeyCode::KeyF => Some("F"),
                        KeyCode::KeyE => Some("E"),
                        KeyCode::KeyQ => Some("Q"),
                        KeyCode::KeyC => Some("C"),
                        KeyCode::KeyV => Some("V"),
                        KeyCode::KeyR => Some("R"),
                        KeyCode::KeyX => Some("X"),
                        KeyCode::KeyZ => Some("Z"),
                        KeyCode::Tab => Some("Tab"),
                        KeyCode::Digit1 => Some("1"),
                        KeyCode::Digit2 => Some("2"),
                        KeyCode::Digit3 => Some("3"),
                        KeyCode::F5 if down => {
                            let _ = self.runtime.save_game_slot("quicksave.json");
                            None
                        }
                        KeyCode::F9 if down => {
                            let _ = self.runtime.load_game_slot("quicksave.json");
                            None
                        }
                        KeyCode::KeyP if down => {
                            self.paused = !self.paused;
                            None
                        }
                        KeyCode::Escape if down => {
                            event_loop.exit();
                            None
                        }
                        _ => None,
                    };
                    if let Some(k) = key_name {
                        self.runtime
                            .input
                            .set_source(InputSource::Key(k.into()), down);
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = (position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let pressed = state == ElementState::Pressed;
                let mut hud_consumed = false;
                if let Some(gpu) = &self.gpu {
                    let w = gpu.config.width.max(1) as f32;
                    let h = gpu.config.height.max(1) as f32;
                    let (mx, my) = self.cursor_pos;

                    // 1. Check active Dialogue Shop choice buttons
                    if pressed {
                        if let Some(dlg) = &self.runtime.stdlib.active_dialogue {
                            if !dlg.choices.is_empty() {
                                let dw = 580.0_f32.min(w - 28.0);
                                let dh = 110.0_f32;
                                let dx = (w - dw) * 0.5;
                                let dy = h - dh - 18.0;
                                let bw = (dw - 36.0) / dlg.choices.len() as f32;
                                let by = dy + dh - 36.0;
                                for idx in 0..dlg.choices.len() {
                                    let bx = dx + 12.0 + idx as f32 * (bw + 6.0);
                                    if mx >= bx && mx <= bx + bw && my >= by && my <= by + 26.0 {
                                        let player_pos = self
                                            .runtime
                                            .world
                                            .ecs
                                            .query::<(&Tag, &Transform3D)>()
                                            .iter()
                                            .find(|(_, (tag, _))| tag.0 == "Player")
                                            .map(|(_, (_, t))| t.position);
                                        self.runtime.stdlib.select_dialogue_choice(idx, player_pos);
                                        hud_consumed = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    // 2. Check responsive UiCanvas Buttons & TouchButtons
                    if !hud_consumed && self.runtime.world.ui_canvas.enabled {
                        let ref_res = self.runtime.world.ui_canvas.reference_resolution;
                        let mut matched_action: Option<String> = None;
                        for widget in &self.runtime.world.ui_canvas.widgets {
                            if !widget.visible {
                                continue;
                            }
                            let action = match &widget.kind {
                                UiWidgetKind::Button { action, .. }
                                | UiWidgetKind::TouchButton { action, .. } => Some(action.as_str()),
                                _ => None,
                            };
                            if let Some(act) = action {
                                let [wx, wy, ww, wh] = widget.resolve_rect(w, h, ref_res);
                                if mx >= wx && mx <= wx + ww && my >= wy && my <= wy + wh {
                                    matched_action = Some(act.to_string());
                                    break;
                                }
                            }
                        }
                        if let Some(act) = matched_action {
                            let touch_name = match act.as_str() {
                                "jump" => "Jump",
                                "attack" => "Attack",
                                "sprint" => "Sprint",
                                "interact" => "Interact",
                                "use_potion" => "Potion",
                                "dodge" => "Dodge",
                                other => other,
                            };
                            self.runtime.input.set_source(
                                InputSource::TouchVirtualButton(touch_name.into()),
                                pressed,
                            );
                            hud_consumed = true;
                        }
                    }
                }

                if !hud_consumed {
                    self.runtime
                        .input
                        .set_source(InputSource::MouseButton("Left".into()), pressed);
                } else if !pressed {
                    self.runtime
                        .input
                        .set_source(InputSource::MouseButton("Left".into()), false);
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Right,
                ..
            } => {
                self.runtime.input.set_source(
                    InputSource::MouseButton("Right".into()),
                    state == ElementState::Pressed,
                );
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last_frame).as_secs_f64().min(0.05);
                self.last_frame = now;

                if !self.paused {
                    self.runtime.gamepad.poll_into(&mut self.runtime.input);
                    let _ = self.runtime.step_simulation(dt);
                }

                self.title_refresh_timer += dt as f32;
                if self.title_refresh_timer >= 0.25 {
                    self.title_refresh_timer = 0.0;
                    if let Some(w) = &self.window {
                        let status_tag = if self.paused {
                            " | PAUSED (Press P)"
                        } else {
                            match self.runtime.stdlib.game_status {
                                GamePlayStatus::Playing => "",
                                GamePlayStatus::Victory => " | VICTORY!",
                                GamePlayStatus::Defeated => " | DEFEATED (Press E/Space)",
                            }
                        };
                        let net_tag = self
                            .runtime
                            .net
                            .as_ref()
                            .map(|n| format!(" | {}", n.status_summary()))
                            .unwrap_or_default();
                        w.set_title(&format!(
                            "{} — HP {:.0}/{:.0} | Score {} | KO {}{}{}",
                            self.title,
                            self.runtime.stdlib.player_hp,
                            self.runtime.stdlib.player_max_hp,
                            self.runtime.stdlib.score,
                            self.runtime.stdlib.enemies_defeated,
                            net_tag,
                            status_tag
                        ));
                    }
                }

                if let Some(gpu) = &mut self.gpu {
                    if self.runtime.terrain_dirty {
                        gpu.renderer.upload_mesh(&gpu.device, "procedural://terrain", &self.runtime.terrain.build_mesh());
                        self.runtime.terrain_dirty = false;
                    }
                    if let Ok(frame) = gpu.surface.get_current_texture() {
                        let view = frame
                            .texture
                            .create_view(&wgpu::TextureViewDescriptor::default());
                        gpu.renderer.render_to_view(
                            &gpu.device,
                            &gpu.queue,
                            &view,
                            gpu.config.width,
                            gpu.config.height,
                            &self.runtime.world,
                            &self.runtime.camera,
                            RenderOverlayOptions {
                                show_grid: false,
                                show_colliders: false,
                                selected_entity: None,
                                post_process: self.runtime.world.post_process,
                                ..RenderOverlayOptions::default()
                            },
                        );

                        // Build native GPU 2D HUD overlay state (zero egui overhead)
                        let status_banner = if self.paused {
                            Some((
                                "PAUSED".to_string(),
                                "PRESS P TO RESUME | F5 SAVE | F9 LOAD | ESC QUIT".to_string(),
                                [0.06, 0.09, 0.16, 0.90],
                            ))
                        } else {
                            match self.runtime.stdlib.game_status {
                                GamePlayStatus::Playing => None,
                                GamePlayStatus::Victory => Some((
                                    "VICTORY!".to_string(),
                                    format!(
                                        "SCORE: {} | KO: {} | PRESS ESC TO EXIT",
                                        self.runtime.stdlib.score,
                                        self.runtime.stdlib.enemies_defeated
                                    ),
                                    [0.08, 0.36, 0.22, 0.92],
                                )),
                                GamePlayStatus::Defeated => Some((
                                    "DEFEATED".to_string(),
                                    "PRESS F9 TO LOAD OR ESC TO EXIT".to_string(),
                                    [0.45, 0.10, 0.14, 0.92],
                                )),
                            }
                        };
                        let hud_state = StandaloneHudState {
                            skills: (self.runtime.world.mode==SceneMode::D3 && self.runtime.world.ecs.query::<&luro_core::ScriptList>().iter()
                                .any(|(_,s)|s.0.iter().any(|a|a.script_uri=="luro.movement.tps_3d"))).then_some(self.runtime.world.cooldowns),
                            player_hp: self.runtime.stdlib.player_hp,
                            player_max_hp: self.runtime.stdlib.player_max_hp,
                            score: self.runtime.stdlib.score,
                            enemies_defeated: self.runtime.stdlib.enemies_defeated,
                            potions: *self
                                .runtime
                                .stdlib
                                .inventory
                                .get("potion")
                                .unwrap_or(&0),
                            sword_damage: self.runtime.stdlib.player_melee_damage,
                            boss_hud: self.runtime.stdlib.active_boss_hud.as_ref().map(
                                |(name, hp, max_hp, phase)| {
                                    (name.clone(), *hp, *max_hp, format!("{phase:?}"))
                                },
                            ),
                            quests: self
                                .runtime
                                .stdlib
                                .quests
                                .iter()
                                .map(|q| (q.title.clone(), q.current, q.target, q.is_complete()))
                                .collect(),
                            dialogue: self.runtime.stdlib.active_dialogue.as_ref().map(|d| {
                                (
                                    d.speaker.clone(),
                                    d.text.clone(),
                                    d.choices
                                        .iter()
                                        .enumerate()
                                        .map(|(i, c)| {
                                            (
                                                format!("[{}] {}", i + 1, c.label),
                                                self.runtime.stdlib.score >= c.cost_score,
                                            )
                                        })
                                        .collect(),
                                )
                            }),
                            nearby_hint: self
                                .runtime
                                .cinematic_subtitle
                                .clone()
                                .or_else(|| self.runtime.stdlib.nearby_npc_prompt.clone()),
                            status_banner,
                            loaded_mods_count: self.runtime.loaded_mods.loaded_mods.len(),
                            combo_step: self.runtime.stdlib.melee_combo_step,
                            player_blocking: self.runtime.stdlib.player_blocking,
                            lock_on_screen: self
                                .runtime
                                .stdlib
                                .locked_target_world_pos(&self.runtime.world)
                                .and_then(|(lp, lname)| {
                                    self.runtime
                                        .camera
                                        .world_to_screen_norm(lp + Vec3::Y * 1.1, self.runtime.world.mode)
                                        .map(|(nx, ny)| (nx, ny, lname))
                                }),
                        };
                        gpu.hud_renderer.render_hud(
                            &gpu.device,
                            &gpu.queue,
                            &view,
                            gpu.config.width,
                            gpu.config.height,
                            &self.runtime.world,
                            &hud_state,
                        );
                        frame.present();
                    }
                }
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::SceneMode;

    #[test]
    fn player_animation_follows_simulation_and_combat() {
        use luro_core::Action;
        use luro_input::InputSource;
        let mut doc = luro_stdlib::procedural::generate_3d_adventure_scene("Motion", 17);
        doc.set_character("builtin://kaze", Some(3.1)).unwrap();
        doc.entities.retain(|e| e.tag.as_deref() == Some("Player"));
        let mut rt = LuroRuntime::from_scene(&doc, 60);
        let step = |rt: &mut LuroRuntime, keys: &[&str]| {
            rt.input.begin_frame();
            for key in ["W", "Shift", "Space", "V", "F", "C"] {
                rt.input.set_source(InputSource::Key(key.into()), keys.contains(&key));
            }
            rt.step_simulation(1.0 / 60.0).unwrap();
            rt.world.player_motion.action
        };
        for _ in 0..24 { step(&mut rt, &[]); }
        assert_eq!(step(&mut rt, &[]), Action::Idle);
        assert_eq!(step(&mut rt, &["W"]), Action::Walk);
        assert_eq!(step(&mut rt, &["W","Shift"]), Action::Run);
        assert_eq!(step(&mut rt, &["Space"]), Action::Jump);
        let states: Vec<_> = (0..75).map(|_| step(&mut rt,&[])).collect();
        assert!(states.contains(&Action::Land));
        assert_eq!(states.last(), Some(&Action::Idle));
        assert_eq!(step(&mut rt, &["V"]), Action::Guard);
        for hit in [Action::Slash, Action::Backslash, Action::Finisher] {
            assert_eq!(step(&mut rt, &["F"]), hit);
            for _ in 0..22 { step(&mut rt,&[]); }
        }
        assert_eq!(step(&mut rt, &["C"]), Action::Dodge);
        rt.stdlib.game_status = luro_stdlib::GamePlayStatus::Defeated;
        assert_eq!(step(&mut rt, &[]), Action::Death);
        assert_eq!(step(&mut rt, &["Space"]), Action::Idle);
    }

    #[test]
    fn headless_smoke_test_and_lpak_roundtrip_pass() {
        let doc = SceneDocument::default_starter(SceneMode::D3);
        let tmp = std::env::temp_dir().join("luro_test_game.lpak");
        let sha = pack_scene_to_lpak(&doc, &tmp).expect("pack lpak");
        assert_eq!(sha.len(), 64);

        let loaded = load_scene_from_lpak(&tmp).expect("load lpak");
        let mut runtime = LuroRuntime::from_scene(&loaded, 60);
        let stats = runtime
            .run_headless_smoke_test(120)
            .expect("smoke test passes");
        assert_eq!(runtime.clock.frame_count(), 120);
        assert_eq!(stats.rendered_entities, doc.entities.len());
        let _ = std::fs::remove_file(tmp);
    }

    #[test]
    fn standalone_runtime_cloud_save_load_slot_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("luro_save_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);

        let doc = luro_stdlib::procedural::generate_3d_adventure_scene("SaveTest", 7);
        let mut runtime = LuroRuntime::from_scene(&doc, 60);
        runtime.steam = SteamPlatform::init(&tmp);
        runtime.stdlib.score = 325;
        runtime.stdlib.enemies_defeated = 2;
        runtime.stdlib.player_hp = 70.0;

        let saved = runtime.save_game_slot("slot1.json").expect("save slot");
        assert_eq!(saved.score, 325);

        runtime.stdlib.reset();
        assert_eq!(runtime.stdlib.score, 0);

        let loaded = runtime.load_game_slot("slot1.json").expect("load slot");
        assert_eq!(loaded.score, 325);
        assert_eq!(runtime.stdlib.enemies_defeated, 2);
        assert!((runtime.stdlib.player_hp - 70.0).abs() < 1e-4);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn boss_citadel_campaign_runs_headless_smoke_and_portal_transition() {
        let citadel = luro_stdlib::procedural::generate_boss_citadel_scene(
            "CitadelSmoke",
            "template://adventure3d",
        );
        let mut rt = LuroRuntime::from_scene(&citadel, 60);
        let stats = rt.run_headless_smoke_test(60).expect("citadel smoke test");
        assert_eq!(stats.rendered_entities, citadel.entities.len());
        assert!(rt.stdlib.active_boss_hud.is_some(), "Citadel should activate Boss HUD");
    }

    #[test]
    fn fixed_camera_2d_stays_centered_in_play_mode() {
        let mut doc = SceneDocument::default_starter(SceneMode::D2);
        doc.entities.clear();
        let mut cart = luro_core::EntityBlueprint::new("FlintstoneCart");
        cart.tag = Some("Player".into());
        cart.transform = Transform3D::from_xyz(-4.25, -1.65, 0.2);
        cart.scripts.push(luro_core::ScriptAttachment {
            script_uri: "luro.arcade.cannon_defense_2d".into(),
            params: std::collections::BTreeMap::new(),
        });
        doc.entities.push(cart);

        let mut rt = LuroRuntime::from_scene(&doc, 60);
        // Simulate a narrow docked Editor viewport (4:3)
        rt.camera.aspect_ratio = 4.0 / 3.0;
        rt.run_headless_smoke_test(60).expect("fixed 2D smoke");

        // Camera must stay centered near (0,0) — never pan to cart (-4.25, -1.65)!
        assert!(
            rt.camera.target.x.abs() < 0.25 && rt.camera.target.y.abs() < 0.25,
            "Fixed 2D camera drifted to {:?}",
            rt.camera.target
        );
        // And ortho_size must auto-fit so full 16:9 width stays visible on narrower viewports!
        assert!(
            rt.camera.ortho_size >= 10.6,
            "Expected auto-fit ortho_size >= 10.6 for 4:3 viewport, got {}",
            rt.camera.ortho_size
        );
    }

    #[test]
    fn client_telemetry_tracker_computes_fps_and_p95_latencies() {
        let mut tel = ClientTelemetryTracker::new(64);
        for _ in 0..19 {
            tel.record_frame_dt(1.0 / 60.0);
            tel.record_server_rtt_ms(32.0);
        }
        tel.record_frame_dt(1.0 / 30.0);
        tel.record_server_rtt_ms(88.0);
        tel.record_disconnect();
        tel.record_reconnect();
        tel.record_error("transient timeout");

        let rep = tel.snapshot("EternumBoard");
        assert!(rep.avg_fps > 50.0 && rep.avg_fps <= 61.0);
        assert!(rep.server_latency_p95_ms >= 32.0 && rep.server_latency_p95_ms <= 88.0);
        assert_eq!(rep.disconnects, 1);
        assert_eq!(rep.reconnects, 1);
        assert_eq!(rep.recent_errors.len(), 1);
    }
}
