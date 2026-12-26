//! Opt-in, read-only lower-body gait audit (Cinema 46).
//!
//! For each selected actor the final drawn pose is sampled at fixed timeline times through
//! [`crate::attach::drawn_pose`], the shared body pose the renderer, attachments and exports use.
//! Every sample skins the actual mesh vertices on the CPU into one common world space, so the
//! checks see the animated surfaces, not rest bounds or a uniform radius:
//!
//! - `garment_leg_crossing`: leg vertices (selected glTF materials such as trousers, or the
//!   vertices weighted to the leg bones) that lie outside *every* selected garment layer that
//!   covers them. A layer covers a leg vertex when the vertex projects inside one of its posed
//!   triangles within `search_depth` along the triangle normal; normals are oriented away from
//!   the nearest hip or leg bone axis in bind space, so lining and outer shells both point out.
//!   A covering triangle the vertex is outside of counts only when the vertex's body path (hip
//!   joint, down the thigh or shin bone, out to the vertex) passes through it; projections onto
//!   distant or unrelated faces are counted in `garment_check.projection_only`, never reported.
//!   Leg vertices are binned on a grid queried with each triangle's search prism; stretched
//!   triangles scan the occupied cells instead, so none is dropped, and a sample cut by a budget
//!   reports no crossing rather than a verdict that may miss an outer layer.
//!   Independent evidence (`garment_check.surface`): proper triangle-triangle intersections
//!   between posed leg and garment surfaces, rest versus animated, seams and coplanar contacts
//!   excluded.
//!   Taking the smallest signed distance over all covering layers means a leg between two
//!   overlapping shells is not reported; only poke-through past the outermost covering layer is.
//!   Garment triangles skinned to arm bones (sleeves) and outside a vertical band around the hip
//!   joint are ignored, leg vertices within `seam_tolerance` of a garment vertex in bind space
//!   (seams and coincident boundaries) are dropped, and leg vertices already outside the garment
//!   in the bind (rest) pose are reported separately and excluded from the animated check.
//! - `leg_crossing`: the left knee or ankle passes to the right of the right one (or the reverse)
//!   across the posed hip lateral axis.
//! - `inter_leg_penetration`: thigh and shin core capsules of the two legs overlap; core radii
//!   are measured per segment from the skinned vertices (an estimate, labelled as such).
//! - Feet, from the evaluated sole vertices: `foot_sinking` below the ground, `stance_drift`
//!   (the most stationary contacting sole point slides during a contact), `foot_hovering` (a
//!   stationary foot above the ground while the other foot is down) and `both_feet_off_ground`,
//!   classed `airborne` when the hips rise above their stance height and `hover` otherwise.
//!   A single moving foot above the ground is a normal swing and is only counted.
//!
//! All findings are physical 3D measurements; nothing is computed in screen space. Work is
//! bounded (actors, samples, vertices, triangles, grid cells, pair tests, findings) and anything
//! skipped or capped is reported as partial coverage. Nothing is mutated or written.
use crate::attach::{drawn_pose, MotionClips, RigCache};
use crate::material_render::{primitive_ranges, PrimitiveRange};
use crate::skeleton::SkinnedAsset;
use glam::{Mat4, Vec3};
use luro_core::acting::Limb;
use luro_core::{LuroWorld, SceneDocument};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Actors audited per request.
pub const MAX_ACTORS: usize = 8;
/// Pose samples per actor; a finer step is coarsened and reported as partial coverage.
pub const MAX_SAMPLES_PER_ACTOR: usize = 1800;
/// Final drawn poses evaluated per request over all actors.
pub const MAX_POSE_EVALUATIONS: usize = 7200;
/// Findings listed per report.
pub const MAX_FINDINGS: usize = 96;
/// Grid cells a triangle visits directly; a larger triangle scans the occupied cells instead
/// (garment check) or joins a bounded overflow list (surface check), so no triangle is dropped.
const MAX_CELLS_PER_TRIANGLE: usize = 125;
/// Broad-phase cell visits per sample and check; beyond it the sample is reported untested.
const MAX_CELL_VISITS: usize = 20_000_000;
/// Surface intersection intervals listed per actor.
pub const MAX_SURFACE_INTERVALS: usize = 32;
/// Distance to a plane, in metres, under which a vertex touches it rather than crossing it.
const SURFACE_EPS: f32 = 1e-5;
/// Barycentric inset by which an edge must pierce the other triangle's interior.
const SURFACE_INSET: f32 = 1e-4;
/// Barycentric slack so a vertex over the shared edge of two triangles is still covered.
const BARY_TOL: f32 = 0.02;
/// Crossing depth at or above which a garment finding is an error, in metres.
pub const SEVERE_CROSSING: f32 = 0.03;
/// Foot gap, sink or drift at or above which a foot finding is an error, in metres.
pub const SEVERE_FOOT: f32 = 0.1;
/// Root speed above which a sample is locomotion, in m/s.
pub const MOVING_SPEED: f32 = 0.2;
/// Root yaw rate above which a sample is a turn, in rad/s.
pub const TURN_RATE: f32 = 0.6;
/// Horizontal sole speed below which a foot counts as stationary, in m/s.
pub const STANCE_SPEED: f32 = 0.15;

/// A glTF material selected by index or by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MaterialRef {
    Index(u32),
    Name(String),
}

/// Options of the `gait_audit` input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaitAuditRequest {
    /// Actor entity names; empty means every actor of the track.
    #[serde(default)]
    pub actors: Vec<String>,
    #[serde(default)]
    pub start: Option<f32>,
    #[serde(default)]
    pub end: Option<f32>,
    /// Seconds between samples, 1/120 to 1 (default 1/24).
    #[serde(default = "default_step")]
    pub step: f32,
    /// Garment materials (indices or names); empty skips the garment check.
    #[serde(default)]
    pub garment: Vec<MaterialRef>,
    /// Leg surface materials; empty uses vertices weighted mostly to the leg bones.
    #[serde(default)]
    pub legs: Vec<MaterialRef>,
    /// Metres above the hip joint included in the garment band (0 to 1).
    #[serde(default = "default_above")]
    pub above_hip: f32,
    /// Metres below the hip joint included (0.05 to 1.5); default the garment's lowest vertex.
    #[serde(default)]
    pub below_hip: Option<f32>,
    /// Smallest reported crossing or penetration depth, in metres (0.002 to 0.2).
    #[serde(default = "default_min_depth")]
    pub min_depth: f32,
    /// Shortest reported interval, in seconds (0 to 5).
    #[serde(default = "default_min_seconds")]
    pub min_seconds: f32,
    /// Bind-space distance under which a leg vertex counts as a seam with the garment (0 to 0.05).
    #[serde(default = "default_seam")]
    pub seam_tolerance: f32,
    /// Largest distance along a garment normal at which it covers a leg vertex (0.02 to 0.3).
    #[serde(default = "default_search")]
    pub search_depth: f32,
    /// Ground height; default the actor's footing ground, else 0.
    #[serde(default)]
    pub ground: Option<f32>,
    /// Sole height up to which a foot is in contact, in metres (0.005 to 0.2).
    #[serde(default = "default_band")]
    pub contact_band: f32,
    /// Depth below the ground tolerated before `foot_sinking`, in metres (0 to 0.1).
    #[serde(default = "default_sink")]
    pub sink_tolerance: f32,
    /// Slide of a contacting foot tolerated before `stance_drift`, in metres (0.005 to 0.3).
    #[serde(default = "default_drift")]
    pub drift_tolerance: f32,
    /// Lateral overlap of knees or ankles tolerated before `leg_crossing`, in metres (0 to 0.2).
    #[serde(default = "default_crossing")]
    pub crossing_margin: f32,
    /// Leg vertices tested per sample (16 to 20000); more are subsampled evenly.
    #[serde(default = "default_leg_vertices")]
    pub max_leg_vertices: usize,
    /// Garment triangles tested per sample (16 to 100000); more are subsampled evenly.
    #[serde(default = "default_garment_triangles")]
    pub max_garment_triangles: usize,
    /// Leg vertex to garment triangle tests per request (1000 to 100000000).
    #[serde(default = "default_pair_tests")]
    pub max_pair_tests: usize,
    /// Leg triangle to garment triangle surface tests per request (1000 to 100000000).
    #[serde(default = "default_surface_tests")]
    pub max_surface_tests: usize,
}

fn default_step() -> f32 {
    1. / 24.
}
fn default_above() -> f32 {
    0.1
}
fn default_min_depth() -> f32 {
    0.01
}
fn default_min_seconds() -> f32 {
    0.08
}
fn default_seam() -> f32 {
    0.006
}
fn default_search() -> f32 {
    0.12
}
fn default_band() -> f32 {
    0.025
}
fn default_sink() -> f32 {
    0.01
}
fn default_drift() -> f32 {
    0.03
}
fn default_crossing() -> f32 {
    0.02
}
fn default_leg_vertices() -> usize {
    3000
}
fn default_garment_triangles() -> usize {
    12000
}
fn default_pair_tests() -> usize {
    20_000_000
}
fn default_surface_tests() -> usize {
    20_000_000
}

impl Default for GaitAuditRequest {
    fn default() -> Self {
        Self {
            actors: Vec::new(),
            start: None,
            end: None,
            step: default_step(),
            garment: Vec::new(),
            legs: Vec::new(),
            above_hip: default_above(),
            below_hip: None,
            min_depth: default_min_depth(),
            min_seconds: default_min_seconds(),
            seam_tolerance: default_seam(),
            search_depth: default_search(),
            ground: None,
            contact_band: default_band(),
            sink_tolerance: default_sink(),
            drift_tolerance: default_drift(),
            crossing_margin: default_crossing(),
            max_leg_vertices: default_leg_vertices(),
            max_garment_triangles: default_garment_triangles(),
            max_pair_tests: default_pair_tests(),
            max_surface_tests: default_surface_tests(),
        }
    }
}

fn range(name: &str, v: f32, lo: f32, hi: f32) -> Result<(), String> {
    if v.is_finite() && (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(format!("gait_audit {name} must be {lo} to {hi}"))
    }
}

impl GaitAuditRequest {
    /// Rejects out-of-range options; nothing is clamped silently.
    pub fn validate(&self) -> Result<(), String> {
        if self.actors.len() > MAX_ACTORS {
            return Err(format!("gait_audit accepts up to {MAX_ACTORS} actors"));
        }
        for (i, a) in self.actors.iter().enumerate() {
            if a.is_empty() || self.actors[..i].contains(a) {
                return Err(format!("gait_audit actor '{a}' is empty or repeated"));
            }
        }
        for (what, list) in [("garment", &self.garment), ("legs", &self.legs)] {
            if list.len() > 32 {
                return Err(format!("gait_audit {what} accepts up to 32 materials"));
            }
            if list
                .iter()
                .any(|m| matches!(m, MaterialRef::Name(n) if n.is_empty()))
            {
                return Err(format!(
                    "gait_audit {what} material names must not be empty"
                ));
            }
        }
        if self.garment.iter().any(|g| self.legs.contains(g)) {
            return Err("gait_audit garment and legs must select different materials".into());
        }
        let finite = |v: Option<f32>| v.is_none_or(|v| v.is_finite() && v >= 0.);
        if !finite(self.start) || !finite(self.end) {
            return Err("gait_audit start and end must be non-negative seconds".into());
        }
        if let (Some(s), Some(e)) = (self.start, self.end) {
            if s >= e {
                return Err("gait_audit start must be before end".into());
            }
        }
        range("step", self.step, 1. / 120. - 1e-6, 1.)?;
        range("above_hip", self.above_hip, 0., 1.)?;
        if let Some(b) = self.below_hip {
            range("below_hip", b, 0.05, 1.5)?;
        }
        range("min_depth", self.min_depth, 0.002, 0.2)?;
        range("min_seconds", self.min_seconds, 0., 5.)?;
        range("seam_tolerance", self.seam_tolerance, 0., 0.05)?;
        range("search_depth", self.search_depth, 0.02, 0.3)?;
        if self.min_depth >= self.search_depth {
            return Err("gait_audit min_depth must be below search_depth".into());
        }
        if let Some(g) = self.ground {
            range("ground", g, -1000., 1000.)?;
        }
        range("contact_band", self.contact_band, 0.005, 0.2)?;
        range("sink_tolerance", self.sink_tolerance, 0., 0.1)?;
        range("drift_tolerance", self.drift_tolerance, 0.005, 0.3)?;
        range("crossing_margin", self.crossing_margin, 0., 0.2)?;
        if !(16..=20_000).contains(&self.max_leg_vertices) {
            return Err("gait_audit max_leg_vertices must be 16 to 20000".into());
        }
        if !(16..=100_000).contains(&self.max_garment_triangles) {
            return Err("gait_audit max_garment_triangles must be 16 to 100000".into());
        }
        if !(1000..=100_000_000).contains(&self.max_pair_tests) {
            return Err("gait_audit max_pair_tests must be 1000 to 100000000".into());
        }
        if !(1000..=100_000_000).contains(&self.max_surface_tests) {
            return Err("gait_audit max_surface_tests must be 1000 to 100000000".into());
        }
        Ok(())
    }
}

/// One interval of a lower-body issue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GaitFinding {
    pub code: &'static str,
    pub severity: &'static str,
    pub actor: String,
    /// `left` or `right` when the issue belongs to one leg or foot.
    pub side: Option<&'static str>,
    pub start: f32,
    pub end: f32,
    pub seconds: f32,
    pub peak_time: f32,
    /// Depth, gap, slide or overlap at the peak, in metres.
    pub peak_m: f32,
    pub peak_point: [f32; 3],
    /// Motion phase at the peak: `idle`, `locomotion` or `turning`.
    pub phase: &'static str,
    /// Every phase seen during the interval.
    pub phases: Vec<&'static str>,
    pub samples: usize,
    /// Leg vertices outside the garment at the worst sample (garment crossings only).
    pub vertices: Option<usize>,
    /// `hover` or `airborne` for `both_feet_off_ground`.
    pub class: Option<&'static str>,
    /// Always `physical`: measured in 3D, never from a camera projection.
    pub kind: &'static str,
    /// What the measurement is based on.
    pub evidence: &'static str,
    /// True when the value relies on estimated geometry.
    pub estimate: bool,
    pub detail: String,
}

/// A glTF material matched by a selector.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MaterialMatch {
    pub index: Option<u32>,
    pub name: Option<String>,
    pub triangles: usize,
}

/// Garment crossings already present in the bind (rest) pose.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RestCheck {
    pub leg_vertices_crossing: usize,
    pub peak_depth_m: f32,
}

/// Leg vertices that project onto a garment face from outside it although the body path from
/// the hip joint to them never passes through that face (a distant or unrelated face). They are
/// counted here and never reported as crossings.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProjectionOnly {
    pub rest_vertices: usize,
    pub samples: usize,
    pub peak_vertices: usize,
    pub peak_time: Option<f32>,
}

/// One interval of samples with leg and garment surfaces intersecting beyond the rest pose.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SurfaceInterval {
    pub start: f32,
    pub end: f32,
    pub peak_time: f32,
    /// Intersecting triangle pairs not already intersecting at rest, at the peak.
    pub peak_new_pairs: usize,
    pub peak_point: [f32; 3],
    /// New pairs at the peak per leg side, left then right.
    pub sides: [usize; 2],
}

/// Independent evidence: proper (non-coplanar, strictly piercing) triangle-triangle
/// intersections between the posed leg surface and the posed garment, rest versus animated.
/// Seam, shared-vertex and touching contacts are not counted.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SurfaceEvidence {
    pub evidence: &'static str,
    pub leg_triangles: usize,
    pub garment_triangles: usize,
    pub rest_complete: bool,
    pub rest_pairs: usize,
    pub rest_point: Option<[f32; 3]>,
    pub samples_tested: usize,
    pub samples_untested: usize,
    pub first_untested_time: Option<f32>,
    pub samples_with_new_pairs: usize,
    pub peak_new_pairs: usize,
    pub peak_time: Option<f32>,
    pub peak_point: Option<[f32; 3]>,
    pub intervals: Vec<SurfaceInterval>,
    pub intervals_truncated: bool,
    pub tests: usize,
}

/// How the garment check ran for one actor: broad phase, untested samples and their reasons,
/// rejected projections and the independent surface evidence.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GarmentCheck {
    pub broadphase: &'static str,
    pub cell_m: f32,
    pub samples_tested: usize,
    pub samples_untested: usize,
    pub first_untested_time: Option<f32>,
    /// `max_pair_tests` or `max_cell_visits`.
    pub untested_reasons: Vec<&'static str>,
    /// Most triangles in one sample that scanned the occupied cells instead of their own range.
    pub large_triangle_scans: usize,
    /// Most zero-area garment triangles in one sample (they cover nothing).
    pub degenerate_triangles: usize,
    pub nonfinite_samples: usize,
    pub rest_complete: bool,
    pub rest_pair_tests: usize,
    pub projection_only: ProjectionOnly,
    pub surface: SurfaceEvidence,
}

/// What was audited for one actor.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActorCoverage {
    pub actor: String,
    pub rig: String,
    pub samples: usize,
    pub checks: Vec<&'static str>,
    pub garment_materials: Vec<MaterialMatch>,
    pub leg_materials: Vec<MaterialMatch>,
    /// `materials` or `leg_bone_weights`.
    pub leg_source: &'static str,
    pub garment_triangles: usize,
    pub leg_vertices: usize,
    pub sleeve_triangles_ignored: usize,
    pub region_triangles_ignored: usize,
    pub seam_vertices_ignored: usize,
    /// Band around the hip joint, metres above and below.
    pub region_m: [f32; 2],
    pub ground: f32,
    /// Core radii of thigh and shin, left then right, in metres.
    pub leg_core_radii_m: [[f32; 2]; 2],
    pub radii_estimated: bool,
    pub rest: RestCheck,
    pub phase_samples: BTreeMap<&'static str, usize>,
    pub contact_samples: [usize; 2],
    pub swing_samples: [usize; 2],
    pub pair_tests: usize,
    /// Present when the garment check ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub garment_check: Option<GarmentCheck>,
}

/// An actor that could not be audited, with the reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GaitSkip {
    pub actor: String,
    pub reason: String,
}

/// Coverage of a gait audit. `complete` is false when anything was skipped or capped.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GaitCoverage {
    pub complete: bool,
    pub actors_audited: Vec<ActorCoverage>,
    pub skipped: Vec<GaitSkip>,
    pub partial: Vec<String>,
    /// Checks that ran with reduced scope or not at all (unsupported data, no selection).
    pub warnings: Vec<String>,
    pub pose_evaluations: usize,
}

/// Finding counts.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct GaitSummary {
    pub findings_total: usize,
    pub by_code: BTreeMap<&'static str, usize>,
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

/// The `meta.gait_audit` report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GaitAudit {
    pub interval: [f32; 2],
    pub step: f32,
    pub summary: GaitSummary,
    pub findings: Vec<GaitFinding>,
    pub coverage: GaitCoverage,
    pub options: GaitAuditRequest,
    pub limitations: &'static str,
}

/// Limitations reported with every gait audit.
pub const LIMITATIONS: &str = "Advisory lower-body check of final drawn poses at fixed sample times (intervals shorter than the step can be missed). Garment crossings test CPU-skinned leg vertices against CPU-skinned garment triangles in world space; a leg vertex counts only when it projects inside a garment triangle within search_depth along its normal, lies outside every such covering layer by more than min_depth and its body path from the hip joint along the thigh or shin bone passes through a layer it is outside of (other projections are only counted in garment_check.projection_only; a vertex whose bone axis itself left the garment is still reported when the path crosses it), so deeper poke-through than search_depth is reported at its covered part only and thin bodies where the opposite panel is within search_depth can hide a crossing. Garment normals are oriented from the nearest hip or leg bone axis in bind space. Sleeves (garment triangles weighted to arm bones), triangles outside the hip band, seam vertices within seam_tolerance and crossings already present at rest are excluded; rest crossings are counted per actor. Inter-leg penetration uses capsules with measured core radii (an estimate); leg crossing compares knee and ankle joints across the posed hip axis. Feet use the skinned sole vertices against a flat ground (terrain supports are not read). Morphs, attachments, props, other actors and cloth simulation are not tested, and nothing is evaluated in camera space. Samples cut by max_pair_tests or max_cell_visits report no garment crossing at all, never a verdict that may miss an outer layer. garment_check.surface lists proper leg and garment triangle-triangle intersections (rest versus animated; seams, shared vertices and coplanar contacts excluded) as independent evidence bounded by max_surface_tests; partial counts are lower bounds. Work is capped; see coverage.partial.";

fn bind(rig: &SkinnedAsset, i: usize) -> Mat4 {
    rig.bones[i].inverse_bind_matrix.inverse()
}

fn bind_pos(rig: &SkinnedAsset, i: usize) -> Vec3 {
    bind(rig, i).w_axis.truncate()
}

fn find(rig: &SkinnedAsset, names: &[&str]) -> Option<usize> {
    names.iter().find_map(|n| {
        rig.bones
            .iter()
            .position(|b| crate::acting::norm(&b.name) == *n)
    })
}

/// Whether `bone` is `root` or one of its descendants.
fn descends(rig: &SkinnedAsset, bone: usize, root: usize) -> bool {
    let mut cur = Some(bone);
    for _ in 0..=rig.bones.len() {
        match cur {
            Some(i) if i == root => return true,
            Some(i) => cur = rig.bones.get(i).and_then(|b| b.parent),
            None => return false,
        }
    }
    false
}

fn dominant(rig: &SkinnedAsset, v: usize) -> Option<usize> {
    let sv = &rig.vertices[v];
    let best = (0..4).max_by(|&a, &b| sv.weights[a].total_cmp(&sv.weights[b]))?;
    (sv.weights[best] > 0.).then_some(sv.joints[best] as usize)
}

fn closest_on_segment(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let ab = b - a;
    let len = ab.length_squared();
    if len < 1e-12 {
        return a;
    }
    a + ab * ((p - a).dot(ab) / len).clamp(0., 1.)
}

/// Distance between two segments and the midpoint of their closest points.
fn segment_distance(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (f32, Vec3) {
    let (d1, d2, r) = (q1 - p1, q2 - p2, p1 - p2);
    let (a, e, f) = (d1.dot(d1), d2.dot(d2), d2.dot(r));
    let (s, t);
    if a <= 1e-12 && e <= 1e-12 {
        return ((p1 - p2).length(), (p1 + p2) * 0.5);
    }
    if a <= 1e-12 {
        s = 0.;
        t = (f / e).clamp(0., 1.);
    } else {
        let c = d1.dot(r);
        if e <= 1e-12 {
            t = 0.;
            s = (-c / a).clamp(0., 1.);
        } else {
            let b = d1.dot(d2);
            let denom = a * e - b * b;
            let s0 = if denom > 1e-12 {
                ((b * f - c * e) / denom).clamp(0., 1.)
            } else {
                0.
            };
            let t0 = (b * s0 + f) / e;
            if t0 < 0. {
                t = 0.;
                s = (-c / a).clamp(0., 1.);
            } else if t0 > 1. {
                t = 1.;
                s = ((b - c) / a).clamp(0., 1.);
            } else {
                t = t0;
                s = s0;
            }
        }
    }
    let (c1, c2) = (p1 + d1 * s, p2 + d2 * t);
    ((c1 - c2).length(), (c1 + c2) * 0.5)
}

/// Barycentric coordinates of `q` (already on the triangle plane), if the triangle has area.
fn bary(q: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<[f32; 3]> {
    let (v0, v1, v2) = (b - a, c - a, q - a);
    let (d00, d01, d11) = (v0.dot(v0), v0.dot(v1), v1.dot(v1));
    let (d20, d21) = (v2.dot(v0), v2.dot(v1));
    let den = d00 * d11 - d01 * d01;
    if !(den.abs() > 1e-20) {
        return None;
    }
    let v = (d11 * d20 - d01 * d21) / den;
    let w = (d00 * d21 - d01 * d20) / den;
    Some([1. - v - w, v, w])
}

/// Whether `q` (already on the triangle plane) lies inside the triangle, with slack.
fn inside(q: Vec3, a: Vec3, b: Vec3, c: Vec3) -> bool {
    bary(q, a, b, c).is_some_and(|w| w.iter().all(|&x| x >= -BARY_TOL))
}

/// Whether segment `p`-`q` passes through triangle `a b c` (unit normal `n`).
fn segment_crosses(p: Vec3, q: Vec3, a: Vec3, b: Vec3, c: Vec3, n: Vec3) -> bool {
    let (sp, sq) = (n.dot(p - a), n.dot(q - a));
    if (sp > 0.) == (sq > 0.) || sp == sq {
        return false;
    }
    inside(p + (q - p) * (sp / (sp - sq)), a, b, c)
}

/// A proper intersection point of two triangles: each strictly straddles the other's plane and
/// an edge of one strictly pierces the interior of the other. Coplanar overlaps and contacts at
/// shared edges, vertices or seams return `None`.
pub(crate) fn surface_intersection(t: [Vec3; 3], u: [Vec3; 3]) -> Option<Vec3> {
    let plane = |p: [Vec3; 3]| {
        (p[1] - p[0])
            .cross(p[2] - p[0])
            .try_normalize()
            .map(|n| (n, p[0]))
    };
    let ((nt, ot), (nu, ou)) = (plane(t)?, plane(u)?);
    let st = t.map(|p| nu.dot(p - ou));
    let su = u.map(|p| nt.dot(p - ot));
    let straddles = |s: [f32; 3]| {
        s.iter().any(|&x| x > SURFACE_EPS) && s.iter().any(|&x| x < -SURFACE_EPS)
    };
    if !straddles(st) || !straddles(su) {
        return None;
    }
    let (mut sum, mut n) = (Vec3::ZERO, 0);
    for (p, s, o) in [(t, st, u), (u, su, t)] {
        for k in 0..3 {
            let (a, b, sa, sb) = (p[k], p[(k + 1) % 3], s[k], s[(k + 1) % 3]);
            let opposite = (sa > SURFACE_EPS && sb < -SURFACE_EPS)
                || (sa < -SURFACE_EPS && sb > SURFACE_EPS);
            if !opposite {
                continue;
            }
            let x = a + (b - a) * (sa / (sa - sb));
            if bary(x, o[0], o[1], o[2]).is_some_and(|w| w.iter().all(|&v| v >= SURFACE_INSET)) {
                sum += x;
                n += 1;
            }
        }
    }
    (n > 0).then(|| sum / n as f32)
}

fn selects(r: &PrimitiveRange, m: &MaterialRef) -> bool {
    match m {
        MaterialRef::Index(i) => r.material_index == Some(*i),
        MaterialRef::Name(n) => r.material_name.as_deref() == Some(n.as_str()),
    }
}

/// Ranges selected by `refs`, their matches, and the selectors that matched nothing.
fn select<'a>(
    ranges: &'a [PrimitiveRange],
    refs: &[MaterialRef],
) -> (Vec<&'a PrimitiveRange>, Vec<MaterialMatch>, Vec<String>) {
    let chosen: Vec<&PrimitiveRange> = ranges
        .iter()
        .filter(|r| refs.iter().any(|m| selects(r, m)))
        .collect();
    let mut matches: Vec<MaterialMatch> = Vec::new();
    for r in &chosen {
        let tris = (r.count / 3) as usize;
        match matches
            .iter_mut()
            .find(|m| m.index == r.material_index && m.name == r.material_name)
        {
            Some(m) => m.triangles += tris,
            None => matches.push(MaterialMatch {
                index: r.material_index,
                name: r.material_name.clone(),
                triangles: tris,
            }),
        }
    }
    let unmatched = refs
        .iter()
        .filter(|m| !ranges.iter().any(|r| selects(r, m)))
        .map(|m| match m {
            MaterialRef::Index(i) => format!("index {i}"),
            MaterialRef::Name(n) => format!("name '{n}'"),
        })
        .collect();
    (chosen, matches, unmatched)
}

fn stride<T: Clone>(items: Vec<T>, max: usize) -> (Vec<T>, bool) {
    if items.len() <= max {
        return (items, false);
    }
    let step = items.len().div_ceil(max);
    (items.into_iter().step_by(step).collect(), true)
}

/// A rig prepared for gait sampling: the selected surfaces, landmarks and measured radii.
#[derive(Debug, Clone)]
pub(crate) struct GaitRig {
    hips: usize,
    legs: [[usize; 3]; 2],
    /// Bind-space unit vector from the right to the left hip joint.
    side: Vec3,
    /// Rig vertex index of every skinned slot.
    verts: Vec<u32>,
    /// Garment triangles as slot triples, with their outward orientation sign.
    tris: Vec<[u32; 3]>,
    tri_sign: Vec<f32>,
    /// Leg vertex slots with their side (0 left, 1 right) and whether they cross at rest.
    leg: Vec<(u32, usize, bool)>,
    /// Bone segment of each leg vertex's body path: 0 thigh, 1 shin.
    leg_seg: Vec<u8>,
    /// Leg surface triangles as slot triples with their side, for the surface evidence.
    leg_tris: Vec<([u32; 3], usize)>,
    /// (leg triangle, garment triangle) pairs already intersecting in the bind pose.
    rest_pairs: HashSet<(u32, u32)>,
    /// Remaining surface tests, shared over the actors of one request by `audit`.
    surface_budget: std::cell::Cell<usize>,
    /// Bind-space sole points per foot.
    sole: [Vec<Vec3>; 2],
    /// Thigh and shin core radii per leg, rig units.
    radii: [[f32; 2]; 2],
    scale: f32,
    pub coverage: ActorCoverage,
    pub warnings: Vec<String>,
    pub partial: Vec<String>,
}

impl GaitRig {
    /// Prepares `rig` (drawn at model `scale`) for sampling, or says why it is unsupported.
    /// `ranges` are the glTF primitive ranges of the same file (needed for material selectors).
    pub(crate) fn prepare(
        rig: &SkinnedAsset,
        ranges: Option<&[PrimitiveRange]>,
        req: &GaitAuditRequest,
        scale: f32,
        actor: &str,
        uri: &str,
    ) -> Result<Self, String> {
        let hips = find(rig, &["hips", "pelvis"]).ok_or("no hips or pelvis bone")?;
        let l = rig
            .chain(Limb::LeftLeg)
            .ok_or("no connected left thigh, shin and foot bones")?;
        let r = rig
            .chain(Limb::RightLeg)
            .ok_or("no connected right thigh, shin and foot bones")?;
        let legs = [l, r];
        let p = |i: usize| bind_pos(rig, i);
        let side = (p(l[0]) - p(r[0]))
            .try_normalize()
            .ok_or("the hip joints coincide")?;
        let s = scale.max(1e-6);
        let hip = p(hips);
        let leg_len = (p(l[1]) - p(l[0])).length() + (p(l[2]) - p(l[1])).length();
        let (mut warnings, mut partial) = (Vec::new(), Vec::new());
        let arm_roots: Vec<usize> = [Limb::LeftArm, Limb::RightArm]
            .into_iter()
            .filter_map(|a| rig.chain(a))
            .map(|c| c[0])
            .collect();
        let is_arm = |v: u32| {
            dominant(rig, v as usize)
                .is_some_and(|b| arm_roots.iter().any(|&a| descends(rig, b, a)))
        };
        let y = |v: u32| rig.vertices[v as usize].base.position[1];
        let pos = |v: u32| Vec3::from_array(rig.vertices[v as usize].base.position);
        let tris_of = |chosen: &[&PrimitiveRange], warnings: &mut Vec<String>| {
            let mut out = Vec::new();
            for r in chosen {
                let (a, b) = (r.start as usize, (r.start + r.count) as usize);
                match rig.indices.get(a..b) {
                    Some(ix) => out.extend(
                        ix.chunks_exact(3)
                            .filter(|t| t.iter().all(|&v| (v as usize) < rig.vertices.len()))
                            .map(|t| [t[0], t[1], t[2]]),
                    ),
                    None => warnings.push(format!(
                        "{actor}: a primitive range does not match the loaded index buffer of {uri}"
                    )),
                }
            }
            out
        };
        let wants = !req.garment.is_empty() || !req.legs.is_empty();
        let ranges = match ranges {
            Some(r) => r,
            None => {
                if wants {
                    warnings.push(format!(
                        "{actor}: material selectors need glTF primitive ranges, which {uri} does not provide; the garment check was skipped"
                    ));
                }
                &[]
            }
        };
        let (g_chosen, garment_materials, g_missing) = select(ranges, &req.garment);
        let (l_chosen, leg_materials, l_missing) = select(ranges, &req.legs);
        for m in g_missing {
            warnings.push(format!("{actor}: garment material {m} is not in {uri}"));
        }
        for m in l_missing {
            warnings.push(format!("{actor}: leg material {m} is not in {uri}"));
        }
        let all_garment = tris_of(&g_chosen, &mut warnings);
        let garment_vertices: HashSet<u32> = all_garment.iter().flatten().copied().collect();
        let mut sleeves = 0;
        let body: Vec<[u32; 3]> = all_garment
            .into_iter()
            .filter(|t| {
                let arm = t.iter().any(|&v| is_arm(v));
                sleeves += arm as usize;
                !arm
            })
            .collect();
        let below = match req.below_hip {
            Some(b) => b / s,
            None if !body.is_empty() => {
                let low = body
                    .iter()
                    .flatten()
                    .map(|&v| y(v))
                    .fold(f32::MAX, f32::min);
                (hip.y - low + 0.02 / s).max(0.05 / s)
            }
            None => 0.6 * leg_len,
        };
        let above = req.above_hip / s;
        let (lo, hi) = (hip.y - below, hip.y + above);
        let mut outside = 0;
        let body: Vec<[u32; 3]> = body
            .into_iter()
            .filter(|t| {
                let c = (y(t[0]) + y(t[1]) + y(t[2])) / 3.;
                let keep = (lo..=hi).contains(&c);
                outside += !keep as usize;
                keep
            })
            .collect();
        let (body, capped) = stride(body, req.max_garment_triangles);
        if capped {
            partial.push(format!(
                "{actor}: garment triangles subsampled to {} (max_garment_triangles)",
                req.max_garment_triangles
            ));
        }
        let (mut candidates, leg_source): (Vec<u32>, &'static str) = if req.legs.is_empty() {
            let v = (0..rig.vertices.len() as u32)
                .filter(|&v| {
                    !garment_vertices.contains(&v)
                        && dominant(rig, v as usize)
                            .is_some_and(|b| legs.iter().any(|c| descends(rig, b, c[0])))
                })
                .collect();
            (v, "leg_bone_weights")
        } else {
            let mut v: Vec<u32> = tris_of(&l_chosen, &mut warnings)
                .into_iter()
                .flatten()
                .collect();
            v.sort_unstable();
            v.dedup();
            (v, "materials")
        };
        candidates.retain(|&v| y(v) >= lo - req.search_depth / s && y(v) <= hi);
        let band: HashSet<u32> = candidates.iter().copied().collect();
        // Seams and coincident boundaries: leg vertices on top of a garment vertex at rest.
        let mut seams = 0;
        if req.seam_tolerance > 0. && !body.is_empty() {
            let cell = req.seam_tolerance / s;
            let key = |p: Vec3| (p / cell).floor().as_ivec3();
            let mut grid: HashMap<glam::IVec3, Vec<Vec3>> = HashMap::new();
            for &v in body.iter().flatten() {
                grid.entry(key(pos(v))).or_default().push(pos(v));
            }
            candidates.retain(|&v| {
                let (q, k) = (pos(v), key(pos(v)));
                let near = (-1..=1).any(|x| {
                    (-1..=1).any(|yy| {
                        (-1..=1).any(|z| {
                            grid.get(&(k + glam::IVec3::new(x, yy, z)))
                                .is_some_and(|l| l.iter().any(|g| g.distance(q) < cell))
                        })
                    })
                });
                seams += near as usize;
                !near
            });
        }
        let (candidates, capped) = stride(candidates, req.max_leg_vertices);
        if capped {
            partial.push(format!(
                "{actor}: leg vertices subsampled to {} (max_leg_vertices)",
                req.max_leg_vertices
            ));
        }
        if req.garment.is_empty() {
            warnings.push(format!(
                "{actor}: no garment materials selected; the garment crossing check was skipped"
            ));
        } else if body.is_empty() {
            warnings.push(format!(
                "{actor}: no garment triangles remain inside the hip band; the garment crossing check was skipped"
            ));
        } else if candidates.is_empty() {
            warnings.push(format!(
                "{actor}: no leg vertices remain inside the hip band; the garment crossing check was skipped"
            ));
        }
        let garment_on = !body.is_empty() && !candidates.is_empty();
        let (body, candidates) = if garment_on {
            (body, candidates)
        } else {
            (vec![], vec![])
        };
        // Leg surface triangles inside the band, for the independent surface intersection check.
        let leg_src: Vec<[u32; 3]> = if !garment_on {
            Vec::new()
        } else if req.legs.is_empty() {
            rig.indices
                .chunks_exact(3)
                .filter(|t| t.iter().all(|v| band.contains(v)))
                .map(|t| [t[0], t[1], t[2]])
                .collect()
        } else {
            tris_of(&l_chosen, &mut Vec::new())
                .into_iter()
                .filter(|t| t.iter().all(|v| band.contains(v)))
                .collect()
        };
        let (leg_src, capped) = stride(leg_src, req.max_garment_triangles);
        if capped {
            partial.push(format!(
                "{actor}: leg surface triangles subsampled to {} (max_garment_triangles)",
                req.max_garment_triangles
            ));
        }
        let mut verts: Vec<u32> = Vec::new();
        let mut slot: HashMap<u32, u32> = HashMap::new();
        let mut slot_of = |v: u32| {
            *slot.entry(v).or_insert_with(|| {
                verts.push(v);
                verts.len() as u32 - 1
            })
        };
        let tris: Vec<[u32; 3]> = body.iter().map(|t| t.map(&mut slot_of)).collect();
        let leg: Vec<(u32, usize, bool)> = candidates
            .iter()
            .map(|&v| {
                let k = if (pos(v) - hip).dot(side) >= 0. { 0 } else { 1 };
                (slot_of(v), k, false)
            })
            .collect();
        let side_of = |v: u32| if (pos(v) - hip).dot(side) >= 0. { 0 } else { 1 };
        let leg_tris: Vec<([u32; 3], usize)> = leg_src
            .iter()
            .map(|t| (t.map(&mut slot_of), side_of(t[0])))
            .collect();
        // The body path of a leg vertex runs from its hip joint down the bone chain to the
        // closest point of its own segment, then out to the vertex.
        let leg_seg: Vec<u8> = candidates
            .iter()
            .map(|&v| {
                let (c, q) = (legs[side_of(v)], pos(v));
                let d0 = q.distance(closest_on_segment(q, p(c[0]), p(c[1])));
                let d1 = q.distance(closest_on_segment(q, p(c[1]), p(c[2])));
                u8::from(d1 < d0)
            })
            .collect();
        let garment_check = garment_on.then(|| GarmentCheck {
            broadphase: "leg_vertex_grid_with_triangle_search_prisms",
            cell_m: req.search_depth * 0.5,
            rest_complete: true,
            surface: SurfaceEvidence {
                evidence: "proper_triangle_triangle_intersection",
                leg_triangles: leg_tris.len(),
                garment_triangles: tris.len(),
                rest_complete: true,
                ..Default::default()
            },
            ..Default::default()
        });
        let mut axes = vec![(hip, hip + Vec3::Y * (above + 0.5 / s))];
        for c in legs {
            axes.extend([(hip, p(c[0])), (p(c[0]), p(c[1])), (p(c[1]), p(c[2]))]);
        }
        let tri_sign = body
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(pos);
                let centre = (a + b + c) / 3.;
                let near = axes
                    .iter()
                    .map(|&(s0, s1)| closest_on_segment(centre, s0, s1))
                    .min_by(|x, y| x.distance(centre).total_cmp(&y.distance(centre)))
                    .unwrap_or(hip);
                if (b - a).cross(c - a).dot(centre - near) >= 0. {
                    1.
                } else {
                    -1.
                }
            })
            .collect();
        let mut radii = [[0f32; 2]; 2];
        let mut radii_estimated = false;
        for (k, c) in legs.iter().enumerate() {
            for j in 0..2 {
                let (a, b) = (p(c[j]), p(c[j + 1]));
                let mut d: Vec<f32> = (0..rig.vertices.len())
                    .filter(|&v| dominant(rig, v) == Some(c[j]))
                    .map(|v| {
                        let q = pos(v as u32);
                        q.distance(closest_on_segment(q, a, b))
                    })
                    .collect();
                radii[k][j] = if d.len() >= 8 {
                    d.sort_by(f32::total_cmp);
                    d[d.len() / 2] * 0.9
                } else {
                    radii_estimated = true;
                    0.12 * a.distance(b)
                };
            }
        }
        let sole = legs.map(|c| {
            crate::footing::sole_points(rig, c[2])
                .into_iter()
                .map(|q| bind(rig, c[2]).transform_point3(q))
                .collect::<Vec<Vec3>>()
        });
        for (k, pts) in sole.iter().enumerate() {
            if pts.is_empty() {
                warnings.push(format!(
                    "{actor}: no mesh is bound to the {} foot; its ground checks were skipped",
                    ["left", "right"][k]
                ));
            }
        }
        let mut checks = vec!["leg_crossing", "inter_leg_penetration"];
        if garment_on {
            checks.insert(0, "garment_leg_crossing");
        }
        if sole.iter().any(|p| !p.is_empty()) {
            checks.extend([
                "foot_sinking",
                "stance_drift",
                "foot_hovering",
                "both_feet_off_ground",
            ]);
        }
        let coverage = ActorCoverage {
            actor: actor.into(),
            rig: uri.into(),
            samples: 0,
            checks,
            garment_materials,
            leg_materials,
            leg_source,
            garment_triangles: tris.len(),
            leg_vertices: leg.len(),
            sleeve_triangles_ignored: sleeves,
            region_triangles_ignored: outside,
            seam_vertices_ignored: seams,
            region_m: [above * s, below * s],
            ground: 0.,
            leg_core_radii_m: radii.map(|r| r.map(|x| x * s)),
            radii_estimated,
            rest: RestCheck::default(),
            phase_samples: BTreeMap::new(),
            contact_samples: [0; 2],
            swing_samples: [0; 2],
            pair_tests: 0,
            garment_check,
        };
        let mut g = Self {
            hips,
            legs,
            side,
            verts,
            tris,
            tri_sign,
            leg,
            leg_seg,
            leg_tris,
            rest_pairs: HashSet::new(),
            surface_budget: std::cell::Cell::new(req.max_surface_tests),
            sole,
            radii,
            scale: s,
            coverage,
            warnings,
            partial,
        };
        g.mark_rest(rig, req);
        Ok(g)
    }
}

/// A per-sample measurement with the world point where it peaks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Hit {
    pub value: f32,
    pub point: Vec3,
    pub count: usize,
}

/// Evaluated sole vertices of one foot, in world space, with heights above the ground.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Foot {
    pub height: f32,
    pub center: Vec3,
    pub points: Vec<Vec3>,
    pub heights: Vec<f32>,
}

impl Foot {
    pub(crate) fn new(points: Vec<Vec3>, ground: f32) -> Option<Self> {
        if points.is_empty() || !points.iter().all(|p| p.is_finite()) {
            return None;
        }
        let heights: Vec<f32> = points.iter().map(|p| p.y - ground).collect();
        let height = heights.iter().copied().fold(f32::MAX, f32::min);
        let center = points.iter().copied().sum::<Vec3>() / points.len() as f32;
        Some(Self {
            height,
            center,
            points,
            heights,
        })
    }
}

/// Everything measured at one sample time.
#[derive(Debug, Clone, Default)]
pub(crate) struct Frame {
    pub t: f32,
    pub root: Vec3,
    pub forward: Vec3,
    pub hip_y: f32,
    pub garment: [Option<Hit>; 2],
    pub inter_leg: Option<Hit>,
    pub crossing: Option<Hit>,
    pub feet: [Option<Foot>; 2],
    /// Why the garment crossing test of this sample stopped (`max_pair_tests`, `max_cell_visits`).
    pub garment_cut: Option<&'static str>,
    pub garment_tested: bool,
    pub projection_only: usize,
    pub large_scans: usize,
    pub degenerate: usize,
    pub nonfinite: bool,
    pub surface: Option<SurfaceHit>,
    pub surface_cut: Option<&'static str>,
    pub surface_tested: bool,
}

/// Proper leg and garment surface intersections at one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SurfaceHit {
    pub pairs: usize,
    /// Pairs not already intersecting in the bind pose.
    pub new_pairs: usize,
    pub sides: [usize; 2],
    pub point: Vec3,
}

/// Result of one garment crossing pass.
#[derive(Debug, Default)]
struct Crossings {
    /// (leg index, depth, world point); empty when the pass was cut short.
    hits: Vec<(usize, f32, Vec3)>,
    cut: Option<&'static str>,
    pair_tests: usize,
    projection_only: usize,
    degenerate: usize,
    nonfinite: usize,
    large_scans: usize,
}

/// Result of one surface intersection pass: (leg triangle, garment triangle, point, side).
#[derive(Debug, Default)]
struct SurfaceScan {
    pairs: Vec<(u32, u32, Vec3, usize)>,
    cut: Option<&'static str>,
}

const SIDES: [&str; 2] = ["left", "right"];

impl GaitRig {
    /// Flags leg vertices that already cross the garment in the bind pose and records them.
    fn mark_rest(&mut self, rig: &SkinnedAsset, req: &GaitAuditRequest) {
        let identity = vec![Mat4::IDENTITY; rig.bones.len()];
        let model = Mat4::from_scale(Vec3::splat(self.scale));
        let pos = self.skin_all(rig, &identity, model);
        let joints = self
            .legs
            .map(|c| c.map(|i| model.transform_point3(bind_pos(rig, i))));
        let mut budget = req.max_pair_tests;
        let scan = self.crossings(&pos, &joints, req, false, &mut budget);
        let mut sb = req.max_surface_tests;
        let surf = self.surface(&pos, req, &mut sb);
        let actor = self.coverage.actor.clone();
        self.rest_pairs = surf.pairs.iter().map(|p| (p.0, p.1)).collect();
        if let Some(gc) = self.coverage.garment_check.as_mut() {
            gc.rest_complete = scan.cut.is_none();
            gc.rest_pair_tests = scan.pair_tests;
            gc.degenerate_triangles = scan.degenerate;
            gc.projection_only.rest_vertices = scan.projection_only;
            gc.surface.rest_complete = surf.cut.is_none();
            gc.surface.rest_pairs = self.rest_pairs.len();
            gc.surface.rest_point = (!surf.pairs.is_empty()).then(|| {
                let sum: Vec3 = surf.pairs.iter().map(|p| p.2).sum();
                (sum / surf.pairs.len() as f32).to_array()
            });
        }
        if let Some(why) = scan.cut {
            self.partial.push(format!(
                "{actor}: the rest-pose garment check stopped at {why}; rest crossings were not verified and are not excluded"
            ));
        }
        if let Some(why) = surf.cut {
            self.partial.push(format!(
                "{actor}: the rest-pose surface intersection check stopped at {why}; rest pairs are incomplete"
            ));
        }
        let hits = scan.hits;
        for &(li, depth, _) in &hits {
            self.leg[li].2 = true;
            self.coverage.rest.peak_depth_m = self.coverage.rest.peak_depth_m.max(depth);
        }
        self.coverage.rest.leg_vertices_crossing = hits.len();
        if !hits.is_empty() {
            self.warnings.push(format!(
                "{actor}: {} leg vertices already cross the garment in the rest pose (up to {:.3} m); they are excluded from the animated check",
                hits.len(),
                self.coverage.rest.peak_depth_m
            ));
        }
    }

    fn skin_all(&self, rig: &SkinnedAsset, pose: &[Mat4], model: Mat4) -> Vec<Vec3> {
        self.verts
            .iter()
            .map(|&v| skin(rig, pose, model, v))
            .collect()
    }

    /// Leg vertices outside every covering garment layer. A layer covers a vertex that projects
    /// inside one of its triangles within `search_depth`; the vertex is inside that layer at a
    /// signed distance up to `min_depth`. A covering triangle the vertex is outside of counts as
    /// a crossing only when the vertex's body path (hip joint, bone chain, vertex) passes through
    /// it; otherwise it is a projection onto an unrelated face and is only counted. Leg vertices
    /// are binned on a grid and each triangle queries its search prism, scanning the occupied
    /// cells instead when the prism spans more cells, so no triangle is dropped. A pass cut by a
    /// budget returns no hits: a vertex may not have met its outer layer yet.
    fn crossings(
        &self,
        pos: &[Vec3],
        joints: &[[Vec3; 3]; 2],
        req: &GaitAuditRequest,
        skip_rest: bool,
        budget: &mut usize,
    ) -> Crossings {
        let mut out = Crossings::default();
        if self.tris.is_empty() || self.leg.is_empty() {
            return out;
        }
        let reach = req.search_depth;
        let cell = reach * 0.5;
        let key = |p: Vec3| (p / cell).floor().as_ivec3();
        let mut grid: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
        for (li, &(slot, _, rest)) in self.leg.iter().enumerate() {
            let q = pos[slot as usize];
            if skip_rest && rest {
                continue;
            }
            if !q.is_finite() {
                out.nonfinite += 1;
                continue;
            }
            grid.entry(key(q)).or_default().push(li as u32);
        }
        let occupied: Vec<glam::IVec3> = grid.keys().copied().collect();
        let n = self.leg.len();
        let (mut covered, mut projected) = (vec![false; n], vec![false; n]);
        let mut crossed: Vec<Option<f32>> = vec![None; n];
        let mut visits = 0usize;
        let mut lists: Vec<&Vec<u32>> = Vec::new();
        'tris: for (i, t) in self.tris.iter().enumerate() {
            let [a, b, c] = t.map(|s| pos[s as usize]);
            if !(a.is_finite() && b.is_finite() && c.is_finite()) {
                out.nonfinite += 1;
                continue;
            }
            let Some(nrm) = ((b - a).cross(c - a) * self.tri_sign[i]).try_normalize() else {
                out.degenerate += 1;
                continue;
            };
            let edge = a.distance(b).max(b.distance(c)).max(c.distance(a));
            let grow = nrm.abs() * reach + Vec3::splat(2. * BARY_TOL * edge);
            let (lo, hi) = (a.min(b).min(c) - grow, a.max(b).max(c) + grow);
            let (klo, khi) = (key(lo), key(hi));
            let d = (khi - klo + glam::IVec3::ONE).as_i64vec3();
            let cells = (d.x * d.y * d.z).max(0) as usize;
            let scan = cells > MAX_CELLS_PER_TRIANGLE.max(occupied.len());
            visits += if scan { occupied.len() } else { cells };
            if visits > MAX_CELL_VISITS {
                out.cut = Some("max_cell_visits");
                break;
            }
            lists.clear();
            if scan {
                out.large_scans += 1;
                lists.extend(
                    occupied
                        .iter()
                        .filter(|k| k.cmpge(klo).all() && k.cmple(khi).all())
                        .filter_map(|k| grid.get(k)),
                );
            } else {
                for x in klo.x..=khi.x {
                    for y in klo.y..=khi.y {
                        for z in klo.z..=khi.z {
                            if let Some(l) = grid.get(&glam::IVec3::new(x, y, z)) {
                                lists.push(l);
                            }
                        }
                    }
                }
            }
            for &li in lists.iter().flat_map(|l| l.iter()) {
                if *budget == 0 {
                    out.cut = Some("max_pair_tests");
                    break 'tris;
                }
                *budget -= 1;
                out.pair_tests += 1;
                let li = li as usize;
                let q = pos[self.leg[li].0 as usize];
                if q.cmplt(lo).any() || q.cmpgt(hi).any() {
                    continue;
                }
                let dist = nrm.dot(q - a);
                if dist.abs() > reach || !inside(q - nrm * dist, a, b, c) {
                    continue;
                }
                if dist <= req.min_depth {
                    covered[li] = true;
                } else if self.path_crosses(li, q, joints, [a, b, c], nrm) {
                    crossed[li] = Some(crossed[li].map_or(dist, |m| m.min(dist)));
                } else {
                    projected[li] = true;
                }
            }
        }
        if out.cut.is_some() {
            return out;
        }
        for li in 0..n {
            if covered[li] {
                continue;
            }
            match crossed[li] {
                Some(d) => out.hits.push((li, d, pos[self.leg[li].0 as usize])),
                None if projected[li] => out.projection_only += 1,
                None => {}
            }
        }
        out
    }

    /// Whether the body path of leg vertex `li` (at `q`) passes through triangle `t`.
    fn path_crosses(
        &self,
        li: usize,
        q: Vec3,
        joints: &[[Vec3; 3]; 2],
        t: [Vec3; 3],
        n: Vec3,
    ) -> bool {
        let j = joints[self.leg[li].1];
        let seg = self.leg_seg[li] as usize;
        let foot = closest_on_segment(q, j[seg], j[seg + 1]);
        let path = if seg == 0 {
            vec![j[0], foot, q]
        } else {
            vec![j[0], j[1], foot, q]
        };
        path.windows(2)
            .any(|w| segment_crosses(w[0], w[1], t[0], t[1], t[2], n))
    }

    /// Proper intersections between posed leg and garment triangles. Leg triangles are binned
    /// by bounds; one spanning more than `MAX_CELLS_PER_TRIANGLE` cells joins an overflow list
    /// met by every garment triangle. Pairs sharing a vertex are skipped. Pairs found before a
    /// cut are kept: each one is a real intersection, but the count is then a lower bound.
    fn surface(&self, pos: &[Vec3], req: &GaitAuditRequest, budget: &mut usize) -> SurfaceScan {
        let mut out = SurfaceScan::default();
        if self.tris.is_empty() || self.leg_tris.is_empty() {
            return out;
        }
        let cell = req.search_depth * 0.5;
        let key = |p: Vec3| (p / cell).floor().as_ivec3();
        let corners = |t: [u32; 3]| t.map(|s| pos[s as usize]);
        let bounds = |p: [Vec3; 3]| (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        let cells_of = |lo: glam::IVec3, hi: glam::IVec3| {
            let d = (hi - lo + glam::IVec3::ONE).as_i64vec3();
            (d.x * d.y * d.z).max(0) as usize
        };
        let mut grid: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
        let mut overflow: Vec<u32> = Vec::new();
        let mut visits = 0usize;
        for (j, &(t, _)) in self.leg_tris.iter().enumerate() {
            let p = corners(t);
            if !p.iter().all(|v| v.is_finite()) {
                continue;
            }
            let (lo, hi) = bounds(p);
            let (klo, khi) = (key(lo), key(hi));
            let cells = cells_of(klo, khi);
            if cells > MAX_CELLS_PER_TRIANGLE {
                overflow.push(j as u32);
                continue;
            }
            visits += cells;
            for x in klo.x..=khi.x {
                for y in klo.y..=khi.y {
                    for z in klo.z..=khi.z {
                        grid.entry(glam::IVec3::new(x, y, z))
                            .or_default()
                            .push(j as u32);
                    }
                }
            }
        }
        let occupied: Vec<glam::IVec3> = grid.keys().copied().collect();
        let mut stamp = vec![u32::MAX; self.leg_tris.len()];
        let mut cand: Vec<u32> = Vec::new();
        'tris: for (i, &g) in self.tris.iter().enumerate() {
            let pg = corners(g);
            if !pg.iter().all(|v| v.is_finite()) {
                continue;
            }
            let (lo, hi) = bounds(pg);
            let (klo, khi) = (key(lo), key(hi));
            let cells = cells_of(klo, khi);
            let scan = cells > MAX_CELLS_PER_TRIANGLE.max(occupied.len());
            visits += if scan { occupied.len() } else { cells };
            if visits > MAX_CELL_VISITS {
                out.cut = Some("max_cell_visits");
                break;
            }
            cand.clear();
            let mut take = |l: &Vec<u32>| {
                for &j in l {
                    if stamp[j as usize] != i as u32 {
                        stamp[j as usize] = i as u32;
                        cand.push(j);
                    }
                }
            };
            if scan {
                for k in occupied.iter().filter(|k| k.cmpge(klo).all() && k.cmple(khi).all()) {
                    take(&grid[k]);
                }
            } else {
                for x in klo.x..=khi.x {
                    for y in klo.y..=khi.y {
                        for z in klo.z..=khi.z {
                            if let Some(l) = grid.get(&glam::IVec3::new(x, y, z)) {
                                take(l);
                            }
                        }
                    }
                }
            }
            cand.extend_from_slice(&overflow);
            for &j in &cand {
                if *budget == 0 {
                    out.cut = Some("max_surface_tests");
                    break 'tris;
                }
                *budget -= 1;
                let (lt, side) = self.leg_tris[j as usize];
                let pl = corners(lt);
                let (llo, lhi) = bounds(pl);
                if llo.cmpgt(hi).any() || lhi.cmplt(lo).any() || lt.iter().any(|s| g.contains(s)) {
                    continue;
                }
                if let Some(x) = surface_intersection(pg, pl) {
                    out.pairs.push((j, i as u32, x, side));
                }
            }
        }
        out
    }

    /// Runs the surface pass of one sample on the shared surface budget.
    fn sample_surface(&self, pos: &[Vec3], req: &GaitAuditRequest, frame: &mut Frame) {
        if self.leg_tris.is_empty() {
            return;
        }
        let mut b = self.surface_budget.get();
        if b == 0 {
            frame.surface_cut = Some("max_surface_tests");
            return;
        }
        let s = self.surface(pos, req, &mut b);
        self.surface_budget.set(b);
        frame.surface_cut = s.cut;
        frame.surface_tested = s.cut.is_none();
        if s.pairs.is_empty() {
            return;
        }
        let new: Vec<&(u32, u32, Vec3, usize)> = s
            .pairs
            .iter()
            .filter(|p| !self.rest_pairs.contains(&(p.0, p.1)))
            .collect();
        let mut sides = [0; 2];
        for p in &new {
            sides[p.3] += 1;
        }
        let pts: Vec<Vec3> = if new.is_empty() {
            s.pairs.iter().map(|p| p.2).collect()
        } else {
            new.iter().map(|p| p.2).collect()
        };
        frame.surface = Some(SurfaceHit {
            pairs: s.pairs.len(),
            new_pairs: new.len(),
            sides,
            point: pts.iter().copied().sum::<Vec3>() / pts.len() as f32,
        });
    }

    /// Measures one drawn pose. The second value is true when the garment test was cut short.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sample(
        &self,
        rig: &SkinnedAsset,
        pose: &[Mat4],
        model: Mat4,
        t: f32,
        ground: f32,
        req: &GaitAuditRequest,
        budget: &mut usize,
    ) -> (Frame, bool) {
        let mut frame = Frame {
            t,
            root: model.w_axis.truncate(),
            forward: model.transform_vector3(Vec3::Z),
            ..Default::default()
        };
        if pose.len() != rig.bones.len() {
            return (frame, false);
        }
        let sc = model.to_scale_rotation_translation().0.abs();
        let ws = (sc.x + sc.y + sc.z) / 3.;
        let joint = |i: usize| model.transform_point3(pose[i].transform_point3(bind_pos(rig, i)));
        frame.hip_y = joint(self.hips).y;
        let j = self.legs.map(|c| c.map(joint));
        let mut cut = false;
        if !self.tris.is_empty() {
            let pos = self.skin_all(rig, pose, model);
            self.sample_surface(&pos, req, &mut frame);
            if *budget == 0 {
                cut = true;
                frame.garment_cut = Some("max_pair_tests");
            } else {
                let scan = self.crossings(&pos, &j, req, true, budget);
                cut = scan.cut.is_some();
                frame.garment_cut = scan.cut;
                frame.garment_tested = scan.cut.is_none();
                frame.projection_only = scan.projection_only;
                frame.large_scans = scan.large_scans;
                frame.degenerate = scan.degenerate;
                frame.nonfinite = scan.nonfinite > 0;
                for (li, depth, q) in scan.hits {
                    let h = frame.garment[self.leg[li].1].get_or_insert(Hit {
                        value: 0.,
                        point: q,
                        count: 0,
                    });
                    h.count += 1;
                    if depth > h.value {
                        (h.value, h.point) = (depth, q);
                    }
                }
            }
        }
        // Left of the posed hips is +side; the right knee or ankle past the left one crosses.
        if let Some(side) = model
            .transform_vector3(pose[self.hips].transform_vector3(self.side))
            .try_normalize()
        {
            let worst = [1, 2]
                .map(|i| ((j[1][i] - j[0][i]).dot(side), (j[0][i] + j[1][i]) * 0.5))
                .into_iter()
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((amount, point)) = worst.filter(|w| w.0 > req.crossing_margin) {
                frame.crossing = Some(Hit {
                    value: amount,
                    point,
                    count: 0,
                });
            }
        }
        let mut overlap: Option<Hit> = None;
        for a in 0..2 {
            for b in 0..2 {
                let (dist, point) = segment_distance(j[0][a], j[0][a + 1], j[1][b], j[1][b + 1]);
                let depth = (self.radii[0][a] + self.radii[1][b]) * ws - dist;
                if depth > req.min_depth && overlap.is_none_or(|o| depth > o.value) {
                    overlap = Some(Hit {
                        value: depth,
                        point,
                        count: 0,
                    });
                }
            }
        }
        frame.inter_leg = overlap;
        for k in 0..2 {
            let c = self.legs[k][2];
            let points = self.sole[k]
                .iter()
                .map(|&p| model.transform_point3(pose[c].transform_point3(p)))
                .collect();
            frame.feet[k] = Foot::new(points, ground);
        }
        (frame, cut)
    }
}

/// Linear blend skinning of one rig vertex into world space.
fn skin(rig: &SkinnedAsset, pose: &[Mat4], model: Mat4, v: u32) -> Vec3 {
    let sv = &rig.vertices[v as usize];
    let p = Vec3::from_array(sv.base.position);
    let (mut acc, mut sum) = (Vec3::ZERO, 0f32);
    for k in 0..4 {
        let w = sv.weights[k];
        if w > 0. {
            if let Some(m) = pose.get(sv.joints[k] as usize) {
                acc += m.transform_point3(p) * w;
                sum += w;
            }
        }
    }
    model.transform_point3(if sum > 1e-6 { acc / sum } else { p })
}

/// Motion phase of every frame from the root path: `turning`, `locomotion` or `idle`.
pub(crate) fn phases(frames: &[Frame]) -> Vec<&'static str> {
    let n = frames.len();
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n.saturating_sub(1)));
            let dt = frames[b].t - frames[a].t;
            if !(dt > 1e-6) {
                return "idle";
            }
            let d = frames[b].root - frames[a].root;
            let speed = Vec3::new(d.x, 0., d.z).length() / dt;
            let flat = |f: Vec3| Vec3::new(f.x, 0., f.z).try_normalize();
            let yaw = match (flat(frames[a].forward), flat(frames[b].forward)) {
                (Some(x), Some(y)) => x.dot(y).clamp(-1., 1.).acos() / dt,
                _ => 0.,
            };
            if yaw > TURN_RATE {
                "turning"
            } else if speed > MOVING_SPEED {
                "locomotion"
            } else {
                "idle"
            }
        })
        .collect()
}

/// Runs of consecutive `Some` values: (first, last, index of the largest value).
fn hit_runs(series: &[Option<Hit>]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    for (i, h) in series.iter().enumerate() {
        match (h, &mut open) {
            (Some(h), Some((_, peak))) => {
                if h.value > series[*peak].map_or(f32::MIN, |p| p.value) {
                    *peak = i;
                }
            }
            (Some(_), None) => open = Some((i, i)),
            (None, Some(_)) => {
                let (first, peak) = open.take().unwrap();
                out.push((first, i - 1, peak));
            }
            (None, None) => {}
        }
    }
    if let Some((first, peak)) = open {
        out.push((first, series.len() - 1, peak));
    }
    out
}

/// Horizontal speed of a foot centre per frame (0 where the foot is missing).
fn foot_speeds(frames: &[Frame], k: usize) -> Vec<f32> {
    let n = frames.len();
    (0..n)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(n.saturating_sub(1)));
            let dt = frames[b].t - frames[a].t;
            match (&frames[a].feet[k], &frames[b].feet[k]) {
                (Some(x), Some(y)) if dt > 1e-6 => {
                    let d = y.center - x.center;
                    Vec3::new(d.x, 0., d.z).length() / dt
                }
                _ => 0.,
            }
        })
        .collect()
}

/// Per-foot sample counts and the findings of a sampled actor.
pub(crate) struct Judged {
    pub findings: Vec<GaitFinding>,
    pub contact: [usize; 2],
    pub swing: [usize; 2],
    pub phases: BTreeMap<&'static str, usize>,
}

/// Turns sampled frames into findings. Pure: depends only on the frames and options.
pub(crate) fn judge(actor: &str, frames: &[Frame], req: &GaitAuditRequest, step: f32) -> Judged {
    let phase = phases(frames);
    let mut out = Vec::new();
    let long = |a: usize, b: usize| frames[b].t - frames[a].t + step + 1e-4 >= req.min_seconds;
    let make =
        |code: &'static str, side: Option<&'static str>, run: (usize, usize, usize), h: Hit| {
            let (first, last, peak) = run;
            let mut phases: Vec<&'static str> = Vec::new();
            for p in &phase[first..=last] {
                if !phases.contains(p) {
                    phases.push(p);
                }
            }
            GaitFinding {
                code,
                severity: "warning",
                actor: actor.into(),
                side,
                start: frames[first].t,
                end: frames[last].t,
                seconds: frames[last].t - frames[first].t + step,
                peak_time: frames[peak].t,
                peak_m: h.value,
                peak_point: h.point.to_array(),
                phase: phase[peak],
                phases,
                samples: last - first + 1,
                vertices: None,
                class: None,
                kind: "physical",
                evidence: "",
                estimate: false,
                detail: String::new(),
            }
        };
    for k in 0..2 {
        let series: Vec<Option<Hit>> = frames.iter().map(|f| f.garment[k]).collect();
        for run in hit_runs(&series).into_iter().filter(|r| long(r.0, r.1)) {
            let h = series[run.2].unwrap();
            let count = series[run.0..=run.1]
                .iter()
                .flatten()
                .map(|h| h.count)
                .max()
                .unwrap_or(0);
            let mut f = make("garment_leg_crossing", Some(SIDES[k]), run, h);
            f.severity = if h.value >= SEVERE_CROSSING {
                "error"
            } else {
                "warning"
            };
            f.vertices = Some(count);
            f.evidence = "skinned_leg_vertices_vs_skinned_garment_triangles";
            f.detail = format!(
                "Up to {count} {} leg vertices lie outside every covering garment layer, {:.3} m at the peak",
                SIDES[k], h.value
            );
            out.push(f);
        }
    }
    let series: Vec<Option<Hit>> = frames.iter().map(|f| f.inter_leg).collect();
    for run in hit_runs(&series).into_iter().filter(|r| long(r.0, r.1)) {
        let h = series[run.2].unwrap();
        let mut f = make("inter_leg_penetration", None, run, h);
        f.severity = if h.value >= SEVERE_CROSSING {
            "error"
        } else {
            "warning"
        };
        f.evidence = "measured_leg_core_capsules";
        f.estimate = true;
        f.detail = format!(
            "The leg core capsules overlap by {:.3} m at the peak",
            h.value
        );
        out.push(f);
    }
    let series: Vec<Option<Hit>> = frames.iter().map(|f| f.crossing).collect();
    for run in hit_runs(&series).into_iter().filter(|r| long(r.0, r.1)) {
        let h = series[run.2].unwrap();
        let mut f = make("leg_crossing", None, run, h);
        f.severity = "error";
        f.evidence = "knee_and_ankle_joints_across_hip_axis";
        f.detail = format!(
            "A knee or ankle passes {:.3} m to the far side of the other leg across the hip axis",
            h.value
        );
        out.push(f);
    }
    let band = req.contact_band;
    let speeds = [foot_speeds(frames, 0), foot_speeds(frames, 1)];
    let (mut contact, mut swing) = ([0usize; 2], [0usize; 2]);
    for k in 0..2 {
        let other = 1 - k;
        for (i, f) in frames.iter().enumerate() {
            if let Some(foot) = &f.feet[k] {
                if foot.height <= band {
                    contact[k] += 1;
                } else if speeds[k][i] >= STANCE_SPEED {
                    swing[k] += 1;
                }
            }
        }
        let sink: Vec<Option<Hit>> = frames
            .iter()
            .map(|f| {
                f.feet[k]
                    .as_ref()
                    .filter(|x| x.height < -req.sink_tolerance)
                    .map(|x| Hit {
                        value: -x.height,
                        point: x.center,
                        count: 0,
                    })
            })
            .collect();
        for run in hit_runs(&sink).into_iter().filter(|r| long(r.0, r.1)) {
            let h = sink[run.2].unwrap();
            let mut f = make("foot_sinking", Some(SIDES[k]), run, h);
            f.severity = if h.value >= SEVERE_FOOT {
                "error"
            } else {
                "warning"
            };
            f.evidence = "skinned_sole_vertices";
            f.detail = format!(
                "The {} sole is {:.3} m below the ground at the peak",
                SIDES[k], h.value
            );
            out.push(f);
        }
        let hover: Vec<Option<Hit>> = frames
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let (x, o) = (f.feet[k].as_ref()?, f.feet[other].as_ref()?);
                (x.height > band && speeds[k][i] < STANCE_SPEED && o.height <= band).then_some(
                    Hit {
                        value: x.height,
                        point: x.center,
                        count: 0,
                    },
                )
            })
            .collect();
        for run in hit_runs(&hover).into_iter().filter(|r| long(r.0, r.1)) {
            let h = hover[run.2].unwrap();
            let mut f = make("foot_hovering", Some(SIDES[k]), run, h);
            f.severity = if h.value >= SEVERE_FOOT {
                "error"
            } else {
                "warning"
            };
            f.evidence = "skinned_sole_vertices";
            f.detail = format!(
                "The stationary {} foot stays {:.3} m above the ground while the other foot is down",
                SIDES[k], h.value
            );
            out.push(f);
        }
        // Contacts: the most stationary sole point that stays in contact measures the slide,
        // so rolling from heel to toe is not mistaken for drift.
        let touching: Vec<Option<Hit>> = frames
            .iter()
            .map(|f| {
                f.feet[k]
                    .as_ref()
                    .filter(|x| x.height <= band)
                    .map(|x| Hit {
                        value: 0.,
                        point: x.center,
                        count: 0,
                    })
            })
            .collect();
        for (first, last, _) in hit_runs(&touching).into_iter().filter(|r| long(r.0, r.1)) {
            let base = frames[first].feet[k].as_ref().unwrap();
            let (mut peak, mut worst, mut point) = (first, 0f32, base.center);
            for (i, f) in frames.iter().enumerate().take(last + 1).skip(first + 1) {
                let cur = f.feet[k].as_ref().unwrap();
                let flat = |d: Vec3| Vec3::new(d.x, 0., d.z).length();
                let pinned = (0..base.points.len().min(cur.points.len()))
                    .filter(|&j| base.heights[j] <= band && cur.heights[j] <= band)
                    .map(|j| flat(cur.points[j] - base.points[j]))
                    .fold(None, |m: Option<f32>, d| Some(m.map_or(d, |m| m.min(d))));
                let d = pinned.unwrap_or_else(|| flat(cur.center - base.center));
                if d > worst {
                    (peak, worst, point) = (i, d, cur.center);
                }
            }
            if worst > req.drift_tolerance {
                let h = Hit {
                    value: worst,
                    point,
                    count: 0,
                };
                let mut f = make("stance_drift", Some(SIDES[k]), (first, last, peak), h);
                f.severity = if worst >= SEVERE_FOOT {
                    "error"
                } else {
                    "warning"
                };
                f.evidence = "skinned_sole_vertices_in_contact";
                f.detail = format!(
                    "The {} foot slides {worst:.3} m while in contact with the ground",
                    SIDES[k]
                );
                out.push(f);
            }
        }
    }
    let mut stance: Vec<f32> = frames
        .iter()
        .filter(|f| f.feet.iter().flatten().any(|x| x.height <= band))
        .map(|f| f.hip_y)
        .collect();
    stance.sort_by(f32::total_cmp);
    let stance_hip = stance.get(stance.len() / 2).copied();
    let off: Vec<Option<Hit>> = frames
        .iter()
        .map(|f| match (&f.feet[0], &f.feet[1]) {
            (Some(a), Some(b)) if a.height > band && b.height > band => Some(Hit {
                value: a.height.min(b.height),
                point: (a.center + b.center) * 0.5,
                count: 0,
            }),
            _ => None,
        })
        .collect();
    for run in hit_runs(&off).into_iter().filter(|r| long(r.0, r.1)) {
        let h = off[run.2].unwrap();
        let raised = frames[run.0..=run.1]
            .iter()
            .map(|f| f.hip_y)
            .fold(f32::MIN, f32::max);
        let airborne = stance_hip.is_some_and(|s| raised > s + band);
        let mut f = make("both_feet_off_ground", None, run, h);
        f.class = Some(if airborne { "airborne" } else { "hover" });
        f.severity = match (airborne, h.value >= SEVERE_FOOT) {
            (true, _) => "info",
            (false, true) => "error",
            (false, false) => "warning",
        };
        f.evidence = "skinned_sole_vertices_and_hip_height";
        f.estimate = stance_hip.is_none();
        f.detail = if airborne {
            format!("Both feet leave the ground (gap {:.3} m) while the hips rise: a jump or run flight phase", h.value)
        } else {
            format!(
                "Both feet stay {:.3} m above the ground without the hips rising: the body floats",
                h.value
            )
        };
        out.push(f);
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.code.cmp(b.code)));
    let mut counts = BTreeMap::new();
    for p in phase {
        *counts.entry(p).or_insert(0) += 1;
    }
    Judged {
        findings: out,
        contact,
        swing,
        phases: counts,
    }
}

/// Folds the per-sample garment evidence of `frames` into `gc`. Pure: depends only on frames.
pub(crate) fn summarize(gc: &mut GarmentCheck, frames: &[Frame]) {
    let n = frames.len();
    gc.samples_tested = frames.iter().filter(|f| f.garment_tested).count();
    gc.samples_untested = n - gc.samples_tested;
    gc.first_untested_time = frames.iter().find(|f| !f.garment_tested).map(|f| f.t);
    gc.untested_reasons.clear();
    for r in frames.iter().filter_map(|f| f.garment_cut) {
        if !gc.untested_reasons.contains(&r) {
            gc.untested_reasons.push(r);
        }
    }
    gc.large_triangle_scans = frames.iter().map(|f| f.large_scans).max().unwrap_or(0);
    let degenerate = frames.iter().map(|f| f.degenerate).max().unwrap_or(0);
    gc.degenerate_triangles = gc.degenerate_triangles.max(degenerate);
    gc.nonfinite_samples = frames.iter().filter(|f| f.nonfinite).count();
    let po = &mut gc.projection_only;
    po.samples = frames.iter().filter(|f| f.projection_only > 0).count();
    po.peak_vertices = 0;
    po.peak_time = None;
    for f in frames {
        if f.projection_only > po.peak_vertices {
            (po.peak_vertices, po.peak_time) = (f.projection_only, Some(f.t));
        }
    }
    let s = &mut gc.surface;
    s.samples_tested = frames.iter().filter(|f| f.surface_tested).count();
    s.samples_untested = n - s.samples_tested;
    s.first_untested_time = frames.iter().find(|f| !f.surface_tested).map(|f| f.t);
    let series: Vec<Option<Hit>> = frames
        .iter()
        .map(|f| {
            f.surface.filter(|h| h.new_pairs > 0).map(|h| Hit {
                value: h.new_pairs as f32,
                point: h.point,
                count: h.new_pairs,
            })
        })
        .collect();
    s.samples_with_new_pairs = series.iter().flatten().count();
    (s.peak_new_pairs, s.peak_time, s.peak_point) = (0, None, None);
    for (f, h) in frames.iter().zip(&series) {
        if let Some(h) = h.filter(|h| h.count > s.peak_new_pairs) {
            s.peak_new_pairs = h.count;
            s.peak_time = Some(f.t);
            s.peak_point = Some(h.point.to_array());
        }
    }
    let runs = hit_runs(&series);
    s.intervals_truncated = runs.len() > MAX_SURFACE_INTERVALS;
    s.intervals = runs
        .into_iter()
        .take(MAX_SURFACE_INTERVALS)
        .map(|(first, last, peak)| {
            let h = frames[peak].surface.expect("a run peak has surface pairs");
            SurfaceInterval {
                start: frames[first].t,
                end: frames[last].t,
                peak_time: frames[peak].t,
                peak_new_pairs: h.new_pairs,
                peak_point: h.point.to_array(),
                sides: h.sides,
            }
        })
        .collect();
}

/// Audits the lower bodies of the selected actors over their final drawn poses. Never mutates
/// `doc` and never writes files.
pub fn audit(doc: &SceneDocument, req: &GaitAuditRequest) -> Result<GaitAudit, String> {
    req.validate()?;
    let track = doc
        .cinematic_track
        .as_ref()
        .ok_or("gait_audit needs a cinematic track")?;
    let duration = track.duration();
    let start = req.start.unwrap_or(0.);
    let end = req.end.unwrap_or(duration);
    if end > duration + 1e-4 || start >= end {
        return Err(format!(
            "gait_audit interval {start}-{end} s must lie inside the track (0-{duration} s)"
        ));
    }
    let end = end.min(duration);
    let mut coverage = GaitCoverage::default();
    let mut actors: Vec<String> = if req.actors.is_empty() {
        let mut all: Vec<String> = Vec::new();
        for a in &track.actors {
            if !all.contains(&a.target) {
                all.push(a.target.clone());
            }
        }
        all
    } else {
        for a in &req.actors {
            if !doc.entities.iter().any(|e| &e.name == a) {
                return Err(format!("gait_audit actor {a} is not a scene entity"));
            }
        }
        req.actors.clone()
    };
    if actors.len() > MAX_ACTORS {
        coverage.partial.push(format!(
            "only the first {MAX_ACTORS} of {} actors were audited",
            actors.len()
        ));
        actors.truncate(MAX_ACTORS);
    }
    let per_actor = MAX_SAMPLES_PER_ACTOR.min(MAX_POSE_EVALUATIONS / actors.len().max(1));
    let span = end - start;
    let mut step = req.step;
    let mut n = (span / step - 1e-4).ceil().max(1.) as usize + 1;
    if n > per_actor {
        n = per_actor;
        step = span / (n - 1) as f32;
        coverage.partial.push(format!(
            "step raised from {:.4} s to {step:.4} s to stay within {per_actor} samples per actor",
            req.step
        ));
    }
    let times: Vec<f32> = (0..n)
        .map(|i| {
            if i + 1 == n {
                end
            } else {
                start + i as f32 * step
            }
        })
        .collect();
    let world = LuroWorld::from_scene(doc);
    let (mut cache, mut clips) = (RigCache::new(), MotionClips::new());
    let mut budget = req.max_pair_tests;
    let mut surface_budget = req.max_surface_tests;
    let mut findings = Vec::new();
    for actor in &actors {
        let Some((uri, model, pose)) = drawn_pose(&world, times[0], &mut cache, &mut clips, actor)
        else {
            coverage.skipped.push(GaitSkip {
                actor: actor.clone(),
                reason: "no loadable skinned rig drawn in an animated pose".into(),
            });
            continue;
        };
        coverage.pose_evaluations += 1;
        let Some(rig) = cache.get(&uri).and_then(|r| r.as_ref().ok()).cloned() else {
            continue;
        };
        let sc = model.to_scale_rotation_translation().0.abs();
        let scale = ((sc.x + sc.y + sc.z) / 3.).max(1e-6);
        let wants = !req.garment.is_empty() || !req.legs.is_empty();
        let ranges = if wants {
            match primitive_ranges(&uri) {
                Ok(r) => Some(r),
                Err(e) => {
                    coverage.warnings.push(format!(
                        "{actor}: could not read the primitive ranges of {uri}: {e}"
                    ));
                    None
                }
            }
        } else {
            None
        };
        let mut g = match GaitRig::prepare(&rig, ranges.as_deref(), req, scale, actor, &uri) {
            Ok(g) => g,
            Err(why) => {
                coverage.skipped.push(GaitSkip {
                    actor: actor.clone(),
                    reason: format!("unsupported rig {uri}: {why}"),
                });
                continue;
            }
        };
        let ground = req
            .ground
            .or_else(|| track.footing_for(actor).map(|f| f.ground))
            .unwrap_or(0.);
        let before = budget;
        let surface_before = surface_budget;
        g.surface_budget.set(surface_budget);
        let mut frames = Vec::with_capacity(times.len());
        let mut first = Some((model, pose));
        // Opt-in garment fit (Cinema 47c): sample the drawn, fitted surface.
        let mut fitted_rig = track.garment_for(actor).map(|_| rig.clone());
        let mut fit_error = None;
        for &t in &times {
            let (model, pose) = match first.take() {
                Some(p) => p,
                None => match drawn_pose(&world, t, &mut cache, &mut clips, actor) {
                    Some((_, m, p)) => {
                        coverage.pose_evaluations += 1;
                        (m, p)
                    }
                    None => {
                        coverage
                            .partial
                            .push(format!("{actor}: no drawn pose from {t:.2} s on"));
                        break;
                    }
                },
            };
            let drawn = match fitted_rig.as_mut() {
                Some(fr) => {
                    match crate::garment_fit::fit_actor(&uri, &rig, Some(track), actor, &pose) {
                        Some(Ok(fit)) => {
                            for o in &fit.overrides {
                                let v = &mut fr.vertices[o.index as usize];
                                v.base.position = o.position;
                                v.base.normal = o.normal;
                            }
                        }
                        Some(Err(e)) => fit_error = Some(e),
                        None => {}
                    }
                    &*fr
                }
                None => &rig,
            };
            let (frame, _) = g.sample(drawn, &pose, model, t, ground, req, &mut budget);
            frames.push(frame);
        }
        if let Some(e) = fit_error {
            coverage
                .warnings
                .push(format!("{actor}: garment fit not applied: {e}"));
        }
        let judged = judge(actor, &frames, req, step);
        g.coverage.samples = frames.len();
        g.coverage.ground = ground;
        g.coverage.phase_samples = judged.phases;
        g.coverage.contact_samples = judged.contact;
        g.coverage.swing_samples = judged.swing;
        g.coverage.pair_tests = before - budget;
        surface_budget = g.surface_budget.get();
        if let Some(gc) = g.coverage.garment_check.as_mut() {
            summarize(gc, &frames);
            gc.surface.tests = surface_before - surface_budget;
            let n = frames.len();
            if let Some(t0) = gc.first_untested_time {
                g.partial.push(format!(
                    "{actor}: garment crossing test incomplete for {} of {n} samples, first at {t0:.2} s ({}); untested samples report no crossings",
                    gc.samples_untested,
                    gc.untested_reasons.join(", ")
                ));
            }
            if let Some(t0) = gc.surface.first_untested_time {
                let mut why: Vec<&str> = Vec::new();
                for r in frames.iter().filter_map(|f| f.surface_cut) {
                    if !why.contains(&r) {
                        why.push(r);
                    }
                }
                g.partial.push(format!(
                    "{actor}: surface intersection evidence incomplete for {} of {n} samples, first at {t0:.2} s ({}); its counts are lower bounds",
                    gc.surface.samples_untested,
                    why.join(", ")
                ));
            }
            if gc.nonfinite_samples > 0 {
                g.partial.push(format!(
                    "{actor}: non-finite skinned positions in {} samples were skipped by the garment check",
                    gc.nonfinite_samples
                ));
            }
            if gc.surface.intervals_truncated {
                g.partial.push(format!(
                    "{actor}: only the first {MAX_SURFACE_INTERVALS} surface intersection intervals are listed"
                ));
            }
        }
        coverage.warnings.append(&mut g.warnings);
        coverage.partial.append(&mut g.partial);
        coverage.actors_audited.push(g.coverage);
        findings.extend(judged.findings);
    }
    let mut summary = GaitSummary {
        findings_total: findings.len(),
        ..Default::default()
    };
    for f in &findings {
        *summary.by_code.entry(f.code).or_insert(0) += 1;
        match f.severity {
            "error" => summary.errors += 1,
            "warning" => summary.warnings += 1,
            _ => summary.infos += 1,
        }
    }
    if findings.len() > MAX_FINDINGS {
        coverage.partial.push(format!(
            "{} findings, only the first {MAX_FINDINGS} are listed",
            findings.len()
        ));
        findings.truncate(MAX_FINDINGS);
    }
    coverage.complete = coverage.skipped.is_empty() && coverage.partial.is_empty();
    Ok(GaitAudit {
        interval: [start, end],
        step,
        summary,
        findings,
        coverage,
        options: req.clone(),
        limitations: LIMITATIONS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Vertex3D;
    use crate::skeleton::{Bone, SkinnedVertex};
    use glam::Quat;
    use std::f32::consts::TAU;

    const BONES: [(&str, Option<usize>, [f32; 3]); 12] = [
        ("Root", None, [0., 0., 0.]),
        ("Hips", Some(0), [0., 1., 0.]),
        ("Thigh.L", Some(1), [0.1, 0.95, 0.]),
        ("Shin.L", Some(2), [0.1, 0.5, 0.]),
        ("Foot.L", Some(3), [0.1, 0.08, 0.]),
        ("Thigh.R", Some(1), [-0.1, 0.95, 0.]),
        ("Shin.R", Some(5), [-0.1, 0.5, 0.]),
        ("Foot.R", Some(6), [-0.1, 0.08, 0.]),
        ("Chest", Some(1), [0., 1.35, 0.]),
        ("UpperArm.L", Some(8), [0.2, 1.45, 0.]),
        ("ForeArm.L", Some(9), [0.25, 1.15, 0.]),
        ("Hand.L", Some(10), [0.25, 0.9, 0.]),
    ];
    const STEP: f32 = 1. / 24.;

    #[derive(Default)]
    struct Builder {
        v: Vec<SkinnedVertex>,
        i: Vec<u32>,
        ranges: Vec<PrimitiveRange>,
    }

    impl Builder {
        fn vert(&mut self, p: Vec3, joint: u16) -> u32 {
            self.v.push(SkinnedVertex {
                base: Vertex3D {
                    position: p.to_array(),
                    normal: [0., 1., 0.],
                    uv: [0.; 2],
                    color: [1.; 4],
                },
                joints: [joint, 0, 0, 0],
                weights: [1., 0., 0., 0.],
            });
            self.v.len() as u32 - 1
        }

        #[allow(clippy::too_many_arguments)]
        fn tube(
            &mut self,
            cx: f32,
            rx: f32,
            rz: f32,
            top: f32,
            bottom: f32,
            rings: usize,
            joint: &dyn Fn(f32) -> u16,
        ) {
            let seg = 16;
            let base = self.v.len() as u32;
            for r in 0..=rings {
                let y = top + (bottom - top) * r as f32 / rings as f32;
                for s in 0..seg {
                    let a = TAU * s as f32 / seg as f32;
                    self.vert(Vec3::new(cx + rx * a.cos(), y, rz * a.sin()), joint(y));
                }
            }
            for r in 0..rings {
                for s in 0..seg {
                    let a = base + (r * seg + s) as u32;
                    let b = base + (r * seg + (s + 1) % seg) as u32;
                    let (c, d) = (a + seg as u32, b + seg as u32);
                    self.i.extend([a, c, b, b, c, d]);
                }
            }
        }

        fn boxed(&mut self, lo: Vec3, hi: Vec3, joint: u16) {
            let c: Vec<u32> = (0..8)
                .map(|k| {
                    let p = Vec3::new(
                        if k & 1 == 0 { lo.x } else { hi.x },
                        if k & 2 == 0 { lo.y } else { hi.y },
                        if k & 4 == 0 { lo.z } else { hi.z },
                    );
                    self.vert(p, joint)
                })
                .collect();
            for f in [
                [0, 1, 3, 2],
                [4, 6, 7, 5],
                [0, 4, 5, 1],
                [2, 3, 7, 6],
                [0, 2, 6, 4],
                [1, 5, 7, 3],
            ] {
                self.i
                    .extend([c[f[0]], c[f[1]], c[f[2]], c[f[0]], c[f[2]], c[f[3]]]);
            }
        }

        fn quad(&mut self, c: [Vec3; 4], joint: u16) {
            let q: Vec<u32> = c.iter().map(|&p| self.vert(p, joint)).collect();
            self.i.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        }

        fn close(&mut self, start: usize, material: u32, name: &str) {
            self.ranges.push(PrimitiveRange {
                start: start as u32,
                count: (self.i.len() - start) as u32,
                material_index: Some(material),
                material_name: Some(name.into()),
                base_color: [1.; 4],
            });
        }
    }

    /// Trousers (6) over both legs, shoes (7), and a coat (4) of two overlapping shells from
    /// 0.1 m above the hips down to a hem 0.433 m below them, front-back half depth `coat_rz`,
    /// plus a sleeve cuff (also material 4) weighted to the left forearm, in front of the shin.
    fn rig(coat_rz: f32) -> (SkinnedAsset, Vec<PrimitiveRange>) {
        let bones = BONES
            .iter()
            .map(|&(name, parent, world)| {
                let w = Vec3::from_array(world);
                let pw = parent.map_or(Vec3::ZERO, |p| Vec3::from_array(BONES[p].2));
                Bone {
                    name: name.into(),
                    parent,
                    rest_translation: w - pw,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                    inverse_bind_matrix: Mat4::from_translation(-w),
                }
            })
            .collect();
        let mut b = Builder::default();
        let s = b.i.len();
        b.tube(0.1, 0.06, 0.06, 0.95, 0.1, 10, &|y| {
            if y > 0.5 {
                2
            } else {
                3
            }
        });
        b.tube(-0.1, 0.06, 0.06, 0.95, 0.1, 10, &|y| {
            if y > 0.5 {
                5
            } else {
                6
            }
        });
        b.close(s, 6, "Trousers");
        let s = b.i.len();
        b.boxed(Vec3::new(0.06, 0., -0.05), Vec3::new(0.14, 0.08, 0.15), 4);
        b.boxed(Vec3::new(-0.14, 0., -0.05), Vec3::new(-0.06, 0.08, 0.15), 7);
        b.close(s, 7, "Shoes");
        let s = b.i.len();
        b.tube(0., 0.22, coat_rz, 1.1, 0.567, 6, &|_| 1);
        b.tube(0., 0.23, coat_rz + 0.01, 1.1, 0.567, 6, &|_| 1);
        let q: Vec<u32> = [[0.06, 0.40], [0.14, 0.40], [0.14, 0.55], [0.06, 0.55]]
            .iter()
            .map(|&[x, y]| b.vert(Vec3::new(x, y, 0.03), 10))
            .collect();
        b.i.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
        b.close(s, 4, "Coat");
        let rig = SkinnedAsset {
            name: "gait_test".into(),
            bones,
            vertices: b.v,
            indices: b.i,
            clips: vec![],
        };
        (rig, b.ranges)
    }

    /// Left leg rotated about the hip joint (negative X angles swing it forward).
    fn leg_pose(rig: &SkinnedAsset, axis: Vec3, deg: f32) -> Vec<Mat4> {
        let mut pose = vec![Mat4::IDENTITY; rig.bones.len()];
        let h = Vec3::new(0.1, 0.95, 0.);
        let m = Mat4::from_translation(h)
            * Mat4::from_axis_angle(axis, deg.to_radians())
            * Mat4::from_translation(-h);
        for i in [2, 3, 4] {
            pose[i] = m;
        }
        pose
    }

    fn coat_request(below: Option<f32>) -> GaitAuditRequest {
        GaitAuditRequest {
            garment: vec![MaterialRef::Index(4)],
            legs: vec![MaterialRef::Name("Trousers".into())],
            below_hip: below,
            ..Default::default()
        }
    }

    /// One second walking forward at 0.8 m/s: rest pose, then a 40 degree stride from 0.5 s.
    fn walk(rig: &SkinnedAsset, g: &GaitRig, req: &GaitAuditRequest) -> (Vec<Frame>, bool) {
        let mut budget = req.max_pair_tests;
        let mut cut = false;
        let frames = (0..=24)
            .map(|f| {
                let t = f as f32 * STEP;
                let pose = if t >= 0.5 - 1e-4 {
                    leg_pose(rig, Vec3::X, -40.)
                } else {
                    vec![Mat4::IDENTITY; rig.bones.len()]
                };
                let model = Mat4::from_translation(Vec3::new(0., 0., 0.8 * t));
                let (frame, c) = g.sample(rig, &pose, model, t, 0., req, &mut budget);
                cut |= c;
                frame
            })
            .collect();
        (frames, cut)
    }

    fn codes<'a>(j: &'a Judged, code: &str) -> Vec<&'a GaitFinding> {
        j.findings.iter().filter(|f| f.code == code).collect()
    }

    #[test]
    fn gait_audit_finds_stride_through_coat_but_clear_rest_pose() {
        let (rig, ranges) = rig(0.15);
        let req = coat_request(Some(0.7));
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert_eq!(g.coverage.leg_source, "materials");
        assert_eq!(
            g.coverage.sleeve_triangles_ignored, 2,
            "the cuff is weighted to the forearm"
        );
        assert_eq!(g.coverage.rest, RestCheck::default(), "rest pose is clear");
        assert!(g.coverage.checks.contains(&"garment_leg_crossing"));
        let (frames, cut) = walk(&rig, &g, &req);
        assert!(!cut);
        let j = judge("Mara", &frames, &req, STEP);
        let found = codes(&j, "garment_leg_crossing");
        assert_eq!(found.len(), 1, "{:#?}", j.findings);
        let f = found[0];
        assert_eq!(f.side, Some("left"));
        assert!((0.49..=0.55).contains(&f.start), "{f:?}");
        assert!(f.end >= 0.99, "{f:?}");
        assert!(
            f.peak_m >= SEVERE_CROSSING && f.peak_m <= req.search_depth,
            "{f:?}"
        );
        assert_eq!(f.severity, "error");
        assert!(f.vertices.is_some_and(|v| v > 0));
        assert_eq!(f.phase, "locomotion");
        assert_eq!(f.kind, "physical");
        // Without the sleeve filter the cuff in front of the shin would cross at rest.
        assert!(j
            .findings
            .iter()
            .all(|f| f.code != "garment_leg_crossing" || f.side == Some("left")));
    }

    #[test]
    fn gait_audit_hip_band_defaults_to_the_hem_and_clears_a_corrected_coat() {
        let (wide, ranges) = rig(0.45);
        let req = coat_request(None);
        let g = GaitRig::prepare(&wide, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert!(
            (g.coverage.region_m[1] - 0.453).abs() < 1e-3,
            "{:?}",
            g.coverage.region_m
        );
        assert!(g.coverage.garment_triangles > 0 && g.coverage.leg_vertices > 0);
        let (frames, _) = walk(&wide, &g, &req);
        let j = judge("Mara", &frames, &req, STEP);
        assert!(
            codes(&j, "garment_leg_crossing").is_empty(),
            "{:#?}",
            j.findings
        );
        // Same stride with the narrow coat and the default hem band is still caught.
        let (narrow, ranges) = rig(0.15);
        let g = GaitRig::prepare(&narrow, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        let (frames, _) = walk(&narrow, &g, &req);
        assert_eq!(
            codes(&judge("Mara", &frames, &req, STEP), "garment_leg_crossing").len(),
            1
        );
    }

    #[test]
    fn gait_audit_detects_leg_crossing_with_negative_control() {
        let (rig, ranges) = rig(0.15);
        let req = GaitAuditRequest::default();
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert!(!g.coverage.checks.contains(&"garment_leg_crossing"));
        assert!(g
            .warnings
            .iter()
            .any(|w| w.contains("no garment materials selected")));
        assert_eq!(g.coverage.leg_source, "leg_bone_weights");
        let run = |deg: f32| {
            let mut budget = req.max_pair_tests;
            let frames: Vec<Frame> = (0..12)
                .map(|f| {
                    let pose = leg_pose(&rig, Vec3::Z, deg);
                    g.sample(
                        &rig,
                        &pose,
                        Mat4::IDENTITY,
                        f as f32 * STEP,
                        0.,
                        &req,
                        &mut budget,
                    )
                    .0
                })
                .collect();
            judge("Mara", &frames, &req, STEP)
        };
        let crossed = run(-30.);
        let c = codes(&crossed, "leg_crossing");
        assert_eq!(c.len(), 1, "{:#?}", crossed.findings);
        assert!(c[0].peak_m > 0.15, "{:?}", c[0]);
        let p = codes(&crossed, "inter_leg_penetration");
        assert_eq!(p.len(), 1);
        assert!(p[0].estimate);
        let still = run(0.);
        assert!(still.findings.is_empty(), "{:#?}", still.findings);
        assert_eq!(still.contact, [12, 12]);
    }

    fn foot(x: f32, z: f32, h: f32) -> Option<Foot> {
        let p = |dx: f32, dz: f32| Vec3::new(x + dx, h, z + dz);
        Foot::new(
            vec![
                p(-0.04, -0.08),
                p(0.04, -0.08),
                p(-0.04, 0.08),
                p(0.04, 0.08),
            ],
            0.,
        )
    }

    fn feet(f: impl Fn(f32) -> ([Option<Foot>; 2], f32)) -> Judged {
        let frames: Vec<Frame> = (0..=24)
            .map(|i| {
                let t = i as f32 * STEP;
                let (feet, hip_y) = f(t);
                Frame {
                    t,
                    forward: Vec3::Z,
                    hip_y,
                    feet,
                    ..Default::default()
                }
            })
            .collect();
        judge("Mara", &frames, &GaitAuditRequest::default(), STEP)
    }

    #[test]
    fn gait_audit_separates_drift_hover_airborne_and_sinking_from_normal_swing() {
        let swing = |t: f32| foot(-0.1, 1.2 * t, 0.1);
        let normal = feet(|t| ([foot(0.1, 0., 0.), swing(t)], 0.9));
        assert!(normal.findings.is_empty(), "{:#?}", normal.findings);
        assert_eq!(normal.swing[1], 25);
        let drift = feet(|t| ([foot(0.06 * t, 0., 0.), swing(t)], 0.9));
        let d = codes(&drift, "stance_drift");
        assert_eq!(drift.findings.len(), 1, "{:#?}", drift.findings);
        assert_eq!(d[0].side, Some("left"));
        assert!((d[0].peak_m - 0.06).abs() < 0.005, "{:?}", d[0]);
        let lifted = |t: f32, h: f32| if t < 0.2 { 0. } else { h };
        let hover = feet(|t| {
            (
                [
                    foot(0.1, 0., lifted(t, 0.05)),
                    foot(-0.1, 0., lifted(t, 0.05)),
                ],
                0.9,
            )
        });
        let h = codes(&hover, "both_feet_off_ground");
        assert_eq!(h.len(), 1, "{:#?}", hover.findings);
        assert_eq!((h[0].class, h[0].severity), (Some("hover"), "warning"));
        let jump = feet(|t| {
            (
                [
                    foot(0.1, 0., lifted(t, 0.2)),
                    foot(-0.1, 0., lifted(t, 0.2)),
                ],
                0.9 + lifted(t, 0.2),
            )
        });
        let a = codes(&jump, "both_feet_off_ground");
        assert_eq!(
            (a.len(), a[0].class, a[0].severity),
            (1, Some("airborne"), "info")
        );
        let sink = feet(|_| ([foot(0.1, 0., -0.03), foot(-0.1, 0., 0.)], 0.9));
        let s = codes(&sink, "foot_sinking");
        assert_eq!(
            (sink.findings.len(), s[0].side),
            (1, Some("left")),
            "{:#?}",
            sink.findings
        );
        assert!((s[0].peak_m - 0.03).abs() < 1e-4);
        let gap = feet(|_| ([foot(0.1, 0., 0.04), foot(-0.1, 0., 0.)], 0.9));
        let g = codes(&gap, "foot_hovering");
        assert_eq!(
            (gap.findings.len(), g[0].side),
            (1, Some("left")),
            "{:#?}",
            gap.findings
        );
    }

    #[test]
    fn gait_audit_budgets_truncate_and_report_partial_coverage() {
        let (rig, ranges) = rig(0.15);
        let mut req = coat_request(Some(0.7));
        req.max_leg_vertices = 16;
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert_eq!(g.coverage.leg_vertices, 16.min(g.coverage.leg_vertices));
        assert!(
            g.partial.iter().any(|p| p.contains("max_leg_vertices")),
            "{:?}",
            g.partial
        );
        let mut req = coat_request(Some(0.7));
        req.max_pair_tests = 1000;
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        let (_, cut) = walk(&rig, &g, &req);
        assert!(cut, "the pair-test budget must cut the garment test short");
    }

    /// Bones, trousers (6) and shoes (7) of [`rig`] with a custom garment (material 4).
    fn rig_with(garment: &dyn Fn(&mut Builder)) -> (SkinnedAsset, Vec<PrimitiveRange>) {
        let bones = BONES
            .iter()
            .map(|&(name, parent, world)| {
                let w = Vec3::from_array(world);
                let pw = parent.map_or(Vec3::ZERO, |p| Vec3::from_array(BONES[p].2));
                Bone {
                    name: name.into(),
                    parent,
                    rest_translation: w - pw,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                    inverse_bind_matrix: Mat4::from_translation(-w),
                }
            })
            .collect();
        let mut b = Builder::default();
        let s = b.i.len();
        b.tube(0.1, 0.06, 0.06, 0.95, 0.1, 10, &|y| if y > 0.5 { 2 } else { 3 });
        b.tube(-0.1, 0.06, 0.06, 0.95, 0.1, 10, &|y| if y > 0.5 { 5 } else { 6 });
        b.close(s, 6, "Trousers");
        let s = b.i.len();
        b.boxed(Vec3::new(0.06, 0., -0.05), Vec3::new(0.14, 0.08, 0.15), 4);
        b.boxed(Vec3::new(-0.14, 0., -0.05), Vec3::new(-0.06, 0.08, 0.15), 7);
        b.close(s, 7, "Shoes");
        let s = b.i.len();
        garment(&mut b);
        b.close(s, 4, "Coat");
        let rig = SkinnedAsset {
            name: "gait_panel_test".into(),
            bones,
            vertices: b.v,
            indices: b.i,
            clips: vec![],
        };
        (rig, b.ranges)
    }

    /// One flat panel 1.2 m wide and 0.7 m tall at depth `z`: two stretched triangles far
    /// larger than the broad-phase cell.
    fn panel(z: f32) -> [Vec3; 4] {
        [
            Vec3::new(-0.6, 0.45, z),
            Vec3::new(0.6, 0.45, z),
            Vec3::new(0.6, 1.15, z),
            Vec3::new(-0.6, 1.15, z),
        ]
    }

    #[test]
    fn gait_audit_covers_oversized_stretched_triangles_in_bind_and_animated_poses() {
        let req = coat_request(Some(0.7));
        let (rig, ranges) = rig_with(&|b| b.quad(panel(0.1), 1));
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert_eq!(g.coverage.garment_triangles, 2);
        assert_eq!(g.coverage.rest, RestCheck::default(), "{:?}", g.warnings);
        let (frames, cut) = walk(&rig, &g, &req);
        assert!(!cut, "an oversized triangle must not cut the test short");
        let j = judge("Mara", &frames, &req, STEP);
        let found = codes(&j, "garment_leg_crossing");
        assert_eq!(found.len(), 1, "{:#?}", j.findings);
        assert_eq!(found[0].side, Some("left"));
        assert!((0.49..=0.55).contains(&found[0].start), "{:?}", found[0]);
        // A panel through the trouser fronts at rest is a rest crossing, never a silent drop.
        let (rig, ranges) = rig_with(&|b| b.quad(panel(0.03), 1));
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert!(g.coverage.rest.leg_vertices_crossing > 0, "{:?}", g.coverage.rest);
        assert!(
            (0.01..=0.04).contains(&g.coverage.rest.peak_depth_m),
            "{:?}",
            g.coverage.rest
        );
    }

    #[test]
    fn gait_audit_keeps_a_leg_between_two_shells_and_flags_one_outside_both() {
        let req = coat_request(Some(0.7));
        let shells = |inner: f32, outer: f32| {
            rig_with(&move |b: &mut Builder| {
                b.quad(panel(inner), 1);
                b.quad(panel(outer), 1);
            })
        };
        // The lining at 0.03 m is crossed by the trouser front; the shell at 0.1 m covers it.
        let (rig, ranges) = shells(0.03, 0.1);
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert_eq!(g.coverage.rest, RestCheck::default(), "{:?}", g.warnings);
        // Both layers inside the trouser front: genuinely outside every covering layer.
        let (rig, ranges) = shells(0.02, 0.035);
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert!(g.coverage.rest.leg_vertices_crossing > 0, "{:?}", g.coverage.rest);
        assert!(g.coverage.rest.peak_depth_m < 0.03, "{:?}", g.coverage.rest);
    }

    #[test]
    fn gait_audit_ignores_projections_onto_distant_unrelated_faces_when_idle() {
        // A garment tube around the right leg only: the inner left trouser faces its inner side
        // 6 cm away, inside search_depth, but the left leg never passes through it.
        let req = coat_request(Some(0.7));
        let (rig, ranges) = rig_with(&|b| {
            b.tube(-0.1, 0.08, 0.08, 0.95, 0.3, 8, &|y| if y > 0.5 { 5 } else { 6 })
        });
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert!(g.coverage.checks.contains(&"garment_leg_crossing"));
        assert_eq!(g.coverage.rest, RestCheck::default(), "{:?}", g.warnings);
        let idle = vec![Mat4::IDENTITY; rig.bones.len()];
        let mut budget = req.max_pair_tests;
        let frames: Vec<Frame> = (0..12)
            .map(|f| {
                g.sample(&rig, &idle, Mat4::IDENTITY, f as f32 * STEP, 0., &req, &mut budget)
                    .0
            })
            .collect();
        let j = judge("Mara", &frames, &req, STEP);
        assert!(
            codes(&j, "garment_leg_crossing").is_empty(),
            "{:#?}",
            j.findings
        );
    }

    #[test]
    fn gait_audit_surface_intersection_is_proper_and_ignores_seams_and_coplanar_contacts() {
        let flat = [
            Vec3::new(-1., 0., -1.),
            Vec3::new(1., 0., -1.),
            Vec3::new(0., 0., 1.),
        ];
        let pierce = [
            Vec3::new(0., -0.5, 0.),
            Vec3::new(0.2, 0.5, 0.),
            Vec3::new(-0.2, 0.5, 0.),
        ];
        let x = surface_intersection(flat, pierce).expect("a piercing triangle intersects");
        assert!(x.y.abs() < 1e-5 && x.x.abs() < 0.2, "{x}");
        // Shares the edge flat[0]-flat[1] (a seam): touching only.
        let seam = [flat[0], flat[1], Vec3::new(0., 0.5, -1.)];
        assert_eq!(surface_intersection(flat, seam), None);
        // One vertex resting on the plane.
        let touch = [
            Vec3::new(0., 0., 0.),
            Vec3::new(0.2, 0.5, 0.),
            Vec3::new(-0.2, 0.5, 0.),
        ];
        assert_eq!(surface_intersection(flat, touch), None);
        // Coplanar overlap is not a proper intersection.
        let coplanar = flat.map(|p| p * 0.5 + Vec3::new(0.1, 0., 0.));
        assert_eq!(surface_intersection(flat, coplanar), None);
        // Far apart.
        let far = pierce.map(|p| p + Vec3::new(5., 0., 0.));
        assert_eq!(surface_intersection(flat, far), None);
    }

    #[test]
    fn gait_audit_reports_surface_evidence_rest_versus_animated_and_projection_only() {
        let req = coat_request(Some(0.7));
        let (rig, ranges) = rig(0.15);
        let mut g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        let (frames, _) = walk(&rig, &g, &req);
        let gc = g.coverage.garment_check.as_mut().expect("garment check ran");
        summarize(gc, &frames);
        assert_eq!((gc.samples_tested, gc.samples_untested), (25, 0), "{gc:?}");
        let s = &gc.surface;
        assert_eq!(s.evidence, "proper_triangle_triangle_intersection");
        assert!(s.leg_triangles > 0 && s.garment_triangles > 0, "{s:?}");
        assert!(s.rest_complete && s.rest_pairs == 0, "{s:?}");
        assert!(s.samples_with_new_pairs > 0 && s.peak_new_pairs > 0, "{s:?}");
        assert_eq!(s.samples_tested, 25);
        assert!(!s.intervals.is_empty() && !s.intervals_truncated, "{s:?}");
        let first = &s.intervals[0];
        assert!((0.49..=0.55).contains(&first.start), "{first:?}");
        assert!(first.sides[0] > 0 && first.sides[1] == 0, "{first:?}");
        assert!(first.peak_point.iter().all(|v| v.is_finite()));
        assert!(s.peak_time.is_some_and(|t| t >= 0.49));
        // A panel through the trouser fronts intersects already at rest.
        let (rig2, ranges2) = rig_with(&|b| b.quad(panel(0.03), 1));
        let g2 = GaitRig::prepare(&rig2, Some(&ranges2), &req, 1., "Mara", "test.glb").unwrap();
        let s2 = &g2.coverage.garment_check.as_ref().unwrap().surface;
        assert!(s2.rest_pairs > 0 && s2.rest_point.is_some(), "{s2:?}");
        // Unrelated face: projections are counted, never reported, and no surfaces intersect.
        let (rig3, ranges3) = rig_with(&|b| {
            b.tube(-0.1, 0.08, 0.08, 0.95, 0.3, 8, &|y| if y > 0.5 { 5 } else { 6 })
        });
        let mut g3 =
            GaitRig::prepare(&rig3, Some(&ranges3), &req, 1., "Mara", "test.glb").unwrap();
        let idle = vec![Mat4::IDENTITY; rig3.bones.len()];
        let mut budget = req.max_pair_tests;
        let frames: Vec<Frame> = (0..12)
            .map(|f| {
                g3.sample(&rig3, &idle, Mat4::IDENTITY, f as f32 * STEP, 0., &req, &mut budget)
                    .0
            })
            .collect();
        let gc3 = g3.coverage.garment_check.as_mut().unwrap();
        summarize(gc3, &frames);
        assert!(gc3.projection_only.rest_vertices > 0, "{gc3:?}");
        assert_eq!(gc3.projection_only.samples, 12, "{gc3:?}");
        assert_eq!(gc3.surface.rest_pairs + gc3.surface.samples_with_new_pairs, 0, "{gc3:?}");
    }

    #[test]
    fn gait_audit_untested_samples_name_their_budget_and_report_no_crossings() {
        let (rig, ranges) = rig(0.15);
        let mut req = coat_request(Some(0.7));
        req.max_pair_tests = 1000;
        req.max_surface_tests = 1000;
        let mut g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        let (frames, cut) = walk(&rig, &g, &req);
        assert!(cut);
        assert!(frames
            .iter()
            .filter(|f| f.garment_cut.is_some())
            .all(|f| f.garment.iter().all(|h| h.is_none())));
        let gc = g.coverage.garment_check.as_mut().unwrap();
        summarize(gc, &frames);
        assert!(gc.samples_untested > 0 && gc.first_untested_time.is_some(), "{gc:?}");
        assert_eq!(gc.untested_reasons, vec!["max_pair_tests"]);
        assert!(gc.surface.samples_untested > 0, "{:?}", gc.surface);
        assert!(frames.iter().any(|f| f.surface_cut == Some("max_surface_tests")));
    }

    #[test]
    fn gait_audit_validates_options_and_warns_on_unknown_materials() {
        assert!(GaitAuditRequest::default().validate().is_ok());
        let bad = [
            GaitAuditRequest {
                step: 0.,
                ..Default::default()
            },
            GaitAuditRequest {
                min_depth: 0.2,
                search_depth: 0.1,
                ..Default::default()
            },
            GaitAuditRequest {
                below_hip: Some(0.),
                ..Default::default()
            },
            GaitAuditRequest {
                max_pair_tests: 10,
                ..Default::default()
            },
            GaitAuditRequest {
                garment: vec![MaterialRef::Index(4)],
                legs: vec![MaterialRef::Index(4)],
                ..Default::default()
            },
        ];
        for r in bad {
            assert!(r.validate().is_err(), "{r:?}");
        }
        let parsed: Result<GaitAuditRequest, _> =
            serde_json::from_value(serde_json::json!({"garment":[4,"Coat"],"legs":[6]}));
        assert_eq!(
            parsed.unwrap().garment,
            vec![MaterialRef::Index(4), MaterialRef::Name("Coat".into())]
        );
        assert!(
            serde_json::from_value::<GaitAuditRequest>(serde_json::json!({"phase":1})).is_err()
        );
        let (rig, ranges) = rig(0.15);
        let req = GaitAuditRequest {
            garment: vec![MaterialRef::Name("Cape".into())],
            ..Default::default()
        };
        let g = GaitRig::prepare(&rig, Some(&ranges), &req, 1., "Mara", "test.glb").unwrap();
        assert!(
            g.warnings.iter().any(|w| w.contains("'Cape'")),
            "{:?}",
            g.warnings
        );
        assert!(!g.coverage.checks.contains(&"garment_leg_crossing"));
    }

    #[test]
    fn gait_audit_reads_a_real_bundled_glb_scene_without_mutating_it() {
        use luro_core::{
            ActorKey, ActorTrack, CinematicTrack, EntityBlueprint, MeshComponent, SceneMode,
        };
        let key = |time: f32, z: f32| ActorKey {
            time,
            position: [0., 0.85, z],
            yaw: 0.,
            clip: "Idle".into(),
            speed: 1.,
            ease: false,
        };
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut mara = EntityBlueprint::new("MaraA");
        mara.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(mara);
        let mut t = CinematicTrack::preset_boss_reveal();
        t.keyframes.truncate(2);
        t.keyframes[0].time = 0.;
        t.keyframes[1].time = 2.;
        t.cuts.clear();
        t.effects.clear();
        t.actors = vec![ActorTrack {
            target: "MaraA".into(),
            keys: vec![key(0., 0.), key(2., 1.6)],
        }];
        doc.cinematic_track = Some(t);
        let before = serde_json::to_string(&doc).unwrap();
        let req = GaitAuditRequest {
            garment: vec![MaterialRef::Name("mara0".into())],
            ..Default::default()
        };
        let report = audit(&doc, &req).unwrap();
        assert_eq!(
            serde_json::to_string(&doc).unwrap(),
            before,
            "the audit must not mutate the scene"
        );
        assert_eq!(
            report.coverage.actors_audited.len(),
            1,
            "{:?}",
            report.coverage
        );
        let a = &report.coverage.actors_audited[0];
        assert_eq!(a.samples, 49);
        assert!(!a.garment_materials.is_empty());
        assert!(a.checks.contains(&"stance_drift"), "{:?}", a.checks);
        assert!(a.phase_samples.get("locomotion").is_some_and(|&n| n > 0));
        assert_eq!(report.summary.findings_total, report.findings.len());
        assert!(audit(
            &doc,
            &GaitAuditRequest {
                actors: vec!["Nobody".into()],
                ..Default::default()
            }
        )
        .is_err());
    }
}
