//! Editor Fonts, Unreal-5 Dark Theme, DockStyle, Asset Scanners & Shared UI Helpers.

use crate::*;

pub(crate) fn configure_luro_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    let mut load_font = |name: &str, candidates: &[&str]| -> bool {
        for &path in candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_string(), egui::FontData::from_owned(bytes).into());
                return true;
            }
        }
        false
    };

    // Load crisp native OS UI font (Segoe UI on Windows, SF/DejaVu on macOS/Linux)
    if load_font(
        "luro_ui_sans",
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            "/System/Library/Fonts/SFNS.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ],
    ) {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "luro_ui_sans".to_string());
    }

    // Load native symbol & emoji fallbacks so Unicode symbols / user emojis never render as tofu boxes
    if load_font(
        "luro_ui_sym",
        &[
            r"C:\Windows\Fonts\seguisym.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ],
    ) {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("luro_ui_sym".to_string());
    }
    if load_font("luro_ui_emoji", &[r"C:\Windows\Fonts\seguiemj.ttf"]) {
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("luro_ui_emoji".to_string());
    }

    // Load crisp native monospace font (Consolas on Windows) for Luau / WGSL / Console
    if load_font(
        "luro_ui_mono",
        &[
            r"C:\Windows\Fonts\consola.ttf",
            "/System/Library/Fonts/Menlo.ttc",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        ],
    ) {
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "luro_ui_mono".to_string());
    }

    ctx.set_fonts(fonts);
}

pub(crate) fn apply_luro_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    // Unreal Engine 5.4 / Unity Dark Studio Slate Palette
    visuals.window_fill = egui::Color32::from_rgb(17, 20, 27);
    visuals.panel_fill = egui::Color32::from_rgb(20, 24, 32);
    visuals.faint_bg_color = egui::Color32::from_rgb(26, 31, 42);
    visuals.extreme_bg_color = egui::Color32::from_rgb(12, 15, 21);
    visuals.code_bg_color = egui::Color32::from_rgb(13, 17, 24);
    visuals.window_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(42, 50, 68));
    visuals.window_rounding = egui::Rounding::same(8.0);
    visuals.menu_rounding = egui::Rounding::same(7.0);

    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(24, 29, 39);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(36, 43, 58));
    visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(214, 222, 236));
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(5.0);

    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(32, 38, 52);
    visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(46, 55, 74));
    visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(230, 236, 246));
    visuals.widgets.inactive.rounding = egui::Rounding::same(5.0);

    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(42, 51, 70);
    visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));
    visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.widgets.hovered.rounding = egui::Rounding::same(5.0);

    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(14, 116, 178);
    visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(125, 211, 252));
    visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, egui::Color32::WHITE);
    visuals.widgets.active.rounding = egui::Rounding::same(5.0);

    visuals.selection.bg_fill = egui::Color32::from_rgba_unmultiplied(14, 165, 233, 64);
    visuals.selection.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(56, 189, 248));

    let mut style = (*ctx.style()).clone();
    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(7.0, 6.0);
    style.spacing.button_padding = egui::vec2(9.0, 4.5);
    style.spacing.window_margin = egui::Margin::same(10.0);
    style.spacing.scroll.bar_width = 7.0;
    ctx.set_style(style);
}

pub(crate) fn luro_dock_style(ctx: &egui::Context) -> DockStyle {
    let mut style = DockStyle::from_egui(ctx.style().as_ref());
    style.main_surface_border_stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(30, 36, 49));
    style.tab_bar.bg_fill = egui::Color32::from_rgb(13, 16, 23);
    style.tab_bar.height = 28.0;
    style.tab_bar.hline_color = egui::Color32::from_rgb(36, 44, 62);
    style.tab.active.bg_fill = egui::Color32::from_rgb(22, 27, 37);
    style.tab.active.outline_color = egui::Color32::from_rgb(56, 189, 248);
    style.tab.active.text_color = egui::Color32::from_rgb(241, 245, 249);
    style.tab.focused.bg_fill = egui::Color32::from_rgb(25, 31, 43);
    style.tab.focused.outline_color = egui::Color32::from_rgb(56, 189, 248);
    style.tab.focused.text_color = egui::Color32::WHITE;
    style.tab.inactive.bg_fill = egui::Color32::from_rgb(15, 19, 27);
    style.tab.inactive.text_color = egui::Color32::from_rgb(142, 154, 176);
    style.tab.hovered.bg_fill = egui::Color32::from_rgb(28, 35, 49);
    style.tab.hovered.text_color = egui::Color32::from_rgb(226, 232, 240);
    style.tab.tab_body.bg_fill = egui::Color32::from_rgb(20, 24, 32);
    style.tab.tab_body.stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(32, 39, 54));
    style.tab.tab_body.inner_margin = egui::Margin::same(8.0);
    style.separator.width = 2.0;
    style.separator.color_idle = egui::Color32::from_rgb(10, 13, 19);
    style.separator.color_hovered = egui::Color32::from_rgb(56, 189, 248);
    style.separator.color_dragged = egui::Color32::from_rgb(125, 211, 252);
    style
}

pub(crate) const HIERARCHY_CATEGORIES: &[&str] = &[
    "Personajes",
    "Estructuras",
    "Entorno y Terreno",
    "Coleccionables",
    "Enemigos",
    "Luces y Cámaras",
    "Objetos y Props",
];

pub(crate) fn categorize_entity(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("player") || l.contains("hero") || l.contains("cart") || l.contains("cannon") || l.contains("wheel") {
        "Personajes"
    } else if l.contains("house")
        || l.contains("cottage")
        || l.contains("tower")
        || l.contains("portal")
        || l.contains("arch")
        || l.contains("spire")
        || l.contains("gate")
    {
        "Estructuras"
    } else if l.contains("terrain")
        || l.contains("ground")
        || l.contains("backdrop")
        || l.contains("background")
        || l.contains("cloud")
        || l.contains("tree")
        || l.contains("pine")
        || l.contains("rock")
        || l.contains("boulder")
        || l.contains("water")
        || l.contains("lagoon")
        || l.contains("lava")
    {
        "Entorno y Terreno"
    } else if l.contains("crystal") || l.contains("coin") || l.contains("chest") || l.contains("orb") || l.contains("energy") || l.contains("egg") {
        "Coleccionables"
    } else if l.contains("sentinel") || l.contains("enemy") || l.contains("guard") || l.contains("bird") {
        "Enemigos"
    } else if l.contains("light") || l.contains("sun") || l.contains("camera") || l.contains("beacon") {
        "Luces y Cámaras"
    } else {
        "Objetos y Props"
    }
}

pub(crate) fn entity_badge_color(name: &str) -> egui::Color32 {
    let l = name.to_lowercase();
    if l.contains("player") || l.contains("hero") {
        egui::Color32::from_rgb(56, 189, 248) // Cyan-blue Character
    } else if l.contains("light") || l.contains("sun") || l.contains("beacon") || l.contains("camera") {
        egui::Color32::from_rgb(250, 204, 21) // Gold Light/Camera
    } else if l.contains("water") || l.contains("lagoon") {
        egui::Color32::from_rgb(14, 165, 233) // Deep Water
    } else if l.contains("tree") || l.contains("pine") || l.contains("terrain") || l.contains("ground") {
        egui::Color32::from_rgb(52, 211, 153) // Emerald Nature
    } else if l.contains("crystal") || l.contains("coin") || l.contains("chest") || l.contains("orb") || l.contains("energy") {
        egui::Color32::from_rgb(192, 132, 252) // Violet Collectible
    } else if l.contains("sentinel") || l.contains("enemy") || l.contains("guard") {
        egui::Color32::from_rgb(244, 63, 94) // Crimson Enemy
    } else if l.contains("house") || l.contains("cottage") || l.contains("tower") || l.contains("portal") || l.contains("arch") || l.contains("gate") {
        egui::Color32::from_rgb(245, 158, 11) // Amber Architecture
    } else {
        egui::Color32::from_rgb(148, 163, 184) // Neutral Prop
    }
}

pub(crate) fn entity_short_tag(name: &str) -> &'static str {
    let l = name.to_lowercase();
    if l.contains("player") || l.contains("hero") {
        "CHAR"
    } else if l.contains("light") || l.contains("sun") || l.contains("beacon") {
        "LGT"
    } else if l.contains("camera") {
        "CAM"
    } else if l.contains("water") || l.contains("lagoon") {
        "H2O"
    } else if l.contains("tree") || l.contains("pine") || l.contains("terrain") || l.contains("ground") {
        "ENV"
    } else if l.contains("crystal") || l.contains("coin") || l.contains("chest") {
        "ITEM"
    } else if l.contains("sentinel") || l.contains("enemy") {
        "NPC"
    } else if l.contains("house") || l.contains("cottage") || l.contains("tower") || l.contains("portal") || l.contains("arch") {
        "ARCH"
    } else {
        "OBJ"
    }
}

pub(crate) fn project_root_for_scene(scene_path: &str) -> PathBuf {
    let p = std::path::Path::new(scene_path);
    if let Some(parent) = p.parent() {
        if parent.file_name().and_then(|n| n.to_str()) == Some("scenes") {
            if let Some(root) = parent.parent() {
                if !root.as_os_str().is_empty() {
                    return root.to_path_buf();
                }
            }
        } else if !parent.as_os_str().is_empty() {
            return parent.to_path_buf();
        }
    }
    PathBuf::from(".")
}

pub(crate) fn scan_sprites_dir(scene_path: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let dir = project_root_for_scene(scene_path).join("assets/sprites");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("png")
                || ext.eq_ignore_ascii_case("jpg")
                || ext.eq_ignore_ascii_case("jpeg")
                || ext.eq_ignore_ascii_case("webp")
            {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    let norm = p.to_string_lossy().replace('\\', "/");
                    let clean = norm.strip_prefix("./").unwrap_or(&norm).to_string();
                    out.push((stem.to_string(), clean));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(crate) fn scan_prefabs_dir_for(scene_path: &str) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let dir = project_root_for_scene(scene_path).join("assets/prefabs");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("lprefab") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push((stem.to_string(), p));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(crate) fn scan_materials_dir_for(scene_path: &str) -> Vec<(String, PathBuf, [f32; 4])> {
    let mut out = Vec::new();
    let dir = project_root_for_scene(scene_path).join("assets/materials");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("lmat") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    let color = MaterialDocument::load_from_file(&p)
                        .map(|m| m.base_color)
                        .unwrap_or([0.56, 0.72, 0.96, 1.0]);
                    out.push((stem.to_string(), p, color));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(crate) fn scan_glb_models_dir_for(scene_path: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let dir = project_root_for_scene(scene_path).join("assets/models");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("glb") || ext.eq_ignore_ascii_case("gltf") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.push((stem.to_string(), p.to_string_lossy().replace('\\', "/")));
                }
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(crate) fn rgba_to_color32(c: [f32; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        (c[0].clamp(0.0, 1.0) * 255.0) as u8,
        (c[1].clamp(0.0, 1.0) * 255.0) as u8,
        (c[2].clamp(0.0, 1.0) * 255.0) as u8,
        (c[3].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

pub(crate) fn draw_ui_widget_visual(
    painter: &egui::Painter,
    rect: egui::Rect,
    widget: &UiWidget,
    selected: bool,
    live_stats: Option<(u32, u32)>,
) {
    let bg = rgba_to_color32(widget.bg_color);
    let fg = rgba_to_color32(widget.text_color);

    match &widget.kind {
        UiWidgetKind::Panel => {
            painter.rect_filled(rect, 6.0, bg);
            painter.rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(60)));
        }
        UiWidgetKind::Label { text, font_size } => {
            painter.rect_filled(rect, 5.0, bg);
            let rendered = if let Some((score, collected)) = live_stats {
                text.replace("{score}", &score.to_string())
                    .replace("{collected}", &collected.to_string())
            } else {
                text.replace("{score}", "125").replace("{collected}", "5")
            };
            let scaled_font = (*font_size * (rect.height() / 34.0)).clamp(9.0, 28.0);
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                rendered,
                egui::FontId::proportional(scaled_font),
                fg,
            );
        }
        UiWidgetKind::Button { label, .. } => {
            painter.rect_filled(rect, 8.0, bg);
            painter.rect_stroke(rect, 8.0, egui::Stroke::new(1.5_f32, egui::Color32::from_white_alpha(120)));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional((rect.height() * 0.40).clamp(9.0, 22.0)),
                fg,
            );
        }
        UiWidgetKind::ProgressBar { label, value, max_value, fill_color } => {
            painter.rect_filled(rect, 6.0, bg);
            let ratio = (*value / max_value.max(1.0)).clamp(0.0, 1.0);
            let inner = rect.shrink(3.0);
            let fill_rect = egui::Rect::from_min_size(inner.min, egui::vec2(inner.width() * ratio, inner.height()));
            painter.rect_filled(fill_rect, 4.0, rgba_to_color32(*fill_color));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("{label} {:.0}/{:.0}", value, max_value),
                egui::FontId::proportional((rect.height() * 0.48).clamp(8.5, 18.0)),
                fg,
            );
        }
        UiWidgetKind::TouchJoystick { .. } => {
            let r = (rect.width().min(rect.height()) * 0.48).max(12.0);
            painter.circle_filled(rect.center(), r, bg);
            painter.circle_stroke(rect.center(), r, egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(150)));
            painter.circle_filled(rect.center(), r * 0.38, egui::Color32::from_white_alpha(145));
        }
        UiWidgetKind::TouchButton { label, .. } => {
            let r = (rect.width().min(rect.height()) * 0.48).max(12.0);
            painter.circle_filled(rect.center(), r, bg);
            painter.circle_stroke(rect.center(), r, egui::Stroke::new(2.0_f32, egui::Color32::from_white_alpha(170)));
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional((r * 0.38).clamp(8.0, 18.0)),
                fg,
            );
        }
    }

    if selected {
        painter.rect_stroke(
            rect.expand(2.0),
            6.0,
            egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(56, 189, 248)),
        );
    }
}

pub(crate) const ETERNUM_SCENE_PATH: &str = "examples/eternum_vertical_slice/scenes/main.lscene";
pub(crate) const ETERNUM_CATALOG_PATH: &str = "examples/eternum_vertical_slice/rules/catalog.json";

/// Detects the CCG project directory corresponding to a `.lscene` path (if `rules/catalog.json` exists).
pub(crate) fn ccg_project_dir_for_scene(scene_path: &str) -> Option<String> {
    let p = std::path::Path::new(scene_path);
    let candidate = p.parent().and_then(|s| {
        if s.file_name().and_then(|n| n.to_str()) == Some("scenes") {
            s.parent()
        } else {
            Some(s)
        }
    })?;
    if candidate.join("rules/catalog.json").is_file() {
        return Some(candidate.to_string_lossy().replace('\\', "/"));
    }
    None
}

pub(crate) fn load_recent_projects() -> Vec<(String, String)> {
    let mut list = if let Ok(raw) = std::fs::read_to_string(".luro/recent_projects.json") {
        serde_json::from_str::<Vec<(String, String)>>(&raw).unwrap_or_default()
    } else {
        Vec::new()
    };
    if list.is_empty() {
        list = vec![
            (
                "Eternum: The War of Realms (CCG 3D)".into(),
                ETERNUM_SCENE_PATH.into(),
            ),
            (
                "Picapiedras Egg Defense (2D · MCP)".into(),
                "examples/picapiedras_egg_defense/scenes/main.lscene".into(),
            ),
            (
                "Luro Chronicles — Nivel 1 (Valle)".into(),
                "examples/luro_chronicles/scenes/level1_valley.lscene".into(),
            ),
            (
                "Luro Chronicles — Nivel 2 (Ciudadela Boss)".into(),
                "examples/luro_chronicles/scenes/level2_citadel.lscene".into(),
            ),
            (
                "Aventura RPG 3D (Demo)".into(),
                "examples/adventure_3d/scenes/main.lscene".into(),
            ),
            (
                "Plataformas 2D (Demo)".into(),
                "examples/platformer_2d/scenes/main.lscene".into(),
            ),
        ];
    } else if std::path::Path::new(ETERNUM_SCENE_PATH).is_file()
        && !list.iter().any(|(_, p)| p == ETERNUM_SCENE_PATH)
    {
        list.insert(
            0,
            (
                "Eternum: The War of Realms (CCG 3D)".into(),
                ETERNUM_SCENE_PATH.into(),
            ),
        );
    }
    list
}

pub(crate) fn record_recent_project(list: &mut Vec<(String, String)>, name: &str, path: &str) {
    list.retain(|(_, p)| p != path);
    list.insert(0, (name.to_string(), path.to_string()));
    list.truncate(12);
    let _ = std::fs::create_dir_all(".luro");
    if let Ok(json) = serde_json::to_string_pretty(list) {
        let _ = std::fs::write(".luro/recent_projects.json", json);
    }
}

