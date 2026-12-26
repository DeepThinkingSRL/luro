//! Opt-in, read-only coplanar overlap audit of real GLB meshes (z-fighting risk).
//!
//! For every distinct GLB mesh URI used by scene entities (bundled `builtin://` GLBs and
//! project models under `assets/models/`, read through the same approved asset paths as the
//! renderer), triangles are taken in bind/rest space and paired across *distinct* materials
//! of the same mesh. A pair is a risk only when both planes are near-parallel, every vertex
//! of each triangle lies within a small gap of the other's plane, and the triangles,
//! projected onto one plane and clipped against each other, overlap by a positive area.
//! Shared vertices or edges alone never count. Work is bounded (bytes, assets, triangles,
//! grid entries, broadphase candidate visits, pair tests, findings) and anything skipped is
//! reported as partial coverage. Each broadphase grid cell is swept per material along its
//! widest axis, so only cross-material neighbours whose bounds lie within the plane tolerance
//! plus half the median triangle size reach the pair test, each pair once.
//! Nothing is written and no buffer outside the GLB binary chunk is read.
use glam::{Mat4, Vec2, Vec3};
use luro_core::SceneDocument;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};

/// Work limits. Everything beyond them is skipped and listed in the partial coverage.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Limits {
    /// Largest GLB read, in bytes.
    pub max_glb_bytes: u64,
    /// Distinct GLB assets audited per scene.
    pub max_assets: usize,
    /// Triangles audited per asset.
    pub max_triangles_per_asset: usize,
    /// Triangles audited over the whole scene.
    pub max_scene_triangles: usize,
    /// Broadphase grid cells one triangle may occupy.
    pub max_cells_per_triangle: usize,
    /// Broadphase grid entries per asset.
    pub max_cell_entries: usize,
    /// Narrowphase triangle pair tests per asset. Broadphase candidate visits are capped at
    /// 16 per allowed pair test plus one per grid entry.
    pub max_pair_tests: usize,
    /// Findings listed per scene.
    pub max_findings: usize,
    /// Example locations listed per finding.
    pub max_locations: usize,
    /// Largest angle between the two face normals, in degrees.
    pub max_angle_deg: f32,
    /// Largest vertex distance to the other plane, as a fraction of the asset's bounding diagonal.
    pub plane_gap_ratio: f32,
    /// Smallest clipped overlap, as a fraction of the smaller triangle's area.
    pub min_overlap_fraction: f32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_glb_bytes: 128 << 20,
            max_assets: 64,
            max_triangles_per_asset: 400_000,
            max_scene_triangles: 1_000_000,
            max_cells_per_triangle: 4096,
            max_cell_entries: 4_000_000,
            max_pair_tests: 4_000_000,
            max_findings: 32,
            max_locations: 4,
            max_angle_deg: 2.0,
            plane_gap_ratio: 5e-4,
            min_overlap_fraction: 0.01,
        }
    }
}

const MAX_NODE_VISITS: usize = 65_536;
const MAX_NODE_DEPTH: usize = 64;
const MAX_COORDINATE: f32 = 1e6;
const MAX_MERGED_CLUSTERS: usize = 256;

/// Limitations reported with every audit.
pub const LIMITATIONS: &str = "Advisory static check of GLB triangles in bind/rest space: node transforms are applied to static meshes and skinned meshes use their bind-space vertices; animation, morphs and the entity transform are not applied. Only binary GLBs with embedded buffers are read: bundled builtin:// GLBs and project models under assets/models/ resolved inside the project without symlinks or escapes. External or data-URI buffers, sparse or quantized positions and non-triangle primitives are skipped. Faces are compared within one mesh asset only (not between different entities or assets) and only across distinct materials; opposite-facing faces count only when one material is double-sided. The overlap area sums clipped triangle pairs in asset units (square metres for glTF) and can overcount where one material overlaps itself. Camera near plane and distance, which also decide whether flicker is visible, are not evaluated. Work is capped; see coverage.partial.";

/// One triangle with its glTF material index (`None` for the default material).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tri {
    pub p: [Vec3; 3],
    pub material: Option<usize>,
}

/// A glTF material as reported in findings.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MaterialInfo {
    pub index: Option<usize>,
    pub name: Option<String>,
    pub double_sided: bool,
}

/// Triangles and materials read from one GLB, plus what was skipped while reading.
#[derive(Debug, Clone, Default)]
pub struct LoadedMesh {
    pub triangles: Vec<Tri>,
    pub materials: BTreeMap<Option<usize>, MaterialInfo>,
    pub partial: Vec<String>,
}

impl LoadedMesh {
    fn note(&mut self, why: &str) {
        if !self.partial.iter().any(|p| p == why) {
            self.partial.push(why.to_owned());
        }
    }
}

/// One connected overlap region of a material pair, in asset space.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Location {
    pub center: [f32; 3],
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub normal: [f32; 3],
    pub overlap_area: f32,
    pub triangle_pairs: usize,
}

/// All coplanar overlaps of one material pair of one mesh.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PairOverlap {
    pub materials: [Option<usize>; 2],
    pub overlap_area: f32,
    pub triangle_pairs: usize,
    pub regions: usize,
    pub max_plane_gap: f32,
    pub max_angle_deg: f32,
    pub facing: &'static str,
    pub locations: Vec<Location>,
}

/// Result of [`audit_triangles`].
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MeshAudit {
    pub overlaps: Vec<PairOverlap>,
    pub triangles: usize,
    pub degenerate: usize,
    pub pair_tests: usize,
    pub plane_gap_tolerance: f32,
    pub partial: Vec<String>,
}

/// One advisory finding of [`audit_scene`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub mesh_uri: String,
    pub entities: Vec<String>,
    pub materials: [MaterialInfo; 2],
    pub overlap_area: f32,
    pub triangle_pairs: usize,
    pub regions: usize,
    pub max_plane_gap: f32,
    pub max_angle_deg: f32,
    pub plane_gap_tolerance: f32,
    pub facing: &'static str,
    pub location_space: &'static str,
    pub locations: Vec<Location>,
    pub reason: String,
    pub suggestion: String,
}

/// A GLB that was not audited, with the reason.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skipped {
    pub mesh_uri: String,
    pub entities: Vec<String>,
    pub reason: String,
}

/// What the audit covered. `complete` is false when anything was skipped or capped.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Coverage {
    pub complete: bool,
    pub assets_audited: usize,
    pub assets_skipped: Vec<Skipped>,
    pub not_glb: Vec<String>,
    pub triangles: usize,
    pub degenerate_triangles: usize,
    pub pair_tests: usize,
    pub findings_total: usize,
    pub partial: Vec<String>,
}

/// The `meta.surface_audit` report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SurfaceReport {
    pub findings: Vec<Finding>,
    pub coverage: Coverage,
    pub thresholds: Limits,
    pub limitations: &'static str,
}

/// Audit every distinct GLB used by the scene's entities with the default limits.
pub fn audit_scene(doc: &SceneDocument) -> SurfaceReport {
    audit_scene_with(doc, &Limits::default())
}

fn push_note(list: &mut Vec<String>, why: String) {
    if !list.contains(&why) {
        list.push(why);
    }
}

#[derive(Debug, Clone, Copy)]
struct Prep {
    index: u32,
    p: [Vec3; 3],
    n: Vec3,
    area: f32,
    lo: Vec3,
    hi: Vec3,
    material: Option<usize>,
}

fn prepare(index: usize, t: &Tri) -> Option<Prep> {
    if !t
        .p
        .iter()
        .all(|v| v.is_finite() && v.abs().max_element() <= MAX_COORDINATE)
    {
        return None;
    }
    let (e0, e1, e2) = (t.p[1] - t.p[0], t.p[2] - t.p[1], t.p[0] - t.p[2]);
    let c = e0.cross(-e2);
    let len = c.length();
    let longest = e0
        .length_squared()
        .max(e1.length_squared())
        .max(e2.length_squared());
    if !(len > 1e-6 * longest) || len < 1e-14 {
        return None;
    }
    let lo = t.p[0].min(t.p[1]).min(t.p[2]);
    let hi = t.p[0].max(t.p[1]).max(t.p[2]);
    Some(Prep {
        index: index as u32,
        p: t.p,
        n: c / len,
        area: 0.5 * len,
        lo,
        hi,
        material: t.material,
    })
}

#[derive(Debug, Clone, Copy)]
struct Contribution {
    a: u32,
    b: u32,
    area: f32,
    centroid: Vec3,
    lo: Vec3,
    hi: Vec3,
    normal: Vec3,
    gap: f32,
    angle: f32,
    opposite: bool,
    small: f32,
}

fn ccw(p: [Vec2; 3]) -> Vec<Vec2> {
    let mut v = p.to_vec();
    if (p[1] - p[0]).perp_dot(p[2] - p[0]) < 0. {
        v.reverse();
    }
    v
}

/// Sutherland-Hodgman step keeping the left side of the directed edge `e0 -> e1`.
fn clip_half(poly: &[Vec2], e0: Vec2, e1: Vec2) -> Vec<Vec2> {
    let side = |p: Vec2| (e1 - e0).perp_dot(p - e0);
    let mut out = Vec::with_capacity(poly.len() + 1);
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (sp, sq) = (side(p), side(q));
        if sp >= 0. {
            out.push(p);
        }
        if (sp >= 0.) != (sq >= 0.) {
            out.push(p + (q - p) * (sp / (sp - sq)));
        }
    }
    out
}

fn area_centroid(poly: &[Vec2]) -> (f32, Vec2) {
    let (mut a, mut c) = (0f32, Vec2::ZERO);
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let w = p.perp_dot(q);
        a += w;
        c += (p + q) * w;
    }
    let mean = poly.iter().copied().sum::<Vec2>() / poly.len().max(1) as f32;
    if a.abs() < 1e-30 {
        return (0., mean);
    }
    (0.5 * a.abs(), c / (3. * a))
}

/// Near-parallel planes, every vertex within `tol` of the other plane and a positive clipped overlap.
fn narrow(
    a: &Prep,
    b: &Prep,
    tol: f32,
    cos_max: f32,
    double_sided: &dyn Fn(Option<usize>) -> bool,
) -> Option<Contribution> {
    if (a.lo - tol).cmpgt(b.hi).any() || (b.lo - tol).cmpgt(a.hi).any() {
        return None;
    }
    let d = a.n.dot(b.n);
    if d.abs() < cos_max {
        return None;
    }
    let opposite = d < 0.;
    if opposite && !(double_sided(a.material) || double_sided(b.material)) {
        return None;
    }
    let gap_to = |plane: &Prep, other: &Prep| {
        other
            .p
            .iter()
            .map(|v| (*v - plane.p[0]).dot(plane.n).abs())
            .fold(0f32, f32::max)
    };
    let gap = gap_to(a, b).max(gap_to(b, a));
    if !(gap <= tol) {
        return None;
    }
    let u = a.n.any_orthonormal_vector();
    let v = a.n.cross(u);
    let o = a.p[0];
    let flat = |p: Vec3| Vec2::new((p - o).dot(u), (p - o).dot(v));
    let edges = ccw(a.p.map(flat));
    let mut poly = ccw(b.p.map(flat));
    for k in 0..3 {
        poly = clip_half(&poly, edges[k], edges[(k + 1) % 3]);
        if poly.len() < 3 {
            return None;
        }
    }
    let (area, c) = area_centroid(&poly);
    let small = a.area.min(b.area);
    if !(area > 1e-4 * small) {
        return None;
    }
    let lift = |q: Vec2| o + u * q.x + v * q.y;
    let first = lift(poly[0]);
    let (lo, hi) = poly
        .iter()
        .map(|q| lift(*q))
        .fold((first, first), |(l, h), p| (l.min(p), h.max(p)));
    Some(Contribution {
        a: a.index,
        b: b.index,
        area,
        centroid: lift(c),
        lo,
        hi,
        normal: a.n,
        gap,
        angle: d.abs().min(1.).acos().to_degrees(),
        opposite,
        small,
    })
}

#[derive(Debug, Clone, Copy)]
struct Region {
    area: f32,
    weighted: Vec3,
    lo: Vec3,
    hi: Vec3,
    normal: Vec3,
    reference: Vec3,
    pairs: usize,
    small: f32,
}

impl Region {
    fn new(c: &Contribution) -> Self {
        Self {
            area: 0.,
            weighted: Vec3::ZERO,
            lo: c.lo,
            hi: c.hi,
            normal: Vec3::ZERO,
            reference: c.normal,
            pairs: 0,
            small: 0.,
        }
    }

    fn add(&mut self, c: &Contribution) {
        self.area += c.area;
        self.weighted += c.centroid * c.area;
        self.lo = self.lo.min(c.lo);
        self.hi = self.hi.max(c.hi);
        let n = if c.normal.dot(self.reference) < 0. {
            -c.normal
        } else {
            c.normal
        };
        self.normal += n * c.area;
        self.pairs += 1;
        self.small = self.small.max(c.small);
    }

    fn absorb(&mut self, r: &Region) {
        self.area += r.area;
        self.weighted += r.weighted;
        self.lo = self.lo.min(r.lo);
        self.hi = self.hi.max(r.hi);
        self.normal += if r.normal.dot(self.reference) < 0. {
            -r.normal
        } else {
            r.normal
        };
        self.pairs += r.pairs;
        self.small = self.small.max(r.small);
    }

    fn touches(&self, r: &Region, tol: f32) -> bool {
        (self.lo - tol).cmple(r.hi).all() && (r.lo - tol).cmple(self.hi).all()
    }

    fn center(&self) -> Vec3 {
        self.weighted / self.area.max(f32::MIN_POSITIVE)
    }
}

fn find(parent: &mut [usize], mut x: usize) -> usize {
    while parent[x] != x {
        parent[x] = parent[parent[x]];
        x = parent[x];
    }
    x
}

/// Groups the overlaps of one material pair into connected regions (shared triangles, then
/// touching bounds) and keeps regions above the minimum overlap fraction.
fn summarize(
    key: (Option<usize>, Option<usize>),
    cs: &[Contribution],
    tol: f32,
    limits: &Limits,
    partial: &mut Vec<String>,
) -> Option<PairOverlap> {
    let mut parent: Vec<usize> = (0..cs.len()).collect();
    let mut owner: HashMap<u32, usize> = HashMap::new();
    for (k, c) in cs.iter().enumerate() {
        for t in [c.a, c.b] {
            match owner.get(&t) {
                Some(&o) => {
                    let (r1, r2) = (find(&mut parent, o), find(&mut parent, k));
                    if r1 != r2 {
                        parent[r1.max(r2)] = r1.min(r2);
                    }
                }
                None => {
                    owner.insert(t, k);
                }
            }
        }
    }
    let mut regions: Vec<Region> = Vec::new();
    let mut slot: HashMap<usize, usize> = HashMap::new();
    for (k, c) in cs.iter().enumerate() {
        let root = find(&mut parent, k);
        let s = *slot.entry(root).or_insert_with(|| {
            regions.push(Region::new(c));
            regions.len() - 1
        });
        regions[s].add(c);
    }
    if regions.len() <= MAX_MERGED_CLUSTERS {
        let mut merged = true;
        while merged {
            merged = false;
            'scan: for i in 0..regions.len() {
                for j in i + 1..regions.len() {
                    if regions[i].touches(&regions[j], tol) {
                        let r = regions.remove(j);
                        regions[i].absorb(&r);
                        merged = true;
                        break 'scan;
                    }
                }
            }
        }
    } else {
        push_note(
            partial,
            format!(
                "{} overlap regions of one material pair were not merged by proximity",
                regions.len()
            ),
        );
    }
    regions.retain(|r| r.area >= limits.min_overlap_fraction * r.small);
    if regions.is_empty() {
        return None;
    }
    regions.sort_by(|a, b| {
        let (ca, cb) = (a.center(), b.center());
        b.area
            .total_cmp(&a.area)
            .then(ca.x.total_cmp(&cb.x))
            .then(ca.y.total_cmp(&cb.y))
            .then(ca.z.total_cmp(&cb.z))
    });
    let opposite = cs.iter().filter(|c| c.opposite).count();
    Some(PairOverlap {
        materials: [key.0, key.1],
        overlap_area: regions.iter().map(|r| r.area).sum(),
        triangle_pairs: regions.iter().map(|r| r.pairs).sum(),
        regions: regions.len(),
        max_plane_gap: cs.iter().map(|c| c.gap).fold(0., f32::max),
        max_angle_deg: cs.iter().map(|c| c.angle).fold(0., f32::max),
        facing: if opposite == 0 {
            "same"
        } else if opposite == cs.len() {
            "opposite"
        } else {
            "mixed"
        },
        locations: regions
            .iter()
            .take(limits.max_locations)
            .map(|r| Location {
                center: r.center().to_array(),
                min: r.lo.to_array(),
                max: r.hi.to_array(),
                normal: r.normal.normalize_or_zero().to_array(),
                overlap_area: r.area,
                triangle_pairs: r.pairs,
            })
            .collect(),
    })
}

/// Candidate visits allowed per allowed narrowphase pair test (plus one per grid entry).
const VISITS_PER_PAIR_TEST: u64 = 16;

/// Bounded broadphase work: every candidate looked at costs one visit.
struct Work {
    visits: u64,
    budget: u64,
    exhausted: bool,
}

impl Work {
    fn charge(&mut self, n: u64) -> bool {
        self.visits = self.visits.saturating_add(n);
        if self.visits > self.budget {
            self.exhausted = true;
        }
        !self.exhausted
    }
}

/// `(material, lower bound on the sweep axis, triangle)` of one grid entry.
type Entry = (Option<usize>, f32, u32);

/// One broadphase cell. Its triangles are split by material and swept along the axis where
/// their centres spread most, so a candidate visit is always a cross-material neighbour along
/// that axis; triangles of one material are never compared with each other.
struct Cell<'a> {
    key: [i32; 3],
    prep: &'a [Prep],
    ranges: &'a [Option<([i32; 3], [i32; 3])>],
    margin: f32,
}

impl Cell<'_> {
    /// Emits each cross-material pair whose bounds are within `margin` exactly once over the
    /// grid (in the first cell both occupy). Returns false when work or pair tests ran out.
    fn sweep(
        &self,
        list: &[u32],
        work: &mut Work,
        items: &mut Vec<Entry>,
        emit: &mut dyn FnMut(u32, u32) -> bool,
    ) -> bool {
        if list.len() < 2 {
            return true;
        }
        let first = self.prep[list[0] as usize].material;
        if list
            .iter()
            .all(|&k| self.prep[k as usize].material == first)
        {
            return work.charge(list.len() as u64);
        }
        if !work.charge(list.len() as u64) {
            return false;
        }
        let centre = |k: u32| {
            let p = &self.prep[k as usize];
            (p.lo + p.hi) * 0.5
        };
        let mean = list.iter().map(|&k| centre(k)).sum::<Vec3>() / list.len() as f32;
        let spread = list
            .iter()
            .map(|&k| {
                let d = centre(k) - mean;
                d * d
            })
            .sum::<Vec3>();
        let axis = if spread.x >= spread.y && spread.x >= spread.z {
            0
        } else if spread.y >= spread.z {
            1
        } else {
            2
        };
        items.clear();
        items.extend(list.iter().map(|&k| {
            let p = &self.prep[k as usize];
            (p.material, p.lo[axis], k)
        }));
        items.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut runs = Vec::new();
        let mut start = 0;
        for k in 1..=items.len() {
            if k == items.len() || items[k].0 != items[start].0 {
                runs.push(start..k);
                start = k;
            }
        }
        for x in 0..runs.len() {
            for y in x + 1..runs.len() {
                let (a, b) = (&items[runs[x].clone()], &items[runs[y].clone()]);
                if !self.scan(a, b, axis, false, work, emit)
                    || !self.scan(b, a, axis, true, work, emit)
                {
                    return false;
                }
            }
        }
        true
    }

    /// For every `from` triangle, visits the `into` triangles starting at or after it along
    /// `axis` (strictly after when `strict`, so ties are seen once) until they start beyond
    /// its upper bound plus the margin.
    fn scan(
        &self,
        from: &[Entry],
        into: &[Entry],
        axis: usize,
        strict: bool,
        work: &mut Work,
        emit: &mut dyn FnMut(u32, u32) -> bool,
    ) -> bool {
        for &(_, lo, i) in from {
            let p = &self.prep[i as usize];
            let reach = p.hi[axis] + self.margin;
            let begin = into.partition_point(|e| if strict { e.1 <= lo } else { e.1 < lo });
            for &(_, other, j) in &into[begin..] {
                if !work.charge(1) {
                    return false;
                }
                if other > reach {
                    break;
                }
                let q = &self.prep[j as usize];
                if (p.lo - self.margin).cmpgt(q.hi).any() || (q.lo - self.margin).cmpgt(p.hi).any()
                {
                    continue;
                }
                let (Some((ai, _)), Some((aj, _))) =
                    (self.ranges[i as usize], self.ranges[j as usize])
                else {
                    continue;
                };
                if [0, 1, 2].map(|d| ai[d].max(aj[d])) != self.key {
                    continue;
                }
                if !emit(i.min(j), i.max(j)) {
                    return false;
                }
            }
        }
        true
    }
}

/// Coplanar overlaps between distinct materials of one triangle set, in its own space.
/// Deterministic for the same input; every cap that cuts work is listed in `partial`.
pub fn audit_triangles(
    tris: &[Tri],
    double_sided: &dyn Fn(Option<usize>) -> bool,
    limits: &Limits,
) -> MeshAudit {
    let mut out = MeshAudit::default();
    let take = tris.len().min(limits.max_triangles_per_asset);
    if take < tris.len() {
        push_note(
            &mut out.partial,
            format!("triangle cap: {take} of {} triangles audited", tris.len()),
        );
    }
    out.triangles = take;
    let mut prep = Vec::with_capacity(take);
    for (i, t) in tris[..take].iter().enumerate() {
        match prepare(i, t) {
            Some(p) => prep.push(p),
            None => out.degenerate += 1,
        }
    }
    let Some(first) = prep.first() else {
        return out;
    };
    let (lo, hi) = prep
        .iter()
        .fold((first.lo, first.hi), |(a, b), p| (a.min(p.lo), b.max(p.hi)));
    let diag = (hi - lo).length();
    let tol = (limits.plane_gap_ratio * diag).max(1e-7);
    out.plane_gap_tolerance = tol;
    let cos_max = limits.max_angle_deg.clamp(0., 90.).to_radians().cos();
    let extent = prep
        .iter()
        .map(|p| (p.hi - p.lo).max_element())
        .sum::<f32>()
        / prep.len() as f32;
    // Candidates must have bounds within `margin`: the plane tolerance plus half the median
    // triangle size keeps near neighbours as candidates while dense disjoint patches of other
    // materials are not paired. Grid ranges use the same margin, so no such pair is missed.
    let mut sizes: Vec<f32> = prep.iter().map(|p| (p.hi - p.lo).max_element()).collect();
    let mid = sizes.len() / 2;
    let median = *sizes.select_nth_unstable_by(mid, f32::total_cmp).1;
    let margin = tol + 0.5 * median;
    let cell = (2. * extent).max(diag * 1e-6).max(1e-9);
    let cell_of = |v: Vec3| {
        let c = ((v - lo) / cell)
            .floor()
            .clamp(Vec3::splat(-1.), Vec3::splat(4e6));
        [c.x as i32, c.y as i32, c.z as i32]
    };
    let mut grid: HashMap<(i32, i32, i32), Vec<u32>> = HashMap::new();
    let mut ranges: Vec<Option<([i32; 3], [i32; 3])>> = Vec::with_capacity(prep.len());
    let (mut entries, mut wide, mut over) = (0u64, 0usize, 0usize);
    for (k, p) in prep.iter().enumerate() {
        let (a, b) = (cell_of(p.lo - margin), cell_of(p.hi + margin));
        let count: u64 = (0..3)
            .map(|d| (b[d] as i64 - a[d] as i64 + 1).max(0) as u64)
            .product();
        if count > limits.max_cells_per_triangle as u64 {
            wide += 1;
            ranges.push(None);
            continue;
        }
        if entries + count > limits.max_cell_entries as u64 {
            over += 1;
            ranges.push(None);
            continue;
        }
        entries += count;
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    grid.entry((x, y, z)).or_default().push(k as u32);
                }
            }
        }
        ranges.push(Some((a, b)));
    }
    if wide > 0 {
        push_note(
            &mut out.partial,
            format!(
                "grid: {wide} triangles spanning more than {} broadphase cells were not compared",
                limits.max_cells_per_triangle
            ),
        );
    }
    if over > 0 {
        push_note(
            &mut out.partial,
            format!("grid entry cap: {over} triangles were not compared"),
        );
    }
    let mut groups: BTreeMap<(Option<usize>, Option<usize>), Vec<Contribution>> = BTreeMap::new();
    let mut capped = false;
    let mut emit = |i: u32, j: u32| -> bool {
        if out.pair_tests >= limits.max_pair_tests {
            capped = true;
            return false;
        }
        out.pair_tests += 1;
        let (p, q) = (&prep[i as usize], &prep[j as usize]);
        if let Some(c) = narrow(p, q, tol, cos_max, double_sided) {
            let key = if p.material <= q.material {
                (p.material, q.material)
            } else {
                (q.material, p.material)
            };
            groups.entry(key).or_default().push(c);
        }
        true
    };
    let mut keys: Vec<(i32, i32, i32)> = grid.keys().copied().collect();
    keys.sort_unstable();
    let mut work = Work {
        visits: 0,
        budget: (limits.max_pair_tests as u64)
            .saturating_mul(VISITS_PER_PAIR_TEST)
            .saturating_add(entries),
        exhausted: false,
    };
    let mut items = Vec::new();
    for key in keys {
        let sweep = Cell {
            key: [key.0, key.1, key.2],
            prep: &prep,
            ranges: &ranges,
            margin,
        };
        if !sweep.sweep(&grid[&key], &mut work, &mut items, &mut emit) {
            break;
        }
    }
    if capped {
        push_note(
            &mut out.partial,
            format!(
                "pair test cap: stopped after {} triangle pair tests",
                out.pair_tests
            ),
        );
    }
    if work.exhausted {
        push_note(
            &mut out.partial,
            format!(
                "broadphase work cap: stopped after {} candidate visits; remaining grid cells were not compared",
                work.budget
            ),
        );
    }
    for (key, cs) in groups {
        if let Some(o) = summarize(key, &cs, tol, limits, &mut out.partial) {
            out.overlaps.push(o);
        }
    }
    out.overlaps.sort_by(|a, b| {
        b.overlap_area
            .total_cmp(&a.overlap_area)
            .then(a.materials.cmp(&b.materials))
    });
    out
}

/// Bounds-checked byte range of an accessor inside the GLB binary chunk: `(start, stride, count)`.
fn accessor_range(
    acc: &gltf::Accessor<'_>,
    blob: Option<&[u8]>,
    elem: usize,
) -> Result<(usize, usize, usize), String> {
    if acc.sparse().is_some() {
        return Err("sparse accessors skipped".into());
    }
    let view = acc.view().ok_or("accessors without buffer views skipped")?;
    if !matches!(view.buffer().source(), gltf::buffer::Source::Bin) {
        return Err("external or data-URI buffers are not read".into());
    }
    let blob = blob.ok_or("GLB has no binary chunk")?;
    let stride = view.stride().unwrap_or(elem);
    if stride < elem {
        return Err("invalid accessor stride".into());
    }
    let count = acc.count();
    let bad = || "accessor out of bounds".to_string();
    let start = view.offset().checked_add(acc.offset()).ok_or_else(bad)?;
    let view_end = view.offset().checked_add(view.length()).ok_or_else(bad)?;
    if count == 0 {
        return Ok((start, stride, 0));
    }
    let end = (count - 1)
        .checked_mul(stride)
        .and_then(|x| x.checked_add(start))
        .and_then(|x| x.checked_add(elem))
        .ok_or_else(bad)?;
    if end > view_end || end > blob.len() {
        return Err(bad());
    }
    Ok((start, stride, count))
}

fn bytes4(d: &[u8], o: usize) -> [u8; 4] {
    let mut b = [0u8; 4];
    b.copy_from_slice(&d[o..o + 4]);
    b
}

fn read_positions(acc: &gltf::Accessor<'_>, blob: Option<&[u8]>) -> Result<Vec<Vec3>, String> {
    use gltf::accessor::{DataType, Dimensions};
    if acc.data_type() != DataType::F32 || acc.dimensions() != Dimensions::Vec3 {
        return Err("quantized or non-float positions skipped".into());
    }
    let (start, stride, count) = accessor_range(acc, blob, 12)?;
    let d = blob.unwrap_or_default();
    Ok((0..count)
        .map(|k| {
            let o = start + k * stride;
            Vec3::new(
                f32::from_le_bytes(bytes4(d, o)),
                f32::from_le_bytes(bytes4(d, o + 4)),
                f32::from_le_bytes(bytes4(d, o + 8)),
            )
        })
        .collect())
}

fn read_indices(acc: &gltf::Accessor<'_>, blob: Option<&[u8]>) -> Result<Vec<u32>, String> {
    use gltf::accessor::{DataType, Dimensions};
    let elem = match acc.data_type() {
        DataType::U8 => 1,
        DataType::U16 => 2,
        DataType::U32 => 4,
        _ => return Err("unsupported index types skipped".into()),
    };
    if acc.dimensions() != Dimensions::Scalar {
        return Err("unsupported index types skipped".into());
    }
    let (start, stride, count) = accessor_range(acc, blob, elem)?;
    let d = blob.unwrap_or_default();
    Ok((0..count)
        .map(|k| {
            let o = start + k * stride;
            match elem {
                1 => d[o] as u32,
                2 => u16::from_le_bytes([d[o], d[o + 1]]) as u32,
                _ => u32::from_le_bytes(bytes4(d, o)),
            }
        })
        .collect())
}

fn read_mesh(
    mesh: &gltf::Mesh<'_>,
    world: Mat4,
    blob: Option<&[u8]>,
    limits: &Limits,
    out: &mut LoadedMesh,
) {
    for prim in mesh.primitives() {
        if prim.mode() != gltf::mesh::Mode::Triangles {
            out.note("non-triangle primitives skipped");
            continue;
        }
        let Some(acc) = prim.get(&gltf::Semantic::Positions) else {
            out.note("primitives without positions skipped");
            continue;
        };
        let positions = match read_positions(&acc, blob) {
            Ok(p) => p,
            Err(why) => {
                out.note(&why);
                continue;
            }
        };
        let indices = match prim.indices() {
            Some(ix) => match read_indices(&ix, blob) {
                Ok(v) => v,
                Err(why) => {
                    out.note(&why);
                    continue;
                }
            },
            None => (0..positions.len() as u32).collect(),
        };
        let mat = prim.material();
        let index = mat.index();
        out.materials.entry(index).or_insert_with(|| MaterialInfo {
            index,
            name: mat.name().map(str::to_owned),
            double_sided: mat.double_sided(),
        });
        for c in indices.chunks_exact(3) {
            if out.triangles.len() >= limits.max_triangles_per_asset {
                out.note(&format!(
                    "triangle cap: reading stopped at {} triangles",
                    limits.max_triangles_per_asset
                ));
                return;
            }
            let p = |k: u32| {
                positions
                    .get(k as usize)
                    .map(|v| world.transform_point3(*v))
            };
            match (p(c[0]), p(c[1]), p(c[2])) {
                (Some(a), Some(b), Some(d)) => out.triangles.push(Tri {
                    p: [a, b, d],
                    material: index,
                }),
                _ => out.note("triangles with out-of-range vertex indices skipped"),
            }
        }
    }
}

/// Triangles of a binary GLB in bind/rest space with their material indices. Static meshes
/// get their node transforms; skinned meshes keep bind-space vertices (read once per mesh).
/// Only the embedded binary chunk is read; malformed data is skipped or refused, never trusted.
pub fn glb_triangles(bytes: &[u8], limits: &Limits) -> Result<LoadedMesh, String> {
    if bytes.len() as u64 > limits.max_glb_bytes {
        return Err(format!("GLB exceeds {} bytes", limits.max_glb_bytes));
    }
    if !bytes.starts_with(b"glTF") {
        return Err("Not a binary GLB".into());
    }
    let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| format!("glTF parse failed: {e}"))?;
    let blob = gltf.blob.as_deref();
    let doc = &gltf.document;
    let mut out = LoadedMesh::default();
    let roots: Vec<gltf::Node<'_>> = doc
        .default_scene()
        .or_else(|| doc.scenes().next())
        .map(|s| s.nodes().collect())
        .unwrap_or_default();
    if roots.is_empty() {
        for mesh in doc.meshes() {
            read_mesh(&mesh, Mat4::IDENTITY, blob, limits, &mut out);
        }
    } else {
        let mut stack: Vec<(gltf::Node<'_>, Mat4, usize)> = roots
            .into_iter()
            .rev()
            .map(|n| (n, Mat4::IDENTITY, 0))
            .collect();
        let mut skinned = std::collections::BTreeSet::new();
        let mut visits = 0usize;
        while let Some((node, parent, depth)) = stack.pop() {
            visits += 1;
            if visits > MAX_NODE_VISITS {
                out.note("node visit cap reached");
                break;
            }
            if depth > MAX_NODE_DEPTH {
                out.note("nodes nested too deep skipped");
                continue;
            }
            let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
            if !world.is_finite() {
                out.note("nodes with non-finite transforms skipped");
                continue;
            }
            if let Some(mesh) = node.mesh() {
                if node.skin().is_some() {
                    if skinned.insert(mesh.index()) {
                        read_mesh(&mesh, Mat4::IDENTITY, blob, limits, &mut out);
                    }
                } else {
                    read_mesh(&mesh, world, blob, limits, &mut out);
                }
            }
            let children: Vec<gltf::Node<'_>> = node.children().collect();
            stack.extend(children.into_iter().rev().map(|c| (c, world, depth + 1)));
        }
    }
    if out.triangles.is_empty() {
        return Err(if out.partial.is_empty() {
            "GLB has no triangles".into()
        } else {
            format!("GLB has no readable triangles ({})", out.partial.join("; "))
        });
    }
    Ok(out)
}

/// Bundled GLBs and anything that may be a project model; other schemes are not GLBs.
fn is_glb_candidate(uri: &str) -> bool {
    if uri.starts_with("builtin://") {
        return crate::library::get(uri)
            .filter(|a| a.uri == uri)
            .is_some_and(|a| a.bytes.starts_with(b"glTF"));
    }
    !uri.is_empty() && !uri.contains("://")
}

/// Bytes through the approved asset paths only: bundled bytes, or a checked project model
/// resolved inside the project folder (no symlinks or escapes) or its packed `.lpak`.
fn read_glb(doc: &SceneDocument, uri: &str, limit: u64) -> Result<Vec<u8>, String> {
    if uri.starts_with("builtin://") {
        let asset = crate::library::get(uri)
            .filter(|a| a.uri == uri)
            .ok_or("Unknown bundled asset")?;
        if asset.bytes.len() as u64 > limit {
            return Err(format!("GLB exceeds {limit} bytes"));
        }
        return Ok(asset.bytes.to_vec());
    }
    luro_core::asset_studio::check_relative(uri, "assets/models/", &["glb"])?;
    let root = doc
        .asset_root
        .as_ref()
        .ok_or("The scene has no project folder")?;
    if root.extension().is_some_and(|e| e == "lpak") {
        return crate::morph::read_asset(&format!("lpak://{}#{uri}", root.display()), limit);
    }
    let path = luro_core::asset_studio::resolve_in_project(root, uri)?;
    crate::morph::read_asset(&path.to_string_lossy(), limit)
}

fn finding(uri: &str, entities: &[String], mesh: &LoadedMesh, tol: f32, o: PairOverlap) -> Finding {
    let info = |m: Option<usize>| {
        mesh.materials.get(&m).cloned().unwrap_or(MaterialInfo {
            index: m,
            ..Default::default()
        })
    };
    let label = |i: &MaterialInfo| match (&i.name, i.index) {
        (Some(n), Some(k)) => format!("{k} ({n})"),
        (None, Some(k)) => k.to_string(),
        (Some(n), None) => n.clone(),
        (None, None) => "default".into(),
    };
    let materials = [info(o.materials[0]), info(o.materials[1])];
    let reason = format!(
        "Materials {} and {} of {uri} have {}-facing faces within {:.5} of each other's plane (tolerance {tol:.5}, up to {:.2} degrees apart) that overlap by {:.6} square units in {} region(s); the depth buffer cannot order them reliably, so they may flicker (z-fighting).",
        label(&materials[0]), label(&materials[1]), o.facing, o.max_plane_gap, o.max_angle_deg, o.overlap_area, o.regions
    );
    let suggestion = format!(
        "In the source model, move one of the two surfaces along its normal (a few millimetres, more if seen from far away), or delete the hidden faces of material {}, or merge both into one material, then export the GLB again. Use the locations (asset space) to find each region.",
        label(&materials[0])
    );
    Finding {
        code: "coplanar_material_overlap",
        mesh_uri: uri.into(),
        entities: entities.to_vec(),
        materials,
        overlap_area: o.overlap_area,
        triangle_pairs: o.triangle_pairs,
        regions: o.regions,
        max_plane_gap: o.max_plane_gap,
        max_angle_deg: o.max_angle_deg,
        plane_gap_tolerance: tol,
        facing: o.facing,
        location_space: "asset: glTF bind/rest space in metres, entity transform not applied",
        locations: o.locations,
        reason,
        suggestion,
    }
}

/// Audit every distinct GLB used by the scene's entities (each asset once) within `limits`.
pub fn audit_scene_with(doc: &SceneDocument, limits: &Limits) -> SurfaceReport {
    let mut uses: Vec<(String, Vec<String>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for e in &doc.entities {
        let Some(m) = &e.mesh else { continue };
        let k = *at.entry(m.mesh_uri.clone()).or_insert_with(|| {
            uses.push((m.mesh_uri.clone(), Vec::new()));
            uses.len() - 1
        });
        if !uses[k].1.contains(&e.name) {
            uses[k].1.push(e.name.clone());
        }
    }
    let mut cov = Coverage::default();
    let mut findings = Vec::new();
    let mut budget = limits.max_scene_triangles;
    for (uri, entities) in uses {
        if !is_glb_candidate(&uri) {
            cov.not_glb.push(uri);
            continue;
        }
        let skip = |reason: String| Skipped {
            mesh_uri: uri.clone(),
            entities: entities.clone(),
            reason,
        };
        if cov.assets_audited >= limits.max_assets {
            cov.assets_skipped
                .push(skip(format!("asset cap of {} reached", limits.max_assets)));
            continue;
        }
        if budget == 0 {
            cov.assets_skipped
                .push(skip("scene triangle cap reached".into()));
            continue;
        }
        let local = Limits {
            max_triangles_per_asset: limits.max_triangles_per_asset.min(budget),
            ..*limits
        };
        let mesh = match read_glb(doc, &uri, limits.max_glb_bytes)
            .and_then(|b| glb_triangles(&b, &local))
        {
            Ok(m) => m,
            Err(e) => {
                cov.assets_skipped.push(skip(e));
                continue;
            }
        };
        let audit = audit_triangles(
            &mesh.triangles,
            &|m| mesh.materials.get(&m).is_some_and(|i| i.double_sided),
            &local,
        );
        budget = budget.saturating_sub(audit.triangles);
        cov.assets_audited += 1;
        cov.triangles += audit.triangles;
        cov.degenerate_triangles += audit.degenerate;
        cov.pair_tests += audit.pair_tests;
        for p in mesh.partial.iter().chain(&audit.partial) {
            push_note(&mut cov.partial, format!("{uri}: {p}"));
        }
        for o in audit.overlaps {
            findings.push(finding(
                &uri,
                &entities,
                &mesh,
                audit.plane_gap_tolerance,
                o,
            ));
        }
    }
    findings.sort_by(|a, b| {
        b.overlap_area
            .total_cmp(&a.overlap_area)
            .then(a.mesh_uri.cmp(&b.mesh_uri))
    });
    cov.findings_total = findings.len();
    if findings.len() > limits.max_findings {
        push_note(
            &mut cov.partial,
            format!(
                "finding cap: showing {} of {} findings",
                limits.max_findings,
                findings.len()
            ),
        );
        findings.truncate(limits.max_findings);
    }
    cov.complete = cov.assets_skipped.is_empty() && cov.partial.is_empty();
    SurfaceReport {
        findings,
        coverage: cov,
        thresholds: *limits,
        limitations: LIMITATIONS,
    }
}

/// Fixture writer used by tests here and in dependent crates: a GLB with one node, one
/// mesh and one non-indexed primitive per `(positions, material)` entry. Positions must
/// be non-empty and a multiple of three.
#[doc(hidden)]
pub fn triangle_glb(
    primitives: &[(Vec<[f32; 3]>, usize)],
    materials: usize,
    double_sided: bool,
) -> Vec<u8> {
    use serde_json::json;
    let mut bin = Vec::new();
    let (mut views, mut accessors, mut prims) = (Vec::new(), Vec::new(), Vec::new());
    for (k, (points, material)) in primitives.iter().enumerate() {
        let offset = bin.len();
        for v in points.iter().flatten() {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        let lo = [0, 1, 2].map(|i| points.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min));
        let hi = [0, 1, 2].map(|i| {
            points
                .iter()
                .map(|p| p[i])
                .fold(f32::NEG_INFINITY, f32::max)
        });
        views.push(json!({"buffer":0,"byteOffset":offset,"byteLength":points.len() * 12}));
        accessors.push(json!({"bufferView":k,"componentType":5126,"count":points.len(),"type":"VEC3","min":lo,"max":hi}));
        prims.push(json!({"attributes":{"POSITION":k},"material":material}));
    }
    let mats: Vec<serde_json::Value> = (0..materials)
        .map(|i| json!({"name":format!("Material{i}"),"doubleSided":double_sided}))
        .collect();
    let root = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
        "meshes":[{"primitives":prims}],"materials":mats,"buffers":[{"byteLength":bin.len()}],
        "bufferViews":views,"accessors":accessors});
    glb_container(root.to_string().into_bytes(), bin)
}

fn glb_container(mut json: Vec<u8>, mut bin: Vec<u8>) -> Vec<u8> {
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 20 + json.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::{EntityBlueprint, MeshComponent, SceneMode};
    use serde_json::{json, Value};

    fn fan(c: [f32; 3], r: f32, n: usize, phase: f32, up: bool, mat: usize) -> Vec<Tri> {
        let p = |k: usize| {
            let a = (phase + 360. * k as f32 / n as f32).to_radians();
            Vec3::new(c[0] + r * a.cos(), c[1], c[2] + r * a.sin())
        };
        let o = Vec3::from_array(c);
        (0..n)
            .map(|k| {
                let (a, b) = (p(k), p(k + 1));
                Tri {
                    p: if up { [o, b, a] } else { [o, a, b] },
                    material: Some(mat),
                }
            })
            .collect()
    }

    /// Two sleeve end caps (material 4) with coplanar cuff caps (material 5) inside them,
    /// plus an unrelated surface of a third material.
    fn cuffs(sleeve_y: f32) -> Vec<Tri> {
        let mut t = Vec::new();
        for side in [-1f32, 1.] {
            t.extend(fan([0.224 * side, sleeve_y, 0.043], 0.05, 8, 0., false, 4));
            t.extend(fan([0.224 * side, 0.005, 0.043], 0.045, 6, 15., false, 5));
        }
        t.extend(fan([0., 1.2, 0.], 0.1, 4, 0., true, 0));
        t
    }

    fn single(_: Option<usize>) -> bool {
        false
    }

    fn hexagon(r: f32) -> f32 {
        1.5 * 3f32.sqrt() * r * r
    }

    fn caps_glb(sleeve_y: f32) -> Vec<u8> {
        let mut prims: Vec<(Vec<[f32; 3]>, usize)> = Vec::new();
        for t in cuffs(sleeve_y) {
            let m = t.material.unwrap();
            let pts = t.p.map(|v| v.to_array());
            match prims.iter_mut().find(|p| p.1 == m) {
                Some(p) => p.0.extend(pts),
                None => prims.push((pts.to_vec(), m)),
            }
        }
        triangle_glb(&prims, 6, false)
    }

    #[test]
    fn surface_audit_finds_overlapping_coplanar_caps_per_side() {
        let audit = audit_triangles(&cuffs(0.005), &single, &Limits::default());
        assert!(audit.partial.is_empty(), "{:?}", audit.partial);
        assert_eq!(audit.overlaps.len(), 1, "{:?}", audit.overlaps);
        let o = &audit.overlaps[0];
        assert_eq!(o.materials, [Some(4), Some(5)]);
        assert_eq!(o.regions, 2);
        assert_eq!(o.facing, "same");
        let expected = 2. * hexagon(0.045);
        assert!(
            (o.overlap_area - expected).abs() < expected * 0.01,
            "{} vs {expected}",
            o.overlap_area
        );
        let mut xs: Vec<f32> = o.locations.iter().map(|l| l.center[0]).collect();
        xs.sort_by(f32::total_cmp);
        assert!(
            (xs[0] + 0.224).abs() < 1e-3 && (xs[1] - 0.224).abs() < 1e-3,
            "{xs:?}"
        );
        for l in &o.locations {
            assert!(
                (l.center[1] - 0.005).abs() < 1e-4 && (l.center[2] - 0.043).abs() < 1e-3,
                "{l:?}"
            );
            assert!((l.overlap_area - hexagon(0.045)).abs() < hexagon(0.045) * 0.01);
            assert!(l.normal[1].abs() > 0.99);
        }
    }

    #[test]
    fn surface_audit_ignores_caps_moved_apart() {
        let audit = audit_triangles(&cuffs(0.005 + 0.018), &single, &Limits::default());
        assert!(audit.overlaps.is_empty(), "{:?}", audit.overlaps);
        assert!(
            audit.pair_tests > 0,
            "the caps must still be candidate pairs"
        );
    }

    #[test]
    fn surface_audit_ignores_adjacent_and_vertex_touching_triangles() {
        let v = |x: f32, z: f32| Vec3::new(x, 0., z);
        let tris = vec![
            Tri {
                p: [v(0., 0.), v(0., 1.), v(1., 1.)],
                material: Some(0),
            },
            Tri {
                p: [v(0., 0.), v(1., 1.), v(1., 0.)],
                material: Some(1),
            },
            Tri {
                p: [v(1., 1.), v(1., 2.), v(2., 2.)],
                material: Some(2),
            },
        ];
        let audit = audit_triangles(&tris, &|_| true, &Limits::default());
        assert!(audit.overlaps.is_empty(), "{:?}", audit.overlaps);
        assert!(audit.pair_tests >= 2);
    }

    #[test]
    fn surface_audit_needs_distinct_materials_parallel_planes_and_small_gap() {
        let base = fan([0., 0., 0.], 0.1, 6, 0., true, 1);
        let inner = |mat: usize| fan([0., 0., 0.], 0.08, 5, 10., true, mat);
        let tilt = |deg: f32| -> Vec<Tri> {
            let r = glam::Quat::from_rotation_x(deg.to_radians());
            inner(2)
                .into_iter()
                .map(|t| Tri {
                    p: t.p.map(|v| r * v),
                    ..t
                })
                .collect()
        };
        let lifted = |dy: f32| -> Vec<Tri> { fan([0., dy, 0.], 0.08, 5, 10., true, 2) };
        let run = |extra: Vec<Tri>| {
            let mut t = base.clone();
            t.extend(extra);
            audit_triangles(&t, &single, &Limits::default()).overlaps
        };
        assert!(run(inner(1)).is_empty(), "same material");
        assert!(run(tilt(90.)).is_empty(), "crossing planes");
        assert!(run(tilt(10.)).is_empty(), "tilted past the angle limit");
        assert_eq!(run(tilt(0.02)).len(), 1, "nearly coplanar");
        assert_eq!(run(lifted(0.00005)).len(), 1, "within the plane gap");
        assert!(run(lifted(0.01)).is_empty(), "separated");
    }

    #[test]
    fn surface_audit_counts_opposite_faces_only_when_double_sided() {
        let mut t = fan([0., 0., 0.], 0.1, 6, 0., true, 1);
        t.extend(fan([0., 0., 0.], 0.08, 5, 10., false, 2));
        assert!(audit_triangles(&t, &single, &Limits::default())
            .overlaps
            .is_empty());
        let both = audit_triangles(&t, &|m| m == Some(2), &Limits::default());
        assert_eq!(both.overlaps.len(), 1);
        assert_eq!(both.overlaps[0].facing, "opposite");
    }

    #[test]
    fn surface_audit_caps_work_and_reports_partial_coverage_deterministically() {
        let t = cuffs(0.005);
        let few = Limits {
            max_triangles_per_asset: 10,
            ..Limits::default()
        };
        let a = audit_triangles(&t, &single, &few);
        assert_eq!(a.triangles, 10);
        assert!(
            a.partial.iter().any(|p| p.contains("triangle cap")),
            "{:?}",
            a.partial
        );
        let one = Limits {
            max_pair_tests: 1,
            ..Limits::default()
        };
        let b = audit_triangles(&t, &single, &one);
        assert_eq!(b.pair_tests, 1);
        assert!(
            b.partial.iter().any(|p| p.contains("pair test cap")),
            "{:?}",
            b.partial
        );
        let cells = Limits {
            max_cells_per_triangle: 0,
            ..Limits::default()
        };
        let c = audit_triangles(&t, &single, &cells);
        assert!(
            c.partial.iter().any(|p| p.contains("grid")),
            "{:?}",
            c.partial
        );
        assert_eq!(
            audit_triangles(&t, &single, &Limits::default()),
            audit_triangles(&t, &single, &Limits::default())
        );
    }

    #[test]
    fn surface_audit_survives_degenerate_and_non_finite_triangles() {
        let mut t = cuffs(0.005);
        t.push(Tri {
            p: [Vec3::NAN, Vec3::ZERO, Vec3::X],
            material: Some(5),
        });
        t.push(Tri {
            p: [Vec3::ZERO, Vec3::X, Vec3::X * 2.],
            material: Some(4),
        });
        t.push(Tri {
            p: [Vec3::splat(f32::MAX), Vec3::ZERO, Vec3::Y],
            material: Some(4),
        });
        let a = audit_triangles(&t, &single, &Limits::default());
        assert_eq!(a.degenerate, 3);
        assert_eq!(a.overlaps.len(), 1);
        assert!(audit_triangles(&[], &single, &Limits::default())
            .overlaps
            .is_empty());
    }

    #[test]
    fn surface_audit_reads_real_glb_materials() {
        let mesh = glb_triangles(&caps_glb(0.005), &Limits::default()).unwrap();
        assert_eq!(mesh.triangles.len(), cuffs(0.005).len());
        assert!(mesh.partial.is_empty(), "{:?}", mesh.partial);
        assert_eq!(mesh.materials[&Some(5)].name.as_deref(), Some("Material5"));
        let a = audit_triangles(&mesh.triangles, &single, &Limits::default());
        assert_eq!(a.overlaps.len(), 1);
    }

    #[test]
    fn surface_audit_rejects_malformed_glbs_without_panicking() {
        let good = caps_glb(0.005);
        assert!(glb_triangles(b"not a glb", &Limits::default()).is_err());
        for cut in [12, 20, good.len() / 2, good.len() - 4] {
            let _ = glb_triangles(&good[..cut], &Limits::default());
        }
        let raw = |root: Value, bin: Vec<u8>| glb_container(root.to_string().into_bytes(), bin);
        let doc = |acc: Value, buffer: Value, indices: Option<Value>| {
            let mut prim = json!({"attributes":{"POSITION":0}});
            let mut accessors = vec![acc];
            if let Some(ix) = indices {
                prim["indices"] = json!(1);
                accessors.push(ix);
            }
            json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
                "meshes":[{"primitives":[prim]}],"buffers":[buffer],
                "bufferViews":[{"buffer":0,"byteLength":36}],"accessors":accessors})
        };
        let pos = |count: usize| json!({"bufferView":0,"componentType":5126,"count":count,"type":"VEC3","min":[0,0,0],"max":[1,1,1]});
        let bin = vec![0u8; 36];
        let external = doc(pos(3), json!({"byteLength":36,"uri":"outside.bin"}), None);
        assert!(glb_triangles(&raw(external, vec![]), &Limits::default()).is_err());
        let inside = json!({"byteLength":36});
        let float_ix = json!({"bufferView":0,"componentType":5126,"count":3,"type":"SCALAR"});
        for (acc, ix) in [(pos(1000), None), (pos(3), Some(float_ix))] {
            let r = glb_triangles(
                &raw(doc(acc, inside.clone(), ix), bin.clone()),
                &Limits::default(),
            );
            assert!(r.map_or(true, |m| m.triangles.is_empty()));
        }
        let mut cyclic = doc(pos(3), inside.clone(), None);
        cyclic["nodes"] = json!([{"mesh":0,"children":[0]}]);
        let _ = glb_triangles(&raw(cyclic, bin), &Limits::default());
    }

    fn project(glb: &[u8]) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("luro_surface_audit_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("assets/models")).unwrap();
        std::fs::create_dir_all(root.join("scenes")).unwrap();
        std::fs::write(root.join("assets/models/coat.glb"), glb).unwrap();
        root
    }

    fn entity(name: &str, uri: &str) -> EntityBlueprint {
        let mut e = EntityBlueprint::new(name);
        e.mesh = Some(MeshComponent::primitive(uri, [1.; 4]));
        e
    }

    #[test]
    fn surface_audit_scene_dedupes_assets_and_refuses_unsafe_paths() {
        let root = project(&caps_glb(0.005));
        let mut doc = SceneDocument::new("Audit", SceneMode::D3);
        doc.asset_root = Some(root.clone());
        for (name, uri) in [
            ("CoatA", "assets/models/coat.glb"),
            ("CoatB", "assets/models/coat.glb"),
            ("Escape", "assets/models/../coat.glb"),
            ("Absent", "assets/models/absent.glb"),
            ("Box", "builtin://cube"),
        ] {
            doc.entities.push(entity(name, uri));
        }
        let report = audit_scene(&doc);
        assert_eq!(report.coverage.assets_audited, 1, "{:?}", report.coverage);
        assert_eq!(report.findings.len(), 1);
        let f = &report.findings[0];
        assert_eq!(f.code, "coplanar_material_overlap");
        assert_eq!(f.mesh_uri, "assets/models/coat.glb");
        assert_eq!(f.entities, ["CoatA", "CoatB"]);
        assert_eq!(
            [f.materials[0].index, f.materials[1].index],
            [Some(4), Some(5)]
        );
        assert_eq!(f.locations.len(), 2);
        assert!(!f.reason.is_empty() && !f.suggestion.is_empty());
        let skipped: Vec<&str> = report
            .coverage
            .assets_skipped
            .iter()
            .map(|s| s.mesh_uri.as_str())
            .collect();
        assert_eq!(
            skipped,
            ["assets/models/../coat.glb", "assets/models/absent.glb"]
        );
        assert!(!report.coverage.complete);
        assert_eq!(report.coverage.not_glb, ["builtin://cube"]);
        std::fs::write(root.join("assets/models/coat.glb"), caps_glb(0.023)).unwrap();
        assert!(audit_scene(&doc).findings.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    /// Long same-material slivers (they make mean-sized grid cells coarse), then dense,
    /// disjoint, coplanar patches of two alternating materials, optionally followed by the
    /// real sleeve/cuff cap overlap as the last triangles.
    fn dense_patches(with_caps: bool) -> Vec<Tri> {
        let mut t = Vec::new();
        for k in 0..48 {
            let z = -1. + k as f32 * 0.04;
            t.push(Tri {
                p: [
                    Vec3::new(-1., -0.5, z),
                    Vec3::new(1., -0.5, z + 0.002),
                    Vec3::new(1., -0.5, z),
                ],
                material: Some(3),
            });
        }
        for i in 0..48 {
            for j in 0..48 {
                let (x, z) = (0.4 + i as f32 * 0.008, -0.2 + j as f32 * 0.008);
                t.push(Tri {
                    p: [
                        Vec3::new(x, 0.6, z),
                        Vec3::new(x, 0.6, z + 0.002),
                        Vec3::new(x + 0.002, 0.6, z),
                    ],
                    material: Some(1 + (i + j) % 2),
                });
            }
        }
        if with_caps {
            t.extend(cuffs(0.005));
        }
        t
    }

    #[test]
    fn surface_audit_dense_disjoint_patches_do_not_starve_real_caps() {
        let tris = dense_patches(true);
        let small = Limits {
            max_pair_tests: 4_000,
            ..Limits::default()
        };
        let audit = audit_triangles(&tris, &single, &small);
        assert!(audit.partial.is_empty(), "{:?}", audit.partial);
        assert!(
            audit.pair_tests > 0 && audit.pair_tests <= 4_000,
            "{}",
            audit.pair_tests
        );
        assert_eq!(audit.overlaps.len(), 1, "{:?}", audit.overlaps);
        let o = &audit.overlaps[0];
        assert_eq!(o.materials, [Some(4), Some(5)]);
        assert_eq!(o.regions, 2);
        let expected = 2. * hexagon(0.045);
        assert!(
            (o.overlap_area - expected).abs() < expected * 0.01,
            "{} vs {expected}",
            o.overlap_area
        );
        assert_eq!(audit, audit_triangles(&tris, &single, &small));
        let starved = Limits {
            max_pair_tests: 0,
            ..Limits::default()
        };
        let s = audit_triangles(&dense_patches(false), &single, &starved);
        assert_eq!(s.pair_tests, 0);
        assert!(
            s.partial.iter().any(|p| p.contains("broadphase work cap")),
            "{:?}",
            s.partial
        );
    }

    #[test]
    fn surface_audit_bundled_skinned_glb_terminates_within_caps() {
        let mut doc = SceneDocument::new("Cast", SceneMode::D3);
        doc.entities.push(entity("Mara", "builtin://mara"));
        let report = audit_scene(&doc);
        assert_eq!(report.coverage.assets_audited, 1, "{:?}", report.coverage);
        assert!(report.coverage.triangles > 0);
    }
}
