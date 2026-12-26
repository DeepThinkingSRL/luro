//! Optional stage atmosphere of a scene (Cinema 43).
//!
//! * `fog`: depth-aware fog with a start distance, an extinction density, a color, a maximum
//!   opacity and an exponential height falloff above a base height. The renderer applies it
//!   per pixel from the scene depth, so near actors stay clear and far walls fade.
//! * `volumes`: bounded world-space particle volumes (rain streaks, dust motes, snow). Each
//!   particle is a pure function of the seed, the volume name, its index and the timeline
//!   time: rain falls at its terminal speed under gravity plus wind, dust drifts with wind
//!   and seeded turbulence, and every particle wraps inside its box. Nothing is simulated
//!   or cached, so seeking, scrubbing and cuts give the same frame, and no particle or rain
//!   streak ever leaves its box.
//!
//! This module holds data, validation and the pure math shared by the renderer and the MCP
//! server. Without `SceneDocument.cinema_atmosphere` nothing changes.
use crate::stage::StageScope;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Maximum number of particle volumes.
pub const MAX_VOLUMES: usize = 8;
/// Maximum particles of one volume.
pub const MAX_VOLUME_PARTICLES: u32 = 6000;
/// Maximum particles of all volumes together (bounds per-frame work and vertex memory).
pub const MAX_PARTICLES: u32 = 12000;
/// Smallest and largest box edge in metres.
pub const MIN_EXTENT: f32 = 0.05;
pub const MAX_EXTENT: f32 = 200.;
/// Width of the alpha fade at the faces of a volume (metres, at most a quarter of the edge).
pub const EDGE_FADE: f32 = 0.15;
/// Midpoint samples of the fog integral (the renderer uses the same count).
pub const FOG_STEPS: usize = 16;

fn is_default<T: Default + PartialEq>(t: &T) -> bool {
    *t == T::default()
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StageAtmosphere {
    #[serde(skip_serializing_if = "is_default")]
    pub scope: StageScope,
    /// Seed of every particle position and phase.
    #[serde(skip_serializing_if = "is_default")]
    pub seed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog: Option<DepthFog>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<ParticleVolume>,
}

fn fog_color() -> [f32; 3] {
    [0.55, 0.6, 0.66]
}

fn one() -> f32 {
    1.
}

/// Depth-aware fog. Density at height `y` is `density * exp(-height_falloff * (y - base_height))`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DepthFog {
    /// Extinction per metre at the base height (above 0, at most 2).
    pub density: f32,
    /// Linear color 0 to 4.
    #[serde(default = "fog_color")]
    pub color: [f32; 3],
    /// Metres from the camera before fog starts (0 to 1000).
    #[serde(default)]
    pub start: f32,
    /// World height where the density equals `density` (-1000 to 1000).
    #[serde(default)]
    pub base_height: f32,
    /// Exponential thinning per metre above the base height (0 uniform, at most 10).
    #[serde(default)]
    pub height_falloff: f32,
    /// Largest opacity fog can reach (0 to 1).
    #[serde(default = "one")]
    pub max_opacity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleKind {
    /// Streaks falling at about 9 m/s, stretched along their velocity.
    Rain,
    /// Slow motes drifting with wind and turbulence.
    Dust,
    /// Flakes falling at about 1 m/s with sway.
    Snow,
}

/// A world-space axis-aligned box of particles. Optional values default per kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleVolume {
    /// Unique name, 1 to 64 characters; it also seeds the volume.
    pub name: String,
    pub kind: ParticleKind,
    /// Lower and upper corners in world metres.
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub count: u32,
    /// Wind velocity in m/s (each component -40 to 40).
    #[serde(default, skip_serializing_if = "is_default")]
    pub wind: [f32; 3],
    /// Terminal fall speed under gravity in m/s (0 to 30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fall_speed: Option<f32>,
    /// Seeded sway amplitude in metres (0 to 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turbulence: Option<f32>,
    /// Half width of a particle in metres (0.0005 to 0.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// Exposure time in seconds; a streak is `velocity * streak` long (0 to 0.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streak: Option<f32>,
    /// Linear rgb 0 to 4 and alpha 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 4]>,
}

/// Values of a volume after the kind defaults and the overrides.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResolvedVolume {
    pub velocity: Vec3,
    pub turbulence: f32,
    pub size: f32,
    pub streak: f32,
    pub color: [f32; 4],
}

/// One drawn particle: a streak from `tail` to `head` (equal for motes).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub head: Vec3,
    pub tail: Vec3,
    pub size: f32,
    pub color: [f32; 4],
}

impl ParticleKind {
    /// `(fall_speed, turbulence, size, streak, color)`.
    fn base(self) -> (f32, f32, f32, f32, [f32; 4]) {
        match self {
            Self::Rain => (9., 0., 0.004, 1. / 30., [0.7, 0.78, 0.9, 0.35]),
            Self::Dust => (0., 0.12, 0.006, 0., [1., 0.92, 0.8, 0.5]),
            Self::Snow => (1., 0.25, 0.015, 0., [0.95, 0.97, 1., 0.8]),
        }
    }
}

fn finite_in(v: f32, lo: f32, hi: f32) -> bool {
    (lo..=hi).contains(&v)
}

fn opt_in(v: Option<f32>, lo: f32, hi: f32) -> bool {
    v.is_none_or(|v| finite_in(v, lo, hi))
}

/// SplitMix64 finaliser: a fixed, platform-independent integer hash.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Uniform value in `[0, 1)`.
fn unit(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// FNV-1a of a volume name, so reordering volumes keeps their patterns.
fn name_hash(name: &str) -> u64 {
    name.bytes().fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x0100_0000_01B3)
    })
}

fn wrap(v: f64, e: f64) -> f64 {
    (v - (v / e).floor() * e).clamp(0., e)
}

impl DepthFog {
    /// Density at world height `y`.
    pub fn density_at(&self, y: f32) -> f32 {
        if self.height_falloff <= 0. {
            return self.density;
        }
        self.density
            * (-self.height_falloff * (y - self.base_height))
                .clamp(-30., 30.)
                .exp()
    }

    /// Fog opacity between an eye and a visible point.
    pub fn opacity(&self, eye: Vec3, point: Vec3) -> f32 {
        let ray = point - eye;
        let dist = ray.length();
        let len = dist - self.start;
        if !(len > 0.) {
            return 0.;
        }
        let dir = ray / dist;
        let step = len / FOG_STEPS as f32;
        let from = eye.y + dir.y * self.start;
        let optical = (0..FOG_STEPS)
            .map(|i| self.density_at(from + dir.y * step * (i as f32 + 0.5)))
            .sum::<f32>()
            * step;
        (1. - (-optical).exp()).min(self.max_opacity)
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(self.density > 0.
            && self.density <= 2.
            && self.color.iter().all(|c| finite_in(*c, 0., 4.))
            && finite_in(self.start, 0., 1000.)
            && finite_in(self.base_height, -1000., 1000.)
            && finite_in(self.height_falloff, 0., 10.)
            && finite_in(self.max_opacity, 0., 1.))
        {
            return Err("Invalid atmosphere.fog (density above 0 to 2 per metre, color 0 to 4, start 0 to 1000 m, base_height -1000 to 1000 m, height_falloff 0 to 10, max_opacity 0 to 1)".into());
        }
        Ok(())
    }
}

impl ParticleVolume {
    pub fn resolve(&self) -> ResolvedVolume {
        let b = self.kind.base();
        let fall = self.fall_speed.unwrap_or(b.0);
        ResolvedVolume {
            velocity: Vec3::from_array(self.wind) - Vec3::Y * fall,
            turbulence: self.turbulence.unwrap_or(b.1),
            size: self.size.unwrap_or(b.2),
            streak: self.streak.unwrap_or(b.3),
            color: self.color.unwrap_or(b.4),
        }
    }

    pub fn lo(&self) -> Vec3 {
        Vec3::from_array(self.min)
    }

    pub fn hi(&self) -> Vec3 {
        Vec3::from_array(self.max)
    }

    pub fn extent(&self) -> Vec3 {
        self.hi() - self.lo()
    }

    /// Whether `p` is inside the box (1 mm tolerance).
    pub fn contains(&self, p: Vec3) -> bool {
        let e = 1e-3;
        p.cmpge(self.lo() - e).all() && p.cmple(self.hi() + e).all()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > 64 {
            return Err("Particle volume names must be 1 to 64 characters".into());
        }
        let name = &self.name;
        let e = self.extent();
        if !(self
            .min
            .iter()
            .chain(&self.max)
            .all(|v| finite_in(*v, -10_000., 10_000.))
            && e.cmpge(Vec3::splat(MIN_EXTENT)).all()
            && e.cmple(Vec3::splat(MAX_EXTENT)).all())
        {
            return Err(format!("Volume {name}: min and max must be finite corners within 10 km with every edge {MIN_EXTENT} to {MAX_EXTENT} m (min below max)"));
        }
        if !(1..=MAX_VOLUME_PARTICLES).contains(&self.count) {
            return Err(format!(
                "Volume {name}: count must be 1 to {MAX_VOLUME_PARTICLES}"
            ));
        }
        let color_ok = self.color.is_none_or(|c| {
            c[..3].iter().all(|v| finite_in(*v, 0., 4.)) && finite_in(c[3], 0., 1.)
        });
        if !(self.wind.iter().all(|w| finite_in(*w, -40., 40.))
            && opt_in(self.fall_speed, 0., 30.)
            && opt_in(self.turbulence, 0., 2.)
            && opt_in(self.size, 0.0005, 0.2)
            && opt_in(self.streak, 0., 0.1)
            && color_ok)
        {
            return Err(format!("Invalid volume {name} (wind -40 to 40 m/s per axis, fall_speed 0 to 30 m/s, turbulence 0 to 2 m, size 0.0005 to 0.2 m, streak 0 to 0.1 s, color rgb 0 to 4 and alpha 0 to 1)"));
        }
        Ok(())
    }

    /// Appends this volume's particles at timeline `time`.
    pub fn sample_into(&self, seed: u32, time: f32, out: &mut Vec<Particle>) {
        let r = self.resolve();
        let (lo, hi, e) = (self.lo(), self.hi(), self.extent());
        let ed = [e.x as f64, e.y as f64, e.z as f64];
        let v = [
            r.velocity.x as f64,
            r.velocity.y as f64,
            r.velocity.z as f64,
        ];
        let t = time as f64;
        let tb = r.turbulence as f64;
        let fade = (e * 0.25).min(Vec3::splat(EDGE_FADE));
        let back = r.velocity * r.streak;
        let key = mix(name_hash(&self.name) ^ mix(seed as u64));
        for i in 0..self.count {
            let base = mix(key ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let u = |lane: u64| unit(mix(base ^ lane.wrapping_mul(0xD6E8_FEB8_6659_FD93)));
            let sway = |lane: u64| {
                let w = 0.35 + 0.8 * u(lane);
                tb * (w * t + u(lane + 3) * std::f64::consts::TAU).sin()
            };
            // Vertical wrap first; every wrap starts a new cycle at a new lateral position.
            let y_raw = u(1) * ed[1] + v[1] * t + 0.5 * sway(14);
            let k = (y_raw / ed[1]).floor();
            let y = wrap(y_raw, ed[1]);
            let cycle = mix(base ^ mix(k as i64 as u64));
            let ru = |lane: u64| unit(mix(cycle ^ lane));
            let x = wrap(u(0) * ed[0] + v[0] * t + sway(10) + ru(1) * ed[0], ed[0]);
            let z = wrap(u(2) * ed[2] + v[2] * t + sway(12) + ru(2) * ed[2], ed[2]);
            let head = (lo + Vec3::new(x as f32, y as f32, z as f32)).clamp(lo, hi);
            // The streak runs back along the velocity and is shortened at the box faces.
            let mut s = 1f32;
            for a in 0..3 {
                let b = back[a];
                if b.abs() > 1e-9 {
                    let room = if b > 0. {
                        head[a] - lo[a]
                    } else {
                        hi[a] - head[a]
                    };
                    s = s.min((room / b.abs()).max(0.));
                }
            }
            let tail = head - back * s;
            let d = (head - lo).min(hi - head);
            let mut k_fade = 1f32;
            for a in 0..3 {
                k_fade *= (d[a] / fade[a]).clamp(0., 1.);
            }
            let mut color = r.color;
            color[3] *= k_fade;
            out.push(Particle {
                head,
                tail,
                size: r.size,
                color,
            });
        }
    }
}

impl StageAtmosphere {
    pub fn is_empty(&self) -> bool {
        self.fog.is_none() && self.volumes.is_empty()
    }

    /// Whether the atmosphere applies with this cinematic cursor.
    pub fn active(&self, cursor: Option<f32>) -> bool {
        self.scope == StageScope::Always || cursor.is_some()
    }

    pub fn particle_count(&self) -> u32 {
        self.volumes.iter().map(|v| v.count).sum()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.is_empty() {
            return Err("cinema_atmosphere needs fog or particle volumes".into());
        }
        if let Some(f) = &self.fog {
            f.validate()?;
        }
        if self.volumes.len() > MAX_VOLUMES {
            return Err(format!(
                "An atmosphere has at most {MAX_VOLUMES} particle volumes"
            ));
        }
        for (i, v) in self.volumes.iter().enumerate() {
            v.validate()?;
            if self.volumes[..i].iter().any(|o| o.name == v.name) {
                return Err(format!("Particle volume {} is listed twice", v.name));
            }
        }
        if self.particle_count() > MAX_PARTICLES {
            return Err(format!(
                "An atmosphere draws at most {MAX_PARTICLES} particles in total"
            ));
        }
        Ok(())
    }

    /// Every particle at timeline `time`, volume by volume in order.
    pub fn sample(&self, time: f32) -> Vec<Particle> {
        let mut out = Vec::with_capacity(self.particle_count() as usize);
        for v in &self.volumes {
            v.sample_into(self.seed, time, &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SceneDocument, SceneMode};

    const STORM: &str = r#"(seed:7,volumes:[(name:"Rain",kind:rain,min:(-2,0,4),max:(2,3,6),count:400,wind:(1.5,0,0)),(name:"Dust",kind:dust,min:(-1,0.5,0),max:(1,2,1),count:120)])"#;

    fn storm() -> StageAtmosphere {
        ron::from_str(STORM).unwrap()
    }

    fn atmo(text: &str) -> StageAtmosphere {
        ron::from_str(&format!("#![enable(implicit_some)]\n{text}"))
            .unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    fn vol(extra: &str) -> String {
        format!("(volumes:[(name:\"Rain\",kind:rain,min:(0,0,0),max:(2,3,1),count:50{extra})])")
    }

    #[test]
    fn validation_refuses_unknown_invalid_and_unbounded_controls() {
        storm().validate().unwrap();
        atmo("(fog:(density:0.1))").validate().unwrap();
        atmo(&vol("")).validate().unwrap();
        let mut bad: Vec<String> = [
            "()",
            "(fog:(density:0))",
            "(fog:(density:3))",
            "(fog:(density:0.1,height_falloff:11))",
            "(fog:(density:0.1,max_opacity:1.5))",
            "(fog:(density:0.1,start:-1))",
            "(fog:(density:0.1,start:2000))",
            "(fog:(density:0.1,color:(5,0,0)))",
            "(fog:(density:0.1,base_height:5000))",
            r#"(volumes:[(name:"R",kind:rain,min:(0,0,0),max:(0,3,1),count:5)])"#,
            r#"(volumes:[(name:"R",kind:rain,min:(0,4,0),max:(1,3,1),count:5)])"#,
            r#"(volumes:[(name:"R",kind:rain,min:(0,0,0),max:(300,3,1),count:5)])"#,
            r#"(volumes:[(name:"R",kind:rain,min:(0,1e6,0),max:(1,1e6,1),count:5)])"#,
            r#"(volumes:[(name:"",kind:rain,min:(0,0,0),max:(1,1,1),count:5)])"#,
            r#"(volumes:[(name:"R",kind:rain,min:(0,0,0),max:(1,1,1),count:5),(name:"R",kind:dust,min:(0,0,0),max:(1,1,1),count:5)])"#,
            r#"(volumes:[(name:"A",kind:rain,min:(0,0,0),max:(1,1,1),count:5000),(name:"B",kind:rain,min:(0,0,0),max:(1,1,1),count:5000),(name:"C",kind:rain,min:(0,0,0),max:(1,1,1),count:5000)])"#,
        ]
        .map(String::from)
        .to_vec();
        for extra in [
            ",count:0",
            ",count:7000",
            ",fall_speed:Some(40)",
            ",turbulence:Some(3)",
            ",size:Some(0)",
            ",size:Some(0.5)",
            ",streak:Some(0.5)",
            ",color:Some((1,1,1,2))",
            ",color:Some((9,1,1,1))",
            ",wind:(50,0,0)",
        ] {
            bad.push(vol(extra).replacen(
                ",count:50",
                "",
                usize::from(extra.starts_with(",count")),
            ));
        }
        let nine = (0..9)
            .map(|i| format!("(name:\"V{i}\",kind:dust,min:(0,0,0),max:(1,1,1),count:1)"))
            .collect::<Vec<_>>()
            .join(",");
        bad.push(format!("(volumes:[{nine}])"));
        for text in &bad {
            assert!(atmo(text).validate().is_err(), "{text}");
        }
        let mut nan = storm();
        nan.volumes[0].wind[1] = f32::NAN;
        assert!(nan.validate().is_err());
        let mut inf = atmo("(fog:(density:0.1))");
        inf.fog.as_mut().unwrap().start = f32::INFINITY;
        assert!(inf.validate().is_err());
        for text in [
            "(fog:(density:0.1,thickness:1))",
            r#"(volumes:[(name:"A",kind:hail,min:(0,0,0),max:(1,1,1),count:1)])"#,
            r#"(volumes:[(name:"A",kind:rain,min:(0,0,0),max:(1,1,1),count:1,screen_space:true)])"#,
            "(clouds:[])",
            "(fog:())",
        ] {
            let text = format!("#![enable(implicit_some)]\n{text}");
            assert!(ron::from_str::<StageAtmosphere>(&text).is_err(), "{text}");
        }
    }

    #[test]
    fn particles_are_deterministic_seek_stable_seeded_and_bounded() {
        let a = storm();
        assert_eq!(a.particle_count(), 520);
        let at3 = a.sample(3.);
        assert_eq!(at3.len(), 520);
        for t in [10., 0.5, 2.9, 59.] {
            a.sample(t);
        }
        assert_eq!(a.sample(3.), at3, "sampling order never matters");
        assert_ne!(a.sample(3.1), at3, "particles move");
        let mut other = a.clone();
        other.seed = 8;
        assert_ne!(other.sample(3.), at3, "the seed changes the pattern");
        let mut renamed = a.clone();
        renamed.volumes.swap(0, 1);
        let swapped = renamed.sample(3.);
        assert_eq!(
            &swapped[120..],
            &at3[..400],
            "volumes are seeded by name, not order"
        );
        for t in [0., 0.37, 3., 59.9, 3600.] {
            let ps = a.sample(t);
            for (i, p) in ps.iter().enumerate() {
                let v = &a.volumes[usize::from(i >= 400)];
                assert!(v.contains(p.head) && v.contains(p.tail), "{t} {i} {p:?}");
                assert!((0.0..=1.).contains(&p.color[3]));
            }
        }
    }

    #[test]
    fn rain_streaks_fall_with_gravity_and_wind_and_dust_drifts() {
        let a = storm();
        let r = a.volumes[0].resolve();
        assert_eq!(r.velocity, Vec3::new(1.5, -9., 0.));
        let dt = 0.01;
        let (p0, p1) = (a.sample(1.), a.sample(1. + dt));
        let mut moved = 0;
        let mut full = 0;
        let streak = r.velocity.length() * r.streak;
        for (x, y) in p0[..400].iter().zip(&p1[..400]) {
            if ((y.head - x.head) - r.velocity * dt).length() < 1e-3 {
                moved += 1;
            }
            let s = x.head - x.tail;
            assert!(s.length() <= streak + 1e-4);
            if s.length() > 1e-3 {
                assert!(s.normalize().dot(r.velocity.normalize()) > 0.999, "{s}");
            }
            if (s.length() - streak).abs() < 1e-3 {
                full += 1;
            }
        }
        assert!(moved > 370, "drops move with fall speed plus wind: {moved}");
        assert!(full > 300, "most streaks have their full length: {full}");
        let mut calm = a.clone();
        calm.volumes[0].wind = [-3., 0., 0.];
        let (c0, c1) = (calm.sample(1.), calm.sample(1. + dt));
        let dx: f32 = c0[..400]
            .iter()
            .zip(&c1[..400])
            .map(|(x, y)| y.head.x - x.head.x)
            .filter(|d| d.abs() < 0.1)
            .sum();
        assert!(dx < 0., "wind direction drives the drift");
        let mut steps: Vec<f32> = p0[400..]
            .iter()
            .zip(&a.sample(1.1)[400..])
            .map(|(x, y)| (y.head - x.head).length())
            .collect();
        steps.sort_by(f32::total_cmp);
        let median = steps[steps.len() / 2];
        assert!(
            median > 1e-4 && median < 0.03,
            "dust drifts slowly: {median}"
        );
        assert!(
            p0[400..].iter().all(|p| p.head == p.tail),
            "motes have no streak"
        );
    }

    #[test]
    fn fog_is_depth_aware_with_start_cap_and_height_falloff() {
        let f: DepthFog = ron::from_str("(density:0.2,start:1)").unwrap();
        let eye = Vec3::new(0., 1.5, 0.);
        assert_eq!(f.opacity(eye, eye + Vec3::Z * 0.8), 0.);
        let near = f.opacity(eye, eye + Vec3::Z * 3.);
        let far = f.opacity(eye, eye + Vec3::Z * 10.);
        assert!((near - (1. - (-0.4f32).exp())).abs() < 1e-4, "{near}");
        assert!(far > near);
        let capped = DepthFog {
            max_opacity: 0.5,
            ..f.clone()
        };
        assert!((capped.opacity(eye, eye + Vec3::Z * 100.) - 0.5).abs() < 1e-6);
        let h: DepthFog = ron::from_str("(density:0.2,height_falloff:1.5)").unwrap();
        let low = h.opacity(Vec3::new(0., 0.2, 0.), Vec3::new(0., 0.2, 10.));
        let high = h.opacity(Vec3::new(0., 3., 0.), Vec3::new(0., 3., 10.));
        assert!(low > 2. * high, "{low} {high}");
        let base = h.opacity(Vec3::ZERO, Vec3::Z * 10.);
        assert!((base - (1. - (-2f32).exp())).abs() < 1e-4, "{base}");
        assert!(h.density_at(1.) < h.density_at(0.));
    }

    #[test]
    fn atmosphere_round_trips_and_legacy_scenes_omit_it() {
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let legacy = ron::to_string(&doc).unwrap();
        assert!(!legacy.contains("cinema_atmosphere"));
        assert_eq!(
            ron::from_str::<SceneDocument>(&legacy)
                .unwrap()
                .cinema_atmosphere,
            None
        );
        let mut a = storm();
        a.fog =
            Some(ron::from_str("(density:0.05,height_falloff:0.4,color:(0.3,0.35,0.42))").unwrap());
        doc.cinema_atmosphere = Some(a.clone());
        let back: SceneDocument = ron::from_str(&ron::to_string(&doc).unwrap()).unwrap();
        assert_eq!(back.cinema_atmosphere.as_ref(), Some(&a));
        let world = crate::LuroWorld::from_scene(&back);
        assert_eq!(world.cinema_atmosphere.as_ref(), Some(&a));
        assert_eq!(world.to_scene_document().cinema_atmosphere, Some(a.clone()));
        assert!(!a.active(None) && a.active(Some(0.)));
        let always = StageAtmosphere {
            scope: StageScope::Always,
            ..a
        };
        assert!(always.active(None));
    }
}
