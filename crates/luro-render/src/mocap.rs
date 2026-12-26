//! Motion capture import and retargeting. Reads BVH files or skinned glTF clips into a named
//! joint hierarchy and retargets rotations by bone name onto a skeleton with different
//! proportions. The result is an ordinary [`AnimationClip`], so it can be reused by any
//! actor whose bones can be matched.
use crate::skeleton::{sample_keyframe, AnimationClip, BoneChannel, SkinnedAsset};
use glam::{Quat, Vec3};
use std::collections::BTreeMap;

/// A joint hierarchy with sampled local transforms.
#[derive(Debug, Clone)]
pub struct Motion {
    pub names: Vec<String>,
    /// Parents always precede children.
    pub parents: Vec<Option<usize>>,
    /// Rest translation relative to the parent.
    pub offsets: Vec<Vec3>,
    /// Rest rotation relative to the parent (identity for BVH).
    pub rest: Vec<Quat>,
    /// BVH end-site offsets in the joint frame, used as a bone direction for leaf joints.
    pub ends: Vec<Option<Vec3>>,
    pub frame_time: f32,
    pub frames: Vec<Frame>,
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub translations: Vec<Vec3>,
    pub rotations: Vec<Quat>,
}

/// Canonical, convention-independent bone key such as `upperarm.l`, `chest` or `index2.r`.
pub fn canonical(name: &str) -> Option<String> {
    let tail = name.rsplit([':', '|']).next().unwrap_or(name);
    let mut n: String = tail
        .to_ascii_lowercase()
        .chars()
        .map(|c| if matches!(c, '_' | ' ' | '-') { '.' } else { c })
        .collect();
    let mut side = "";
    for (p, s) in [("left", ".l"), ("right", ".r"), ("l.", ".l"), ("r.", ".r")] {
        if let Some(rest) = n.strip_prefix(p) {
            n = rest.to_string();
            side = s;
            break;
        }
    }
    if side.is_empty() {
        for (p, s) in [(".l", ".l"), (".r", ".r"), ("left", ".l"), ("right", ".r")] {
            if let Some(rest) = n.strip_suffix(p) {
                n = rest.to_string();
                side = s;
                break;
            }
        }
    }
    let n: String = n.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    const DIGITS: [&str; 6] = ["thumb", "index", "middle", "ring", "pinky", "little"];
    let body = n
        .strip_prefix("hand")
        .filter(|r| DIGITS.iter().any(|d| r.starts_with(d)))
        .unwrap_or(&n);
    if let Some((digit, num)) = DIGITS
        .iter()
        .find_map(|d| body.strip_prefix(d).map(|num| (*d, num)))
    {
        let digit = if digit == "little" { "pinky" } else { digit };
        return (matches!(num, "1" | "2" | "3") && !side.is_empty())
            .then(|| format!("{digit}{num}{side}"));
    }
    let base = match body {
        "hips" | "pelvis" => "hips",
        "spine" | "spine0" | "abdomen" => "spine",
        "spine1" => "spine1",
        "spine2" | "spine3" | "chest" | "upperchest" => "chest",
        "neck" | "neck1" => "neck",
        "head" => "head",
        "shoulder" | "clavicle" | "collar" => "shoulder",
        "arm" | "upperarm" | "uparm" => "upperarm",
        "forearm" | "lowerarm" => "forearm",
        "hand" | "wrist" => "hand",
        "upleg" | "thigh" | "upperleg" => "thigh",
        "leg" | "shin" | "lowerleg" | "calf" => "shin",
        "foot" | "ankle" => "foot",
        "toebase" | "toe" | "toes" => "toe",
        _ => return None,
    };
    let central = matches!(
        base,
        "hips" | "spine" | "spine1" | "chest" | "neck" | "head"
    );
    (central == side.is_empty()).then(|| format!("{base}{side}"))
}

const MAX_JOINTS: usize = 256;
const MAX_FRAMES: usize = 36_000;
const MAX_VALUES: usize = 8_000_000;

enum Channel {
    Move(usize),
    Turn(usize),
}

struct Tokens<'a>(std::str::SplitWhitespace<'a>);

impl<'a> Tokens<'a> {
    fn next(&mut self) -> Result<&'a str, String> {
        self.0
            .next()
            .ok_or_else(|| "Unexpected end of BVH".to_string())
    }
    fn expect(&mut self, word: &str) -> Result<(), String> {
        let got = self.next()?;
        if got.eq_ignore_ascii_case(word) {
            Ok(())
        } else {
            Err(format!("Expected {word} in BVH, found {got}"))
        }
    }
    fn count(&mut self) -> Result<usize, String> {
        self.next()?
            .parse()
            .map_err(|_| "Invalid BVH count".to_string())
    }
    fn number(&mut self) -> Result<f32, String> {
        let v: f32 = self
            .next()?
            .parse()
            .map_err(|_| "Invalid BVH number".to_string())?;
        if v.is_finite() && v.abs() <= 1e6 {
            Ok(v)
        } else {
            Err("BVH values must be finite and bounded".into())
        }
    }
    fn vec3(&mut self) -> Result<Vec3, String> {
        Ok(Vec3::new(self.number()?, self.number()?, self.number()?))
    }
}

fn bvh_joint(
    tk: &mut Tokens<'_>,
    m: &mut Motion,
    ch: &mut Vec<Vec<Channel>>,
    parent: Option<usize>,
) -> Result<(), String> {
    if m.names.len() >= MAX_JOINTS {
        return Err(format!("BVH has more than {MAX_JOINTS} joints"));
    }
    let name = tk.next()?;
    if name.len() > 128 {
        return Err("BVH joint name too long".into());
    }
    let idx = m.names.len();
    m.names.push(name.to_string());
    m.parents.push(parent);
    m.offsets.push(Vec3::ZERO);
    m.rest.push(Quat::IDENTITY);
    m.ends.push(None);
    ch.push(Vec::new());
    tk.expect("{")?;
    loop {
        match tk.next()? {
            "OFFSET" => m.offsets[idx] = tk.vec3()?,
            "CHANNELS" => {
                let n = tk.count()?;
                if n > 6 {
                    return Err("A BVH joint has at most 6 channels".into());
                }
                for _ in 0..n {
                    ch[idx].push(match tk.next()?.to_ascii_lowercase().as_str() {
                        "xposition" => Channel::Move(0),
                        "yposition" => Channel::Move(1),
                        "zposition" => Channel::Move(2),
                        "xrotation" => Channel::Turn(0),
                        "yrotation" => Channel::Turn(1),
                        "zrotation" => Channel::Turn(2),
                        other => return Err(format!("Unknown BVH channel {other}")),
                    });
                }
            }
            "JOINT" => bvh_joint(tk, m, ch, Some(idx))?,
            "End" => {
                tk.expect("Site")?;
                tk.expect("{")?;
                tk.expect("OFFSET")?;
                m.ends[idx] = Some(tk.vec3()?);
                tk.expect("}")?;
            }
            "}" => return Ok(()),
            other => return Err(format!("Unexpected BVH token {other}")),
        }
    }
}

pub fn parse_bvh(text: &str) -> Result<Motion, String> {
    if text.len() > 64 << 20 {
        return Err("BVH exceeds 64 MiB".into());
    }
    let mut tk = Tokens(text.split_whitespace());
    tk.expect("HIERARCHY")?;
    tk.expect("ROOT")?;
    let mut m = Motion {
        names: vec![],
        parents: vec![],
        offsets: vec![],
        rest: vec![],
        ends: vec![],
        frame_time: 0.,
        frames: vec![],
    };
    let mut channels = Vec::new();
    bvh_joint(&mut tk, &mut m, &mut channels, None)?;
    tk.expect("MOTION")?;
    tk.expect("Frames:")?;
    let frames = tk.count()?;
    tk.expect("Frame")?;
    tk.expect("Time:")?;
    let frame_time = tk.number()?;
    let per: usize = channels.iter().map(Vec::len).sum();
    if !(1..=MAX_FRAMES).contains(&frames)
        || !(frame_time > 0. && frame_time <= 1.)
        || frames * per > MAX_VALUES
    {
        return Err(format!(
            "Expected 1 to {MAX_FRAMES} frames and a frame time of (0, 1] s"
        ));
    }
    for _ in 0..frames {
        let mut frame = Frame {
            translations: m.offsets.clone(),
            rotations: vec![Quat::IDENTITY; m.names.len()],
        };
        for (j, list) in channels.iter().enumerate() {
            let mut q = Quat::IDENTITY;
            for c in list {
                let v = tk.number()?;
                match c {
                    Channel::Move(axis) => frame.translations[j][*axis] = v,
                    // BVH lists rotations outermost first: Z X Y means Rz * Rx * Ry.
                    Channel::Turn(axis) => {
                        let r = v.to_radians();
                        q *= match axis {
                            0 => Quat::from_rotation_x(r),
                            1 => Quat::from_rotation_y(r),
                            _ => Quat::from_rotation_z(r),
                        };
                    }
                }
            }
            frame.rotations[j] = q.normalize();
        }
        m.frames.push(frame);
    }
    if tk.0.next().is_some() {
        return Err("Unexpected values after the BVH motion".into());
    }
    m.frame_time = frame_time;
    Ok(m)
}

/// Samples a clip of a skinned asset at 30 frames per second.
pub fn from_skinned(asset: &SkinnedAsset, clip: &str) -> Result<Motion, String> {
    if asset
        .bones
        .iter()
        .enumerate()
        .any(|(i, b)| b.parent.is_some_and(|p| p >= i))
    {
        return Err("Source skeleton must list parents before children".into());
    }
    let idx = asset
        .clips
        .iter()
        .position(|c| {
            clip.is_empty()
                || c.name.eq_ignore_ascii_case(clip)
                || c.name
                    .rsplit(['|', ':'])
                    .next()
                    .is_some_and(|n| n.trim().eq_ignore_ascii_case(clip))
        })
        .ok_or_else(|| format!("Source has no clip {clip}"))?;
    let duration = asset.clips[idx].duration;
    const FPS: f32 = 30.;
    let count = ((duration * FPS).round() as usize + 1).clamp(2, MAX_FRAMES);
    let frames = (0..count)
        .map(|k| {
            let (translations, rotations, _) =
                asset.sample_local_pose(idx, (k as f32 / FPS).min(duration - 1e-4).max(0.));
            Frame {
                translations,
                rotations,
            }
        })
        .collect();
    Ok(Motion {
        names: asset.bones.iter().map(|b| b.name.clone()).collect(),
        parents: asset.bones.iter().map(|b| b.parent).collect(),
        offsets: asset.bones.iter().map(|b| b.rest_translation).collect(),
        rest: asset.bones.iter().map(|b| b.rest_rotation).collect(),
        ends: vec![None; asset.bones.len()],
        frame_time: 1. / FPS,
        frames,
    })
}

/// Global rotations and positions from local transforms (parents first, unit scale).
fn forward(
    parents: &[Option<usize>],
    rotations: &[Quat],
    translations: &[Vec3],
) -> (Vec<Quat>, Vec<Vec3>) {
    let mut rot = vec![Quat::IDENTITY; parents.len()];
    let mut pos = vec![Vec3::ZERO; parents.len()];
    for i in 0..parents.len() {
        let (pr, pp) = parents[i].map_or((Quat::IDENTITY, Vec3::ZERO), |p| (rot[p], pos[p]));
        rot[i] = (pr * rotations[i]).normalize();
        pos[i] = pp + pr * translations[i];
    }
    (rot, pos)
}

fn descends(parents: &[Option<usize>], mut joint: usize, ancestor: usize) -> bool {
    while let Some(p) = parents[joint] {
        if p == ancestor {
            return true;
        }
        joint = p;
    }
    false
}

/// Retargets `motion` onto `target`. `overrides` maps target bone names to source joint names.
pub fn retarget(
    motion: &Motion,
    target: &SkinnedAsset,
    overrides: &BTreeMap<String, String>,
    name: &str,
) -> Result<AnimationClip, String> {
    let n = motion.names.len();
    if n == 0
        || motion.frames.is_empty()
        || [
            motion.parents.len(),
            motion.offsets.len(),
            motion.rest.len(),
            motion.ends.len(),
        ]
        .iter()
        .any(|&l| l != n)
        || motion
            .parents
            .iter()
            .enumerate()
            .any(|(i, p)| p.is_some_and(|p| p >= i))
        || motion
            .frames
            .iter()
            .any(|f| f.rotations.len() != n || f.translations.len() != n)
        || !(motion.frame_time > 0. && motion.frame_time <= 1.)
    {
        return Err("Invalid source motion".into());
    }
    if let Some((t, s)) = overrides.iter().find(|(t, s)| {
        !target.bones.iter().any(|b| &b.name == *t) || !motion.names.iter().any(|m| m == *s)
    }) {
        return Err(format!("Unknown bone in mapping {t} -> {s}"));
    }
    let source_keys: Vec<Option<String>> = motion.names.iter().map(|s| canonical(s)).collect();
    let by_key = |key: &str| source_keys.iter().position(|s| s.as_deref() == Some(key));
    let map: Vec<Option<usize>> = target
        .bones
        .iter()
        .map(|b| {
            if let Some(src) = overrides.get(&b.name) {
                return motion.names.iter().position(|s| s == src);
            }
            if let Some(i) = motion
                .names
                .iter()
                .position(|s| s.eq_ignore_ascii_case(&b.name))
            {
                return Some(i);
            }
            let key = canonical(&b.name)?;
            by_key(&key).or_else(|| {
                if key == "chest" {
                    by_key("spine1")
                } else {
                    None
                }
            })
        })
        .collect();
    let mapped = map.iter().flatten().count();
    if mapped < 2 || motion.frames.len() * mapped > MAX_VALUES / 4 {
        return Err(format!(
            "Matched {mapped} bones; map at least two named bones (frames x bones is bounded)"
        ));
    }
    let tn = target.bones.len();
    let tgt_parents: Vec<Option<usize>> = target.bones.iter().map(|b| b.parent).collect();
    let tgt_rest: Vec<Quat> = target.bones.iter().map(|b| b.rest_rotation).collect();
    let tgt_offsets: Vec<Vec3> = target.bones.iter().map(|b| b.rest_translation).collect();
    let (tgt_rot, tgt_pos) = forward(&tgt_parents, &tgt_rest, &tgt_offsets);
    let (src_rot, src_pos) = forward(&motion.parents, &motion.rest, &motion.offsets);

    // Rotate each limb bone from its own rest direction onto the source rest direction, so
    // an A-pose target follows a T-pose source. The torso keeps its rest orientation.
    let mut align = vec![Quat::IDENTITY; tn];
    for i in 0..tn {
        align[i] = tgt_parents[i].map_or(Quat::IDENTITY, |p| align[p]);
        let Some(s) = map[i] else { continue };
        let key = canonical(&target.bones[i].name);
        if matches!(
            key.as_deref(),
            Some("hips" | "spine" | "spine1" | "chest" | "neck" | "head")
        ) {
            align[i] = Quat::IDENTITY;
            continue;
        }
        let child = (0..tn).find_map(|k| {
            (tgt_parents[k] == Some(i))
                .then(|| {
                    map[k]
                        .filter(|&sk| descends(&motion.parents, sk, s))
                        .map(|sk| (k, sk))
                })
                .flatten()
        });
        if let Some((k, sk)) = child {
            if let (Some(t), Some(src)) = (
                (tgt_pos[k] - tgt_pos[i]).try_normalize(),
                (src_pos[sk] - src_pos[s]).try_normalize(),
            ) {
                align[i] = Quat::from_rotation_arc(t, src);
            }
        }
    }

    // Hip height ratio scales vertical root motion; bone lengths always come from the target.
    let lowest_src = map
        .iter()
        .flatten()
        .flat_map(|&s| {
            [
                Some(src_pos[s]),
                motion.ends[s].map(|e| src_pos[s] + src_rot[s] * e),
            ]
        })
        .flatten()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    let lowest_tgt = (0..tn)
        .filter(|&i| map[i].is_some())
        .map(|i| tgt_pos[i].y)
        .fold(f32::INFINITY, f32::min);
    let hips = (0..tn)
        .find(|&i| canonical(&target.bones[i].name).as_deref() == Some("hips"))
        .and_then(|i| Some((i, map[i]?)));
    let scale = hips.map_or(0., |(ht, hs)| {
        let (src_h, tgt_h) = (src_pos[hs].y - lowest_src, tgt_pos[ht].y - lowest_tgt);
        if src_h > 1e-6 && tgt_h.is_finite() {
            tgt_h / src_h
        } else {
            0.
        }
    });

    let frames = motion.frames.len();
    let mut keys: Vec<Vec<Quat>> = vec![Vec::new(); tn];
    let mut hip_keys = Vec::with_capacity(frames);
    for f in &motion.frames {
        let (rot, pos) = forward(&motion.parents, &f.rotations, &f.translations);
        let mut global = vec![Quat::IDENTITY; tn];
        for i in 0..tn {
            let parent = tgt_parents[i].map_or(Quat::IDENTITY, |p| global[p]);
            if let Some(s) = map[i] {
                let want = (rot[s] * src_rot[s].inverse() * align[i] * tgt_rot[i]).normalize();
                keys[i].push((parent.inverse() * want).normalize());
                global[i] = want;
            } else {
                global[i] = parent * tgt_rest[i];
            }
        }
        if let Some((ht, hs)) = hips {
            let rise = (pos[hs].y - src_pos[hs].y) * scale;
            let parent = tgt_parents[ht].map_or(Quat::IDENTITY, |p| global[p]);
            hip_keys.push(tgt_offsets[ht] + parent.inverse() * Vec3::Y * rise);
        }
    }
    let times: Vec<f32> = (0..frames).map(|k| k as f32 * motion.frame_time).collect();
    if keys.iter().flatten().any(|q| !q.is_finite()) || hip_keys.iter().any(|v| !v.is_finite()) {
        return Err("Retargeting produced non-finite values".into());
    }
    let mut channels: Vec<BoneChannel> = keys
        .into_iter()
        .enumerate()
        .filter(|(_, k)| !k.is_empty())
        .map(|(i, rotations)| BoneChannel {
            bone_index: i,
            times: times.clone(),
            translations: None,
            rotations: Some(rotations),
            scales: None,
        })
        .collect();
    if let Some((ht, _)) = hips {
        channels.push(BoneChannel {
            bone_index: ht,
            times: times.clone(),
            translations: Some(hip_keys),
            rotations: None,
            scales: None,
        });
    }
    Ok(AnimationClip {
        name: name.to_string(),
        duration: ((frames - 1) as f32 * motion.frame_time).max(motion.frame_time),
        channels,
    })
}

/// Loads a `.bvh` or skinned glTF source (file, `lpak://` entry or `builtin://` id) and retargets it.
pub fn load_clip(
    uri: &str,
    clip: &str,
    target: &SkinnedAsset,
    overrides: &BTreeMap<String, String>,
) -> Result<AnimationClip, String> {
    let motion = if uri.to_ascii_lowercase().ends_with(".bvh") {
        let bytes = crate::morph::read_asset(uri, 64 << 20)?;
        parse_bvh(std::str::from_utf8(&bytes).map_err(|_| "BVH must be UTF-8 text")?)?
    } else {
        from_skinned(&SkinnedAsset::load_gltf(uri)?, clip)?
    };
    retarget(
        &motion,
        target,
        overrides,
        if clip.is_empty() { uri } else { clip },
    )
}

/// Blends a retargeted clip over a local pose with `weight`.
pub(crate) fn blend_layer(
    clip: &AnimationClip,
    seconds: f32,
    looping: bool,
    weight: f32,
    translations: &mut [Vec3],
    rotations: &mut [Quat],
) {
    let duration = clip.duration.max(1e-4);
    let t = if looping {
        seconds.rem_euclid(duration)
    } else {
        seconds.clamp(0., duration)
    };
    let w = weight.clamp(0., 1.);
    for ch in &clip.channels {
        let b = ch.bone_index;
        if b >= rotations.len() || b >= translations.len() || ch.times.is_empty() {
            continue;
        }
        let (i0, i1, a) = sample_keyframe(&ch.times, t);
        if let Some(v) = &ch.rotations {
            if let (Some(&p), Some(&q)) = (v.get(i0), v.get(i1)) {
                let q = if p.dot(q) < 0. { -q } else { q };
                let s = p.slerp(q, a);
                let s = if rotations[b].dot(s) < 0. { -s } else { s };
                rotations[b] = rotations[b].slerp(s, w).normalize();
            }
        }
        if let Some(v) = &ch.translations {
            if let (Some(&p), Some(&q)) = (v.get(i0), v.get(i1)) {
                translations[b] = translations[b].lerp(p.lerp(q, a), w);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    pub(crate) const WAVE: &str = "HIERARCHY
ROOT Hips
{
  OFFSET 0 90 0
  CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
  JOINT Spine
  {
    OFFSET 0 10 0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT Head
    {
      OFFSET 0 50 0
      CHANNELS 3 Zrotation Xrotation Yrotation
      End Site
      {
        OFFSET 0 15 0
      }
    }
    JOINT LeftArm
    {
      OFFSET 15 45 0
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT LeftForeArm
      {
        OFFSET 28 0 0
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT LeftHand
        {
          OFFSET 25 0 0
          CHANNELS 3 Zrotation Xrotation Yrotation
          End Site
          {
            OFFSET 8 0 0
          }
        }
      }
    }
  }
  JOINT LeftUpLeg
  {
    OFFSET 9 0 0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT LeftLeg
    {
      OFFSET 0 -42 0
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT LeftFoot
      {
        OFFSET 0 -40 0
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
          OFFSET 0 -8 12
        }
      }
    }
  }
}
MOTION
Frames: 2
Frame Time: 0.5
0 90 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0
5 80 3 0 0 0 0 0 0 0 0 0 0 0 0 90 0 0 0 0 0 0 0 0 0 0 0 0 0 0
";

    fn rest(rig: &SkinnedAsset) -> (Vec<Vec3>, Vec<Quat>, Vec<Vec3>) {
        (
            rig.bones.iter().map(|b| b.rest_translation).collect(),
            rig.bones.iter().map(|b| b.rest_rotation).collect(),
            rig.bones.iter().map(|b| b.rest_scale).collect(),
        )
    }
    fn joint(rig: &SkinnedAsset, pose: &[Mat4], name: &str) -> Vec3 {
        let i = rig.bones.iter().position(|b| b.name == name).unwrap();
        pose[i].transform_point3(
            rig.bones[i]
                .inverse_bind_matrix
                .inverse()
                .transform_point3(Vec3::ZERO),
        )
    }
    fn layered(rig: &SkinnedAsset, clip: &AnimationClip, t: f32) -> Vec<Mat4> {
        let (mut tr, mut ro, sc) = rest(rig);
        blend_layer(clip, t, false, 1., &mut tr, &mut ro);
        rig.build_skin_matrices(&tr, &ro, &sc)
    }
    fn dir(rig: &SkinnedAsset, pose: &[Mat4], a: &str, b: &str) -> Vec3 {
        (joint(rig, pose, b) - joint(rig, pose, a)).normalize()
    }

    #[test]
    fn canonical_names_cover_common_conventions() {
        assert_eq!(
            canonical("mixamorig:LeftForeArm").as_deref(),
            Some("forearm.l")
        );
        assert_eq!(canonical("UpperArm.L").as_deref(), Some("upperarm.l"));
        assert_eq!(canonical("RightUpLeg").as_deref(), Some("thigh.r"));
        assert_eq!(canonical("LeftHandPinky2").as_deref(), Some("pinky2.l"));
        assert_eq!(canonical("Little2.L").as_deref(), Some("pinky2.l"));
        assert_eq!(canonical("Spine2").as_deref(), Some("chest"));
        assert_eq!(canonical("Hips").as_deref(), Some("hips"));
        assert_eq!(canonical("Root"), None);
        assert_eq!(canonical("Mouth"), None);
    }

    #[test]
    fn bvh_retargets_onto_a_humanoid_with_other_proportions() {
        let motion = parse_bvh(WAVE).unwrap();
        assert_eq!(motion.names.len(), 9);
        assert_eq!(motion.frames.len(), 2);
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let clip = retarget(&motion, &rig, &BTreeMap::new(), "wave").unwrap();
        assert!(clip.channels.len() >= 9);
        let start = layered(&rig, &clip, 0.);
        let x = dir(&rig, &start, "Forearm.L", "Hand.L");
        assert!(x.dot(Vec3::X) > 0.99, "{x}");
        assert!(dir(&rig, &start, "UpperArm.L", "Forearm.L").dot(Vec3::X) > 0.99);
        assert!(dir(&rig, &start, "Thigh.L", "Shin.L").dot(-Vec3::Y) > 0.99);
        let bent = layered(&rig, &clip, 0.5);
        let y = dir(&rig, &bent, "Forearm.L", "Hand.L");
        assert!(y.dot(Vec3::Y) > 0.99, "{y}");
        // Bone lengths come from the target; only the hip height is scaled.
        let len = |p: &[Mat4]| (joint(&rig, p, "Hand.L") - joint(&rig, p, "Forearm.L")).length();
        assert!((len(&start) - len(&bent)).abs() < 1e-4);
        let drop = joint(&rig, &start, "Hips").y - joint(&rig, &bent, "Hips").y;
        assert!((drop - 10. * 0.85 / 90.).abs() < 0.003, "{drop}");
        let side = joint(&rig, &start, "Hips").x - joint(&rig, &bent, "Hips").x;
        assert!(side.abs() < 1e-5);
    }

    #[test]
    fn malformed_bvh_is_rejected() {
        assert!(parse_bvh("").is_err());
        assert!(parse_bvh(&WAVE.replace("Frames: 2", "Frames: 3")).is_err());
        assert!(parse_bvh(&WAVE.replace("5 80 3", "5 NaN 3")).is_err());
        assert!(parse_bvh(&WAVE.replace("Frame Time: 0.5", "Frame Time: 0")).is_err());
        assert!(parse_bvh(&WAVE.replace("OFFSET 28 0 0", "OFFSET 28 0")).is_err());
    }

    #[test]
    fn gltf_clip_retargets_onto_itself_without_drift() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let motion = from_skinned(&rig, "Walk").unwrap();
        let clip = retarget(&motion, &rig, &BTreeMap::new(), "walk").unwrap();
        assert!(clip.channels.len() >= 40);
        let walk = rig
            .clips
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case("walk"))
            .unwrap();
        for t in [0.1, 0.3, 0.7] {
            let (tr, ro, sc) = rig.sample_local_pose(walk, t);
            let original = rig.build_skin_matrices(&tr, &ro, &sc);
            let copy = layered(&rig, &clip, t);
            for name in ["Hand.L", "Foot.R", "Head", "Index3.R"] {
                let d = (joint(&rig, &original, name) - joint(&rig, &copy, name)).length();
                assert!(d < 4e-3, "{name} at {t}: {d}");
            }
        }
    }

    #[test]
    fn bundled_source_loads_by_uri() {
        let elias = SkinnedAsset::load_character("builtin://elias").unwrap();
        let clip = load_clip("builtin://mara", "Fear", &elias, &BTreeMap::new()).unwrap();
        assert!(
            clip.duration > 0.5
                && clip
                    .channels
                    .iter()
                    .all(|c| c.bone_index < elias.bones.len())
        );
        assert!(load_clip("builtin://mara", "Missing", &elias, &BTreeMap::new()).is_err());
    }
}
