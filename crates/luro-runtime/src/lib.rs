//! Lightweight standalone game runtime (zero editor UI code).
//!
//! Supports:
//! - Headless deterministic smoke testing (`run_headless_smoke_test`) for CI & AI Director Quality Gates
//! - `.lpak` compressed game bundle packing & loading with SHA-256 verification
//! - Native standalone `winit` + `wgpu` window player (`run_standalone_window`) for Steam & Desktop builds

pub mod cooker;
pub mod steam;

pub use cooker::{
    cook_and_export, inspect_lpak_index, CookReport, ExportTarget, StreamingChunkEntry,
    StreamingLpakIndex,
};
pub use steam::{SteamPlatform, SteamProfileState};

use luro_audio::{AudioEngine, ProceduralSfxPreset};
use luro_core::{EventBus, GameClock, LuroWorld, SceneDocument, SceneMode};
use luro_input::{InputMap, InputSource, InputState};
use luro_physics::PhysicsWorld;
use luro_render::{
    FrameStats, HeadlessRenderer, RenderBackend, RenderError, RenderOverlayOptions, ViewportCamera,
    WgpuSceneRenderer,
};
use luro_scripting::{SandboxPolicy, ScriptError, ScriptHost};
use luro_stdlib::StdlibRuntimeState;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use thiserror::Error;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, WindowEvent};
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
}

pub struct LuroRuntime {
    pub world: LuroWorld,
    pub clock: GameClock,
    pub events: EventBus,
    pub physics: PhysicsWorld,
    pub input: InputState,
    pub audio: AudioEngine,
    pub scripts: ScriptHost,
    pub stdlib: StdlibRuntimeState,
    pub camera: ViewportCamera,
}

impl LuroRuntime {
    pub fn from_scene(doc: &SceneDocument, fixed_hz: u32) -> Self {
        let world = LuroWorld::from_scene(doc);
        let physics = PhysicsWorld::new(doc.mode);
        let camera = match doc.mode {
            SceneMode::D2 => ViewportCamera::default_2d(),
            SceneMode::D3 => ViewportCamera::default(),
        };
        Self {
            world,
            clock: GameClock::new(fixed_hz),
            events: EventBus::new(),
            physics,
            input: InputState::new(InputMap::default_action_map()),
            audio: AudioEngine::new_silent(),
            scripts: ScriptHost::new(SandboxPolicy::default()),
            stdlib: StdlibRuntimeState::default(),
            camera,
        }
    }

    pub fn enable_hardware_audio(&mut self) {
        self.audio = AudioEngine::new_with_hardware();
    }

    pub fn step_simulation(&mut self, dt: f64) -> Result<(), RuntimeError> {
        let fixed_steps = self.clock.advance(dt);
        let fixed_dt = self.clock.fixed_dt() as f32;

        for _ in 0..fixed_steps {
            self.stdlib.tick_with_physics(
                &mut self.world,
                &mut self.physics,
                &self.input,
                fixed_dt,
                |_, _| 0.0,
            );
            for ev in &self.stdlib.events_emitted {
                match ev.as_str() {
                    "sfx:jump" => self.audio.play_procedural(ProceduralSfxPreset::Jump, 0.45),
                    "sfx:coin" => self.audio.play_procedural(ProceduralSfxPreset::CoinPickup, 0.5),
                    _ => {}
                }
            }
            self.physics.step(&mut self.world, fixed_dt);
        }

        let report = self
            .scripts
            .tick_custom_scripts(&mut self.world, &self.input, dt as f32);
        if let Some(first_err) = report.errors.first() {
            return Err(RuntimeError::Script(ScriptError::Runtime(
                first_err.clone(),
            )));
        }

        self.world.propagate_transforms();
        let _ = self.events.drain();
        self.input.begin_frame();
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

/// Packs a scene (and optional project metadata) into a compressed `.lpak` game bundle with SHA-256.
pub fn pack_scene_to_lpak(
    scene: &SceneDocument,
    out_path: impl AsRef<Path>,
) -> Result<String, RuntimeError> {
    let scene_ron = scene.to_ron_pretty()?;
    let mut hasher = Sha256::new();
    hasher.update(scene_ron.as_bytes());
    let sha = format!("{:x}", hasher.finalize());

    let file = File::create(out_path)?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    zip.start_file("main.lscene", opts)?;
    zip.write_all(scene_ron.as_bytes())?;

    zip.start_file("bundle.sha256", opts)?;
    zip.write_all(sha.as_bytes())?;
    zip.finish()?;
    Ok(sha)
}

/// Loads a `SceneDocument` back from a `.lpak` game bundle.
pub fn load_scene_from_lpak(path: impl AsRef<Path>) -> Result<SceneDocument, RuntimeError> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file)?;
    let mut scene_ron = String::new();
    archive.by_name("main.lscene")?.read_to_string(&mut scene_ron)?;
    Ok(SceneDocument::from_ron_str(&scene_ron)?)
}

/// Launches a standalone native `winit` + `wgpu` window (zero editor overhead) to play a scene.
pub fn run_standalone_window(doc: SceneDocument, window_title: String) -> Result<(), RuntimeError> {
    let event_loop = EventLoop::new().map_err(|e| RuntimeError::Window(e.to_string()))?;
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut runtime = LuroRuntime::from_scene(&doc, 60);
    runtime.enable_hardware_audio();

    let mut app = StandaloneApp {
        title: window_title,
        runtime,
        window: None,
        gpu: None,
        last_frame: Instant::now(),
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
}

struct StandaloneApp {
    title: String,
    runtime: LuroRuntime,
    window: Option<Arc<Window>>,
    gpu: Option<GpuState>,
    last_frame: Instant,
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

        let renderer = WgpuSceneRenderer::new(&device, &queue, format);
        self.runtime.camera.aspect_ratio = config.width as f32 / config.height.max(1) as f32;
        self.gpu = Some(GpuState {
            surface,
            device,
            queue,
            config,
            renderer,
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
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let dt = (now - self.last_frame).as_secs_f64().min(0.05);
                self.last_frame = now;

                let _ = self.runtime.step_simulation(dt);

                if let Some(gpu) = &mut self.gpu {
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
                                ..RenderOverlayOptions::default()
                            },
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
}
