//! Lightweight native `wgpu` 2D HUD & crisp 5x7 bitmap text overlay renderer (zero `egui` overhead).
//!
//! Renders responsive `UiCanvas` widgets, Boss HP bars, Quest Tracker, Dialogue/Shop boxes,
//! Tactical Mini-Map, and Pause/Victory/Defeat banners directly in standalone `luro play` builds.

use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use luro_core::{LuroWorld, SceneMode, ScriptList, Tag, Transform3D, UiWidgetKind};

const HUD_WGSL: &str = r#"
struct HudIn {
    @location(0) pos: vec2<f32>,
    @location(1) color: vec4<f32>,
};

struct HudOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_hud(in: HudIn) -> HudOut {
    var out: HudOut;
    out.clip_pos = vec4<f32>(in.pos, 0.0, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs_hud(in: HudOut) -> @location(0) vec4<f32> {
    return in.color;
}
"#;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct HudVertex {
    pos: [f32; 2],
    color: [f32; 4],
}

impl HudVertex {
    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<HudVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 8,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// Snapshot of gameplay HUD data rendered over the 3D/2D frame in standalone runtime.
#[derive(Debug, Clone, Default)]
pub struct StandaloneHudState {
    pub skills: Option<[f32;3]>,
    pub player_hp: f32,
    pub player_max_hp: f32,
    pub score: u32,
    pub enemies_defeated: u32,
    pub potions: u32,
    pub sword_damage: f32,
    pub boss_hud: Option<(String, f32, f32, String)>,
    pub quests: Vec<(String, u32, u32, bool)>,
    pub dialogue: Option<(String, String, Vec<(String, bool)>)>,
    pub nearby_hint: Option<String>,
    pub status_banner: Option<(String, String, [f32; 4])>,
    pub loaded_mods_count: usize,
    pub combo_step: u8,
    pub player_blocking: bool,
    pub lock_on_screen: Option<(f32, f32, String)>,
}

/// Native `wgpu` 2D HUD batch renderer (draws colored quads, borders, radar dots & crisp text).
pub struct GpuHudRenderer {
    pipeline: wgpu::RenderPipeline,
    vertex_buf: Option<(usize, wgpu::Buffer)>,
}

impl GpuHudRenderer {
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("luro_hud_shader"),
            source: wgpu::ShaderSource::Wgsl(HUD_WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("luro_hud_pipeline_layout"),
            bind_group_layouts: &[],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("luro_hud_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_hud"),
                buffers: &[HudVertex::layout()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_hud"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self {
            pipeline,
            vertex_buf: None,
        }
    }

    /// Renders the complete standalone HUD directly onto `target_view` (LoadOp::Load over 3D scene).
    pub fn render_hud(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_view: &wgpu::TextureView,
        width: u32,
        height: u32,
        world: &LuroWorld,
        hud: &StandaloneHudState,
    ) {
        let w = width.max(1) as f32;
        let h = height.max(1) as f32;
        let mut batch = HudBatch::new(w, h);

        // 1. Render all visible UiCanvas widgets responsively
        if world.ui_canvas.enabled {
            let ref_res = world.ui_canvas.reference_resolution;
            for widget in &world.ui_canvas.widgets {
                if !widget.visible {
                    continue;
                }
                let [wx, wy, ww, wh] = widget.resolve_rect(w, h, ref_res);
                match &widget.kind {
                    UiWidgetKind::Panel => {
                        batch.rect(wx, wy, ww, wh, widget.bg_color);
                    }
                    UiWidgetKind::Label { text, .. } => {
                        batch.rect(wx, wy, ww, wh, widget.bg_color);
                        batch.border(wx, wy, ww, wh, 1.0, [0.22, 0.74, 0.97, 0.45]);
                        batch.text(
                            wx + 8.0,
                            wy + (wh - 14.0).max(4.0) * 0.5,
                            2.0,
                            text,
                            widget.text_color,
                        );
                    }
                    UiWidgetKind::ProgressBar {
                        value,
                        max_value,
                        fill_color,
                        label,
                    } => {
                        batch.rect(wx, wy, ww, wh, widget.bg_color);
                        let denom = max_value.max(1e-4);
                        let frac = (value / denom).clamp(0.0, 1.0);
                        batch.rect(
                            wx + 2.0,
                            wy + 2.0,
                            (ww - 4.0) * frac,
                            (wh - 4.0).max(2.0),
                            *fill_color,
                        );
                        batch.border(wx, wy, ww, wh, 1.5, [0.85, 0.90, 0.96, 0.45]);
                        batch.text(
                            wx + 8.0,
                            wy + (wh - 14.0).max(3.0) * 0.5,
                            2.0,
                            label,
                            widget.text_color,
                        );
                    }
                    UiWidgetKind::Button { label, .. }
                    | UiWidgetKind::TouchButton { label, .. } => {
                        batch.rect(wx, wy, ww, wh, widget.bg_color);
                        batch.border(wx, wy, ww, wh, 1.5, [1.0, 1.0, 1.0, 0.55]);
                        batch.text(
                            wx + 8.0,
                            wy + (wh - 14.0).max(4.0) * 0.5,
                            2.0,
                            label,
                            widget.text_color,
                        );
                    }
                    UiWidgetKind::TouchJoystick { .. } => {
                        batch.rect(wx, wy, ww, wh, [0.10, 0.14, 0.22, 0.35]);
                        batch.border(wx, wy, ww, wh, 2.0, [0.55, 0.72, 0.95, 0.65]);
                        let knob = (ww.min(wh) * 0.34).max(12.0);
                        batch.rect(wx + (ww - knob) * 0.5, wy + (wh - knob) * 0.5, knob, knob, [0.35, 0.78, 0.98, 0.72]);
                    }
                }
            }
        }

        // 2. Top-left Quest Tracker & Potion Inventory
        let q_h = 34.0 + (hud.quests.len() as f32) * 18.0;
        let qx = 14.0;
        let qy = 54.0;
        let qw = 290.0_f32.min(w * 0.42);
        batch.rect(qx, qy, qw, q_h, [0.05, 0.08, 0.14, 0.82]);
        batch.border(qx, qy, qw, q_h, 1.0, [0.28, 0.36, 0.48, 0.75]);
        let inv_hdr = format!("QUESTS | [Q] POT:{} | DMG:{:.0}", hud.potions, hud.sword_damage);
        batch.text(qx + 8.0, qy + 8.0, 1.6, &inv_hdr, [0.49, 0.83, 0.99, 1.0]);
        for (i, (title, cur, tgt, done)) in hud.quests.iter().enumerate() {
            let mark = if *done { "[OK]" } else { "[..]" };
            let col = if *done { [0.20, 0.83, 0.60, 1.0] } else { [0.88, 0.91, 0.95, 1.0] };
            let line = format!("{mark} {title} {cur}/{tgt}");
            batch.text(qx + 8.0, qy + 26.0 + i as f32 * 17.0, 1.4, &line, col);
        }

        // 3. Top-center Boss Health Bar
        if let Some((b_name, b_hp, b_max, phase)) = &hud.boss_hud {
            let bw = 380.0_f32.min(w * 0.48);
            let bx = (w - bw) * 0.5;
            let by = 18.0;
            batch.rect(bx, by, bw, 40.0, [0.06, 0.08, 0.13, 0.88]);
            batch.border(bx, by, bw, 40.0, 1.5, [0.95, 0.42, 0.25, 0.85]);
            let frac = (*b_hp / b_max.max(1.0)).clamp(0.0, 1.0);
            let bar_col = if frac < 0.5 { [0.94, 0.26, 0.26, 1.0] } else { [0.88, 0.48, 0.06, 1.0] };
            batch.rect(bx + 4.0, by + 22.0, (bw - 8.0) * frac, 13.0, bar_col);
            let b_lbl = format!("{b_name} [{phase}] {:.0}/{:.0}", b_hp, b_max);
            batch.text(bx + 8.0, by + 6.0, 1.5, &b_lbl, [1.0, 0.90, 0.85, 1.0]);
        }

        // 4. Top-right Tactical Mini-Map Radar
        let map_s = 108.0_f32;
        let mx = w - map_s - 14.0;
        let my = 14.0;
        batch.rect(mx, my, map_s, map_s, [0.04, 0.07, 0.12, 0.84]);
        batch.border(mx, my, map_s, map_s, 1.5, [0.22, 0.74, 0.97, 0.75]);
        let mcx = mx + map_s * 0.5;
        let mcy = my + map_s * 0.5;
        batch.text(mcx - 4.0, my + 4.0, 1.3, "N", [0.60, 0.70, 0.82, 0.9]);
        let player_origin = world
            .ecs
            .query::<(&Tag, &Transform3D)>()
            .iter()
            .find(|(_, (t, _))| t.0 == "Player")
            .map(|(_, (_, tr))| tr.position)
            .unwrap_or(Vec3::ZERO);
        let range = 24.0_f32;
        for (_e, (t, tag_opt, scripts)) in world
            .ecs
            .query::<(&Transform3D, Option<&Tag>, &ScriptList)>()
            .iter()
        {
            let tag = tag_opt.map(|x| x.0.as_str()).unwrap_or("");
            let is_boss = scripts.0.iter().any(|s| s.script_uri == "luro.ai.boss_guardian");
            let is_portal = scripts.0.iter().any(|s| s.script_uri == "luro.gameplay.portal");
            let dot = if is_boss {
                Some(([0.98, 0.80, 0.08, 1.0], 7.0))
            } else if is_portal {
                Some(([0.75, 0.52, 0.99, 1.0], 6.0))
            } else {
                match tag {
                    "Enemy" => Some(([0.97, 0.44, 0.44, 1.0], 5.5)),
                    "Collectible" => Some(([0.22, 0.74, 0.97, 1.0], 4.5)),
                    "Npc" => Some(([0.20, 0.83, 0.60, 1.0], 5.5)),
                    _ => None,
                }
            };
            if let Some((col, sz)) = dot {
                let dx = ((t.position.x - player_origin.x) / range).clamp(-0.9, 0.9);
                let dz = if world.mode == SceneMode::D3 {
                    ((t.position.z - player_origin.z) / range).clamp(-0.9, 0.9)
                } else {
                    (-(t.position.y - player_origin.y) / range).clamp(-0.9, 0.9)
                };
                let px = mcx + dx * (map_s * 0.46) - sz * 0.5;
                let py = mcy + dz * (map_s * 0.46) - sz * 0.5;
                batch.rect(px, py, sz, sz, col);
            }
        }
        batch.rect(mcx - 3.0, mcy - 3.0, 6.0, 6.0, [1.0, 1.0, 1.0, 1.0]);

        // 5. Bottom-center Interactive NPC Dialogue / Shop or Interact Hint
        if let Some((speaker, text, choices)) = &hud.dialogue {
            let dw = 580.0_f32.min(w - 28.0);
            let dh = if choices.is_empty() { 72.0 } else { 110.0 };
            let dx = (w - dw) * 0.5;
            let dy = h - dh - 18.0;
            batch.rect(dx, dy, dw, dh, [0.06, 0.09, 0.16, 0.92]);
            batch.border(dx, dy, dw, dh, 2.0, [0.22, 0.74, 0.97, 0.9]);
            let hdr = format!("{speaker} | SCORE: {}", hud.score);
            batch.text(dx + 12.0, dy + 10.0, 1.8, &hdr, [0.22, 0.74, 0.97, 1.0]);
            batch.text(dx + 12.0, dy + 34.0, 1.4, text, [0.94, 0.96, 0.99, 1.0]);
            if !choices.is_empty() {
                let bw = (dw - 36.0) / choices.len() as f32;
                for (idx, (lbl, can_afford)) in choices.iter().enumerate() {
                    let bx = dx + 12.0 + idx as f32 * (bw + 6.0);
                    let by = dy + dh - 36.0;
                    let fill = if *can_afford { [0.10, 0.34, 0.54, 0.95] } else { [0.20, 0.25, 0.33, 0.75] };
                    batch.rect(bx, by, bw, 26.0, fill);
                    batch.border(bx, by, bw, 26.0, 1.0, [0.45, 0.75, 0.95, 0.65]);
                    batch.text(bx + 6.0, by + 7.0, 1.3, lbl, [1.0, 1.0, 1.0, 1.0]);
                }
            }
        } else if let Some(hint) = &hud.nearby_hint {
            let hw = 340.0_f32.min(w - 24.0);
            let hx = (w - hw) * 0.5;
            let hy = h - 46.0;
            batch.rect(hx, hy, hw, 30.0, [0.06, 0.09, 0.16, 0.88]);
            batch.border(hx, hy, hw, 30.0, 1.2, [0.98, 0.82, 0.20, 0.85]);
            batch.text(hx + 12.0, hy + 9.0, 1.5, hint, [0.99, 0.88, 0.28, 1.0]);
        }

        // 6. Center Status Banner (Paused / Victory / Defeated)
        if let Some((title, sub, bg)) = &hud.status_banner {
            let bw = 420.0_f32.min(w - 32.0);
            let bh = 96.0;
            let bx = (w - bw) * 0.5;
            let by = (h - bh) * 0.5;
            batch.rect(bx, by, bw, bh, *bg);
            batch.border(bx, by, bw, bh, 2.0, [1.0, 1.0, 1.0, 0.72]);
            batch.text(bx + 20.0, by + 20.0, 2.6, title, [1.0, 1.0, 1.0, 1.0]);
            batch.text(bx + 20.0, by + 58.0, 1.6, sub, [0.94, 0.96, 1.0, 1.0]);
        }

        // 6.5. Target Lock-On Reticle & Combo/Shield Combat Pill
        if let Some((nx, ny, ref lock_name)) = hud.lock_on_screen {
            if (0.0..=1.0).contains(&nx) && (0.0..=1.0).contains(&ny) {
                let cx = nx * w;
                let cy = ny * h;
                let r = 14.0;
                let gold = [0.98, 0.80, 0.08, 0.95];
                batch.border(cx - r, cy - r, r * 2.0, r * 2.0, 2.0, gold);
                batch.rect(cx - 2.5, cy - 2.5, 5.0, 5.0, gold);
                batch.text(cx - 32.0, cy - r - 14.0, 1.3, &format!("LOCK {}", lock_name.to_uppercase()), gold);
            }
        }
        if hud.player_blocking || hud.combo_step >= 2 {
            let label = if hud.player_blocking {
                "SHIELD BLOCK"
            } else if hud.combo_step >= 3 {
                "COMBO X3 FINISHER"
            } else {
                "COMBO X2"
            };
            let col = if hud.player_blocking {
                [0.22, 0.74, 0.97, 0.96]
            } else {
                [0.98, 0.80, 0.08, 0.96]
            };
            let pw = 190.0;
            let px = (w - pw) * 0.5;
            let py = h - 52.0;
            batch.rect(px, py, pw, 22.0, [0.05, 0.08, 0.14, 0.86]);
            batch.border(px, py, pw, 22.0, 1.5, col);
            batch.text(px + 12.0, py + 5.0, 1.5, label, col);
        }

        if let Some(cds)=hud.skills {
            for (i, key) in ["R NOVA","Z RAYO","X ESCUDO"].iter().enumerate() {
                let x=14.0+i as f32*100.;
                let y=h-53.;
                let ready=cds[i]<=0.;
                let label=if ready {key.to_string()} else {format!("{key} {:.0}",cds[i].ceil())};
                let tint=if ready {[0.38,0.95,0.9,1.]}else{[0.65,0.68,0.72,1.]};
                batch.rect(x,y,96.,23.,[0.035,0.07,0.14,0.92]);
                batch.rect(x,y+21.,96.*(1.-cds[i]/[4.,3.,7.][i]),2.,tint);
                batch.text(x+6.,y+6.,1.28,&label,tint);
            }
        }
        // 7. Bottom-left Controls / Mods micro-pill
        let footer = if hud.loaded_mods_count > 0 {
            format!("WASD:MOVE F:ATK V/RMB:BLK TAB:LOCK C:DASH E:USE Q:POT P:PAUSE | MODS:{}", hud.loaded_mods_count)
        } else {
            "WASD:MOVE F:ATK V/RMB:BLK TAB:LOCK C:DASH E:USE Q:POT F5/F9:SAVE P:PAUSE".into()
        };
        batch.text(14.0, h - 18.0, 1.2, &footer, [0.72, 0.78, 0.88, 0.75]);

        if batch.verts.is_empty() {
            return;
        }

        let needed = batch.verts.len();
        let recreate = match &self.vertex_buf {
            Some((cap, _)) => *cap < needed,
            None => true,
        };
        if recreate {
            let cap = needed.next_power_of_two().max(1024);
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("luro_hud_vbuf"),
                size: (cap * std::mem::size_of::<HudVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_buf = Some((cap, buf));
        }
        let Some((_, buf)) = &self.vertex_buf else { return };
        queue.write_buffer(buf, 0, bytemuck::cast_slice(&batch.verts));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("luro_hud_encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("luro_hud_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, buf.slice(0..(needed * std::mem::size_of::<HudVertex>()) as u64));
            pass.draw(0..needed as u32, 0..1);
        }
        queue.submit(Some(encoder.finish()));
    }
}

struct HudBatch {
    w: f32,
    h: f32,
    verts: Vec<HudVertex>,
}

impl HudBatch {
    fn new(w: f32, h: f32) -> Self {
        Self {
            w: w.max(1.0),
            h: h.max(1.0),
            verts: Vec::with_capacity(4096),
        }
    }

    fn ndc(&self, x: f32, y: f32) -> [f32; 2] {
        [(x / self.w) * 2.0 - 1.0, 1.0 - (y / self.h) * 2.0]
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let p0 = self.ndc(x, y);
        let p1 = self.ndc(x + w, y);
        let p2 = self.ndc(x + w, y + h);
        let p3 = self.ndc(x, y + h);
        self.verts.extend_from_slice(&[
            HudVertex { pos: p0, color },
            HudVertex { pos: p1, color },
            HudVertex { pos: p2, color },
            HudVertex { pos: p0, color },
            HudVertex { pos: p2, color },
            HudVertex { pos: p3, color },
        ]);
    }

    fn border(&mut self, x: f32, y: f32, w: f32, h: f32, t: f32, color: [f32; 4]) {
        self.rect(x, y, w, t, color);
        self.rect(x, y + h - t, w, t, color);
        self.rect(x, y, t, h, color);
        self.rect(x + w - t, y, t, h, color);
    }

    /// Renders ASCII text using an embedded crisp 5x7 pixel bitmap font (0 external font assets).
    fn text(&mut self, mut x: f32, y: f32, scale: f32, text: &str, color: [f32; 4]) {
        let px = scale.max(1.0);
        for ch in text.chars().take(68) {
            let up = normalize_ascii(ch);
            if let Some(rows) = glyph_5x7(up) {
                for (r, bits) in rows.iter().enumerate() {
                    for c in 0..5 {
                        if (bits >> (4 - c)) & 1 != 0 {
                            self.rect(x + c as f32 * px, y + r as f32 * px, px, px, color);
                        }
                    }
                }
            }
            x += 6.0 * px;
        }
    }
}

fn normalize_ascii(ch: char) -> char {
    match ch {
        'á' | 'Á' => 'A',
        'é' | 'É' => 'E',
        'í' | 'Í' => 'I',
        'ó' | 'Ó' => 'O',
        'ú' | 'Ú' => 'U',
        'ñ' | 'Ñ' => 'N',
        other => other.to_ascii_uppercase(),
    }
}

/// Crisp 5x7 monochrome bitmap glyphs (5 bits wide × 7 rows).
fn glyph_5x7(c: char) -> Option<[u8; 7]> {
    Some(match c {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        ':' => [0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '/' => [0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        ' ' => return None,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate_wgsl_with_naga;

    #[test]
    fn hud_wgsl_passes_naga_and_renders_offscreen_on_gpu() {
        validate_wgsl_with_naga(HUD_WGSL).expect("HUD WGSL must pass naga validation");

        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            }))
        });
        let Some(adapter) = adapter else { return };
        let Ok((device, queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default(), None))
        else {
            return;
        };

        let fmt = wgpu::TextureFormat::Bgra8UnormSrgb;
        let mut hud_renderer = GpuHudRenderer::new(&device, fmt);
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("hud_test_tex"),
            size: wgpu::Extent3d { width: 640, height: 360, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let doc = luro_core::SceneDocument::default_starter(SceneMode::D3);
        let world = LuroWorld::from_scene(&doc);
        let state = StandaloneHudState {
            skills: None,
            player_hp: 85.0,
            player_max_hp: 100.0,
            score: 250,
            enemies_defeated: 2,
            potions: 3,
            sword_damage: 50.0,
            boss_hud: Some(("TITAN BOSS".into(), 120.0, 180.0, "ENRAGED".into())),
            quests: vec![("COLLECT CRYSTALS".into(), 3, 5, false)],
            dialogue: Some((
                "ELDER".into(),
                "WELCOME TO LURO!".into(),
                vec![("[1] POTION 25".into(), true), ("[2] SWORD 50".into(), true)],
            )),
            nearby_hint: None,
            status_banner: None,
            loaded_mods_count: 1,
            combo_step: 3,
            player_blocking: false,
            lock_on_screen: Some((0.5, 0.45, "TITAN BOSS".into())),
        };
        hud_renderer.render_hud(&device, &queue, &view, 640, 360, &world, &state);
    }
}
