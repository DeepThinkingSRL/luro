#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PostProcessSettings {
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub ssao_strength: f32,
    pub saturation: f32,
    pub contrast: f32,
    pub vignette: f32,
    pub chromatic_aberration: f32,
    pub fog_scale: f32,
    pub dof_strength: f32,
    pub dof_focus_distance: f32,
    pub dof_focus_range: f32,
}

impl Default for PostProcessSettings {
    fn default() -> Self {
        Self::cinematic_ue5()
    }
}

impl PostProcessSettings {
    pub fn cinematic_ue5() -> Self {
        Self {
            exposure: 1.05,
            bloom_intensity: 0.52,
            ssao_strength: 1.0,
            saturation: 1.07,
            contrast: 1.02,
            vignette: 0.24,
            chromatic_aberration: 0.0,
            fog_scale: 1.0,
            dof_strength: 0.0,
            dof_focus_distance: 14.0,
            dof_focus_range: 10.0,
        }
    }

    pub fn golden_hour() -> Self {
        Self {
            exposure: 0.79,
            bloom_intensity: 0.32,
            ssao_strength: 1.22,
            saturation: 1.13,
            contrast: 1.10,
            vignette: 0.46,
            fog_scale: 1.38,
            ..Self::default()
        }
    }

    pub fn vibrant_fantasy() -> Self {
        Self {
            exposure: 1.15,
            bloom_intensity: 0.68,
            ssao_strength: 0.85,
            saturation: 1.28,
            contrast: 1.06,
            vignette: 0.16,
            chromatic_aberration: 0.0,
            fog_scale: 0.75,
            dof_strength: 0.25,
            dof_focus_distance: 16.0,
            dof_focus_range: 12.0,
        }
    }

    pub fn noir_moody() -> Self {
        Self {
            exposure: 0.88,
            bloom_intensity: 0.32,
            ssao_strength: 1.30,
            saturation: 0.35,
            contrast: 1.24,
            vignette: 0.58,
            chromatic_aberration: 0.0025,
            fog_scale: 1.45,
            dof_strength: 0.45,
            dof_focus_distance: 12.0,
            dof_focus_range: 8.0,
        }
    }

    pub fn cyber_neon() -> Self {
        Self {
            exposure: 1.12,
            bloom_intensity: 1.05,
            ssao_strength: 1.05,
            saturation: 1.36,
            contrast: 1.15,
            vignette: 0.38,
            chromatic_aberration: 0.0045,
            fog_scale: 1.15,
            dof_strength: 0.35,
            dof_focus_distance: 14.0,
            dof_focus_range: 9.0,
        }
    }
}
