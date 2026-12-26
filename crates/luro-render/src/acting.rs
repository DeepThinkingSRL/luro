//! Applies optional acting tracks to a sampled skeleton: retargeted motion layers, two-bone
//! limb IK with pole, moving contacts and planting, finger grip, gaze and face shapes.
//! Bones are found by name (LuRo humanoids use `UpperArm.L`, `Forearm.L`, `Hand.L`, ...;
//! Mixamo-style `LeftArm`, `LeftForeArm`, ... also match). A missing bone disables only the
//! feature that needs it, and [`SkinnedAsset::check_acting`] reports it before playback.
use crate::grasp::{HandGrasp, WRIST_LIMIT};
use crate::morph::FaceMorphs;
use crate::skeleton::{AnimationClip, SkinnedAsset};
use glam::{EulerRot, Mat4, Quat, Vec3};
use luro_core::acting::{ActingTrack, Anchor, FaceWeights, GraspSample, Limb, MotionKey};

/// Name without namespace prefixes such as `mixamorig:`, lowercase.
pub(crate) fn norm(name: &str) -> String {
    name.rsplit([':', '|'])
        .next()
        .unwrap_or(name)
        .to_ascii_lowercase()
}

pub(crate) const DIGITS: [(&str, &str); 5] = [
    ("index", "index"),
    ("middle", "middle"),
    ("ring", "ring"),
    ("little", "pinky"),
    ("thumb", "thumb"),
];

/// A local pose with cached globals, edited one bone at a time.
pub(crate) struct Pose<'a> {
    rig: &'a SkinnedAsset,
    pub(crate) t: Vec<Vec3>,
    pub(crate) r: Vec<Quat>,
    pub(crate) s: Vec<Vec3>,
    pub(crate) global: Vec<Mat4>,
    rest: Vec<Quat>,
}

impl<'a> Pose<'a> {
    pub(crate) fn new(rig: &'a SkinnedAsset, (t, r, s): LocalPose) -> Self {
        let mut rest = vec![Quat::IDENTITY; rig.bones.len()];
        for (i, b) in rig.bones.iter().enumerate() {
            let parent = b
                .parent
                .filter(|&p| p < i)
                .map_or(Quat::IDENTITY, |p| rest[p]);
            rest[i] = (parent * b.rest_rotation).normalize();
        }
        let mut pose = Self {
            rig,
            t,
            r,
            s,
            global: vec![Mat4::IDENTITY; rig.bones.len()],
            rest,
        };
        pose.refresh();
        pose
    }
    pub(crate) fn refresh(&mut self) {
        for i in 0..self.global.len() {
            let local = Mat4::from_scale_rotation_translation(self.s[i], self.r[i], self.t[i]);
            self.global[i] = match self.rig.bones[i].parent {
                Some(p) if p < i => self.global[p] * local,
                _ => local,
            };
        }
    }
    pub(crate) fn pos(&self, i: usize) -> Vec3 {
        self.global[i].w_axis.truncate()
    }
    pub(crate) fn rot(&self, i: usize) -> Quat {
        self.global[i].to_scale_rotation_translation().1
    }
    fn parent_rot(&self, i: usize) -> Quat {
        self.rig.bones[i]
            .parent
            .filter(|&p| p < i)
            .map_or(Quat::IDENTITY, |p| self.rot(p))
    }
    /// Applies a rig-space rotation to bone `i` (children follow).
    pub(crate) fn turn(&mut self, i: usize, delta: Quat) {
        let p = self.parent_rot(i);
        self.r[i] = (p.inverse() * delta * p * self.r[i]).normalize();
        self.refresh();
    }
    pub(crate) fn set_rot(&mut self, i: usize, global: Quat) {
        self.r[i] = (self.parent_rot(i).inverse() * global).normalize();
        self.refresh();
    }
    /// Moves bone `i` by a rig-space offset (children follow).
    pub(crate) fn translate(&mut self, i: usize, delta: Vec3) {
        let parent = self.rig.bones[i]
            .parent
            .filter(|&p| p < i)
            .map_or(Mat4::IDENTITY, |p| self.global[p]);
        self.t[i] += parent.inverse().transform_vector3(delta);
        self.refresh();
    }
    /// Rest-relative forward axis of bone `i` (rigs face +Z).
    pub(crate) fn forward(&self, i: usize) -> Vec3 {
        (self.rot(i) * self.rest[i].inverse() * Vec3::Z).normalize_or_zero()
    }

    /// Analytic two-bone IK: the end joint reaches `target` (clamped to the chain length),
    /// the middle joint bends toward `pole`, and the end bone keeps its animated orientation.
    pub(crate) fn two_bone(
        &mut self,
        [a, b, c]: [usize; 3],
        target: Vec3,
        pole: Option<Vec3>,
        weight: f32,
    ) {
        let (pa, pb, pc) = (self.pos(a), self.pos(b), self.pos(c));
        let (l1, l2) = ((pb - pa).length(), (pc - pb).length());
        let (Some(axis), Some(upper)) = ((target - pa).try_normalize(), (pb - pa).try_normalize())
        else {
            return;
        };
        if l1 < 1e-5 || l2 < 1e-5 {
            return;
        }
        let end = self.rot(c);
        let dist = (target - pa)
            .length()
            .clamp((l1 - l2).abs() + 1e-4, l1 + l2 - 1e-4);
        let hint = pole.unwrap_or(pb) - pa;
        let bend = (hint - axis * hint.dot(axis))
            .try_normalize()
            .unwrap_or_else(|| axis.any_orthonormal_vector());
        let cos = ((l1 * l1 + dist * dist - l2 * l2) / (2. * l1 * dist)).clamp(-1., 1.);
        let joint = pa + (axis * cos + bend * (1. - cos * cos).max(0.).sqrt()) * l1;
        let Some(want) = (joint - pa).try_normalize() else {
            return;
        };
        self.turn(
            a,
            Quat::IDENTITY.slerp(Quat::from_rotation_arc(upper, want), weight),
        );
        let (pb, pc) = (self.pos(b), self.pos(c));
        if let (Some(from), Some(to)) = (
            (pc - pb).try_normalize(),
            (pa + axis * dist - pb).try_normalize(),
        ) {
            self.turn(
                b,
                Quat::IDENTITY.slerp(Quat::from_rotation_arc(from, to), weight),
            );
        }
        let now = self.rot(c);
        self.set_rot(c, now.slerp(end, weight));
    }

    /// Curls the fingers of `hand` toward the palm by `amount` (0 to 1).
    fn grip(&mut self, left: bool, amount: f32) {
        let (s, side) = if left {
            (".l", "left")
        } else {
            (".r", "right")
        };
        let find = |digit: (&str, &str), k: u32| {
            let names = [
                format!("{}{k}{s}", digit.0),
                format!("{side}hand{}{k}", digit.1),
            ];
            names
                .iter()
                .find_map(|n| self.rig.bones.iter().position(|b| norm(&b.name) == *n))
        };
        let (Some(thumb), Some(little), Some(m1), Some(m2)) = (
            find(DIGITS[4], 1),
            find(DIGITS[3], 1).or_else(|| find(DIGITS[2], 1)),
            find(DIGITS[1], 1).or_else(|| find(DIGITS[0], 1)),
            find(DIGITS[1], 2).or_else(|| find(DIGITS[0], 2)),
        ) else {
            return;
        };
        // Mirrored hands flip handedness, so the palm normal changes sign per side.
        let finger = self.pos(m2) - self.pos(m1);
        let across = self.pos(thumb) - self.pos(little);
        let Some(palm) = (finger.cross(across) * if left { 1. } else { -1. }).try_normalize()
        else {
            return;
        };
        for digit in DIGITS {
            let share = if digit.0 == "thumb" { 0.5 } else { 1. };
            let (Some(first), Some(second)) = (find(digit, 1), find(digit, 2)) else {
                continue;
            };
            let Some(axis) = (self.pos(second) - self.pos(first))
                .cross(palm)
                .try_normalize()
            else {
                continue;
            };
            for (k, angle) in [(1, 1.0f32), (2, 1.25), (3, 0.9)] {
                if let Some(i) = find(digit, k) {
                    self.turn(i, Quat::from_axis_angle(axis, angle * amount * share));
                }
            }
        }
    }

    /// Blends the fingers toward a solved handle grasp, then orients the wrist about its
    /// joint (the IK wrist position is kept). `up` is world up in rig space.
    fn grasp(&mut self, g: &HandGrasp, s: &GraspSample, up: Vec3) {
        let close = (s.blend * s.amount).clamp(0., 1.);
        for (n, d) in g.digits.iter().enumerate() {
            let w = if n == 4 {
                close * s.thumb.clamp(0., 1.)
            } else {
                close
            };
            for (&i, &q) in d.joints.iter().zip(&d.targets) {
                self.r[i] = self.r[i].slerp(q, w).normalize();
            }
        }
        self.refresh();
        if s.upright <= 0. && s.wrist == [0.; 3] {
            return;
        }
        let hand = g.hand;
        let socket_in_hand = self.rest[hand].inverse() * Quat::from_mat4(&g.socket_bind);
        let current = self.rot(hand);
        let socket = current * socket_in_hand;
        let aligned = Quat::from_rotation_arc((socket * Vec3::Y).normalize(), up) * socket;
        let [yaw, pitch, roll] = s.wrist.map(f32::to_radians);
        let want = socket.slerp(aligned, s.upright.clamp(0., 1.))
            * Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll);
        let mut wanted = (want * socket_in_hand.inverse()).normalize();
        if let Some(fore) = self.rig.bones[hand].parent.filter(|&p| p < hand) {
            // Straight-wrist orientation for the current forearm, and the hand axis.
            let base = self.rot(fore) * self.rest[fore].inverse() * self.rest[hand];
            let axis = (socket_in_hand * Vec3::Y).normalize();
            let bend = |q: Quat| (base * axis).angle_between(q * axis);
            let max = WRIST_LIMIT.max(bend(current));
            let angle = bend(wanted);
            if angle > max {
                let arc = Quat::from_rotation_arc(base * axis, (wanted * axis).normalize());
                wanted =
                    (Quat::IDENTITY.slerp(arc, max / angle) * arc.inverse() * wanted).normalize();
            }
        }
        self.set_rot(hand, current.slerp(wanted, s.blend.clamp(0., 1.)));
    }

    /// Turns neck, head and eyes toward `target`, limited to natural angles.
    fn gaze(&mut self, target: Vec3, weight: f32) {
        let Some(head) = self.rig.bone(&["head"]) else {
            return;
        };
        let aim = |p: &Self, eye: usize, limit: f32, share: f32| -> Option<Quat> {
            let want = (target - p.pos(eye)).try_normalize()?;
            let (axis, angle) = Quat::from_rotation_arc(p.forward(eye), want).to_axis_angle();
            axis.is_finite()
                .then(|| Quat::from_axis_angle(axis, angle.min(limit) * share * weight))
        };
        if let Some(neck) = self.rig.bone(&["neck"]) {
            if let Some(q) = aim(self, head, 75f32.to_radians(), 0.35) {
                self.turn(neck, q);
            }
        }
        if let Some(q) = aim(self, head, 75f32.to_radians(), 1.) {
            self.turn(head, q);
        }
        for names in [["eye.l", "lefteye"], ["eye.r", "righteye"]] {
            if let Some(eye) = self.rig.bone(&names) {
                if let Some(q) = aim(self, eye, 30f32.to_radians(), 1.) {
                    self.turn(eye, q);
                }
            }
        }
    }
}

impl SkinnedAsset {
    fn bone(&self, names: &[&str]) -> Option<usize> {
        names
            .iter()
            .find_map(|n| self.bones.iter().position(|b| norm(&b.name) == *n))
    }

    /// Upper, middle and end bones of a limb, connected parent to child.
    pub(crate) fn chain(&self, limb: Limb) -> Option<[usize; 3]> {
        let (s, side) = if limb.is_left() {
            (".l", "left")
        } else {
            (".r", "right")
        };
        let names: [[String; 3]; 3] = if limb.is_arm() {
            [
                [
                    format!("upperarm{s}"),
                    format!("{side}arm"),
                    format!("{side}upperarm"),
                ],
                [
                    format!("forearm{s}"),
                    format!("{side}forearm"),
                    format!("{side}lowerarm"),
                ],
                [
                    format!("hand{s}"),
                    format!("{side}hand"),
                    format!("{side}wrist"),
                ],
            ]
        } else {
            [
                [
                    format!("thigh{s}"),
                    format!("{side}upleg"),
                    format!("{side}upperleg"),
                ],
                [
                    format!("shin{s}"),
                    format!("{side}leg"),
                    format!("{side}lowerleg"),
                ],
                [
                    format!("foot{s}"),
                    format!("{side}foot"),
                    format!("{side}ankle"),
                ],
            ]
        };
        let find = |c: &[String; 3]| {
            c.iter()
                .find_map(|n| self.bones.iter().position(|b| norm(&b.name) == *n))
        };
        let (a, b, c) = (find(&names[0])?, find(&names[1])?, find(&names[2])?);
        (self.bones[b].parent == Some(a) && self.bones[c].parent == Some(b)).then_some([a, b, c])
    }
}

/// Mouth width and height factors that face emotions apply on top of the mouth shape.
/// `closure` (0 to 1) keeps emotions from reopening lips a bilabial holds shut.
pub(crate) fn mouth_emotion(f: FaceWeights, closure: f32) -> (f32, f32) {
    let width = 1. + 0.15 * f.smile - 0.08 * f.sad - 0.05 * f.angry + 0.1 * f.fear;
    let height = 1. + 0.8 * f.surprise + 0.3 * f.fear - 0.1 * f.angry;
    (width, height + (1. - height) * closure)
}

fn mix(a: Option<Vec3>, b: Option<Vec3>, u: f32) -> Option<Vec3> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.lerp(b, u)),
        (a, b) => a.or(b),
    }
}

/// Local translations, rotations and scales per bone.
pub type LocalPose = (Vec<Vec3>, Vec<Quat>, Vec<Vec3>);

/// What acting needs from the scene at one timeline time.
pub struct Stage<'a> {
    /// The actor's model matrix (rig space to world).
    pub model: Mat4,
    /// World matrix of another actor or entity at a timeline time.
    pub locate: &'a dyn Fn(&str, f32) -> Option<Mat4>,
    /// Retargeted clip for a motion key, already loaded for this rig.
    pub motion: &'a dyn Fn(&MotionKey) -> Option<&'a AnimationClip>,
}

impl SkinnedAsset {
    /// Body pass. Returns skinning matrices with motion layers, IK, grip and gaze applied.
    pub fn acted_pose(
        &self,
        local: LocalPose,
        acting: &ActingTrack,
        time: f32,
        stage: &Stage<'_>,
    ) -> Vec<Mat4> {
        self.acted_pose_with(local, acting, None, time, stage)
    }

    /// Retargeted motion layers of `acting` at `time`, blended into a local pose.
    fn layer_motions(
        &self,
        acting: &ActingTrack,
        time: f32,
        stage: &Stage<'_>,
        t: &mut [Vec3],
        r: &mut [Quat],
    ) {
        for layer in acting.motions(time) {
            if let Some(clip) = (stage.motion)(layer.key) {
                crate::mocap::blend_layer(
                    clip,
                    layer.seconds,
                    layer.key.looping,
                    layer.weight,
                    t,
                    r,
                );
            }
        }
    }

    /// Like [`Self::acted_pose`], with an optional ground foot lock applied after the motion
    /// layers and before reach IK, so manual reach keys keep the last word.
    pub(crate) fn acted_pose_with(
        &self,
        local: LocalPose,
        acting: &ActingTrack,
        footing: Option<&crate::footing::Footing<'_>>,
        time: f32,
        stage: &Stage<'_>,
    ) -> Vec<Mat4> {
        self.acted_pose_on(local, acting, footing, None, time, stage)
    }

    /// [`Self::acted_pose_with`] with optional terrain adaptation of the foot lock.
    pub(crate) fn acted_pose_on(
        &self,
        local: LocalPose,
        acting: &ActingTrack,
        footing: Option<&crate::footing::Footing<'_>>,
        ground: Option<&crate::ground::Ground<'_>>,
        time: f32,
        stage: &Stage<'_>,
    ) -> Vec<Mat4> {
        self.acted_pose_full(local, acting, footing, ground, None, time, stage)
    }

    /// [`Self::acted_pose_on`] with an optional presence layer: its body offsets are
    /// applied after the motion layers and before footing and reach IK (feet kept where the
    /// animation put them), and its looks run before the acting gaze, scaled by what that
    /// gaze leaves free.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn acted_pose_full(
        &self,
        local: LocalPose,
        acting: &ActingTrack,
        footing: Option<&crate::footing::Footing<'_>>,
        ground: Option<&crate::ground::Ground<'_>>,
        presence: Option<&luro_core::PresenceTrack>,
        time: f32,
        stage: &Stage<'_>,
    ) -> Vec<Mat4> {
        let (mut t, mut r, s) = local;
        if t.len() != self.bones.len() || r.len() != self.bones.len() || s.len() != self.bones.len()
        {
            return self.build_skin_matrices(&t, &r, &s);
        }
        self.layer_motions(acting, time, stage, &mut t, &mut r);
        let to_rig = stage.model.inverse();
        let resolve = |a: &Anchor, at: f32| -> Option<Vec3> {
            let local = Vec3::from_array(a.position);
            let world = match &a.relative_to {
                Some(name) => {
                    let (_, rot, pos) = (stage.locate)(name, at)?.to_scale_rotation_translation();
                    pos + rot * local
                }
                None => local,
            };
            Some(to_rig.transform_point3(world)).filter(|p| p.is_finite())
        };
        let up = to_rig
            .transform_vector3(Vec3::Y)
            .try_normalize()
            .unwrap_or(Vec3::Y);
        let mut pose = Pose::new(self, (t, r, s));
        let presence_bones = presence.map(|_| self.presence_bones());
        if let (Some(p), Some(bones)) = (presence, &presence_bones) {
            let body = p.sample(time).body;
            if !body.is_zero() {
                crate::presence::apply_body(&mut pose, bones, &body);
            }
        }
        if let Some(f) = footing {
            let layers = |t: &mut Vec<Vec3>, r: &mut Vec<Quat>, at: f32| {
                self.layer_motions(acting, at, stage, t, r)
            };
            match ground {
                Some(g) => f.adapt(self, &mut pose, time, stage.model, &layers, g),
                None => f.apply(self, &mut pose, time, stage.model, &layers),
            }
        }
        for limb in Limb::ALL {
            let Some(sample) = acting.reach(limb, time) else {
                continue;
            };
            let Some(chain) = self.chain(limb) else {
                continue;
            };
            let pen = sample.grasp.and_then(|g| g.pen).filter(|_| limb.is_arm());
            let contact = sample
                .grasp
                .and_then(|g| g.contact)
                .filter(|_| limb.is_arm() && pen.is_none());
            if pen.is_none() && contact.is_none() && sample.weight > 1e-4 {
                let target = mix(
                    resolve(&sample.from.target, sample.from_time),
                    resolve(&sample.to.target, sample.to_time),
                    sample.u,
                );
                let pole = mix(
                    sample
                        .from
                        .pole
                        .as_ref()
                        .and_then(|p| resolve(p, sample.from_time)),
                    sample
                        .to
                        .pole
                        .as_ref()
                        .and_then(|p| resolve(p, sample.to_time)),
                    sample.u,
                );
                if let Some(target) = target {
                    pose.two_bone(chain, target, pole, sample.weight.min(1.));
                }
            }
            // Without a grasp the legacy grip runs exactly as before; a grasp fades it out.
            let grasp = sample.grasp.filter(|_| limb.is_arm());
            let blend = grasp.map_or(0., |g| g.blend.min(1.));
            if limb.is_arm() && sample.grip > 1e-4 && blend < 1. {
                pose.grip(limb.is_left(), sample.grip.min(1.) * (1. - blend));
            }
            if let (Some(g), Some(p)) = (grasp, pen) {
                // The target of a pen key is the pen tip; a neighbouring key without a pen
                // only fades the pen pose in or out.
                let at = |k: &luro_core::acting::ReachKey, time: f32| {
                    k.grasp
                        .is_some_and(|x| x.pen.is_some())
                        .then(|| resolve(&k.target, time))
                        .flatten()
                };
                let tip = mix(
                    at(sample.from, sample.from_time),
                    at(sample.to, sample.to_time),
                    sample.u,
                );
                let pole = mix(
                    sample
                        .from
                        .pole
                        .as_ref()
                        .and_then(|q| resolve(q, sample.from_time)),
                    sample
                        .to
                        .pole
                        .as_ref()
                        .and_then(|q| resolve(q, sample.to_time)),
                    sample.u,
                );
                let hand = crate::pen::cached(self, limb.is_left(), p.radius, p.tip);
                if let (Some(tip), Some(hand)) = (tip, hand) {
                    let target = crate::pen::PenTarget {
                        tip,
                        pole,
                        weight: blend * sample.weight.min(1.),
                        close: g.amount,
                        thumb: g.thumb,
                    };
                    crate::pen::apply(&mut pose, self, chain, &hand, &p, &target, to_rig);
                }
            } else if let (Some(g), Some(c)) = (grasp, contact) {
                // The target of a contact key is the socket point; a neighbouring key
                // without a contact only fades the contact pose in or out.
                let at = |k: &luro_core::acting::ReachKey, time: f32| {
                    k.grasp
                        .is_some_and(|x| x.contact.is_some())
                        .then(|| resolve(&k.target, time))
                        .flatten()
                };
                let point = mix(
                    at(sample.from, sample.from_time),
                    at(sample.to, sample.to_time),
                    sample.u,
                );
                let pole = mix(
                    sample
                        .from
                        .pole
                        .as_ref()
                        .and_then(|q| resolve(q, sample.from_time)),
                    sample
                        .to
                        .pole
                        .as_ref()
                        .and_then(|q| resolve(q, sample.to_time)),
                    sample.u,
                );
                let hand = crate::contact::cached(self, limb.is_left(), c.kind, g.radius);
                if let (Some(point), Some(hand)) = (point, hand) {
                    let target = crate::contact::ContactTarget {
                        point,
                        pole,
                        weight: blend * sample.weight.min(1.),
                        close: g.amount,
                        thumb: g.thumb,
                    };
                    crate::contact::apply(&mut pose, self, chain, &hand, &c, &target, to_rig);
                }
            } else if let Some(g) = grasp {
                if let Some(hand) = HandGrasp::solve(self, limb.is_left(), g.radius) {
                    pose.grasp(&hand, &g, up);
                }
            }
        }
        // Authored acting gaze keeps priority: a presence look only uses what it leaves free.
        let free = 1. - acting.gaze(time).map_or(0., |g| g.weight.clamp(0., 1.));
        if let (Some(look), Some(bones)) = (presence.and_then(|p| p.look(time)), &presence_bones) {
            if free > 1e-4 {
                if let Some(target) = resolve(&look.cue.target, time) {
                    crate::presence::apply_look(
                        &mut pose,
                        bones,
                        target,
                        look.eyes * free,
                        look.head * free,
                        look.cue,
                    );
                }
            }
        }
        if let Some(g) = acting.gaze(time).filter(|g| g.weight > 1e-4) {
            if let Some(target) = mix(resolve(g.from, time), resolve(g.to, time), g.u) {
                pose.gaze(target, g.weight.min(1.));
            }
        }
        self.build_skin_matrices(&pose.t, &pose.r, &pose.s)
    }

    /// Face pass on skinning matrices. Returns weights for glTF morph targets.
    pub fn act_face(&self, pose: &mut [Mat4], acting: &ActingTrack, time: f32) -> FaceMorphs {
        let (f, blink, mouth) = (acting.face(time), acting.blink(time), acting.mouth(time));
        self.act_face_with(pose, f, blink, mouth, 0., [0.; 2])
    }

    /// Face pass from explicit inputs. `closure` (0 to 1) keeps emotions from reopening
    /// lips a bilabial holds shut; `eye` is an extra `[yaw, pitch]` in degrees on both eyes.
    pub(crate) fn act_face_with(
        &self,
        pose: &mut [Mat4],
        f: FaceWeights,
        blink: f32,
        mouth: Option<luro_core::acting::MouthShape>,
        closure: f32,
        eye: [f32; 2],
    ) -> FaceMorphs {
        let morphs = FaceMorphs {
            blink,
            smile: f.smile,
            jaw: mouth.map_or(0., |m| m.jaw),
        };
        if f == FaceWeights::default() && blink == 0. && mouth.is_none() && eye == [0.; 2] {
            return morphs;
        }
        // Viseme heights are relative to the bind pose; dialogue playback already closes
        // the mouth to 0.82, so only the ratio is applied here.
        let (mut width, mut height) = mouth.map_or((1., 1.), |m| (m.width, m.height / 0.82));
        let (emotion_width, emotion_height) = mouth_emotion(f, closure);
        width *= emotion_width;
        height *= emotion_height;
        let lift =
            0.002 * f.smile + 0.006 * f.fear + 0.008 * f.surprise - 0.002 * (f.angry + f.sad);
        let brow = 0.34 * f.angry - 0.31 * f.sad - 0.2 * f.fear;
        let open = (1. + 0.15 * (f.surprise + f.fear) - 0.2 * f.angry - 0.1 * f.smile)
            * (1. - 0.93 * blink)
            // Upper lids follow small vertical eye turns.
            * if eye[1] != 0. {
                (1. + 0.02 * eye[1]).clamp(0.8, 1.2)
            } else {
                1.
            };
        for (b, m) in self.bones.iter().zip(pose.iter_mut()) {
            let name = norm(&b.name);
            let delta = match name.as_str() {
                "mouth" => Mat4::from_scale(Vec3::new(width, height, 1.)),
                "eye.l" | "eye.r" | "lefteye" | "righteye" => {
                    let lid = Mat4::from_scale(Vec3::new(1., open, 1.));
                    if eye == [0.; 2] {
                        lid
                    } else {
                        // Bind space is Y up facing +Z: yaw toward the actor's left (+X).
                        Mat4::from_rotation_y(eye[0].to_radians())
                            * Mat4::from_rotation_x(-eye[1].to_radians())
                            * lid
                    }
                }
                "brow.l" | "brow.r" => {
                    let sign = if name.ends_with(".l") { 1. } else { -1. };
                    Mat4::from_translation(Vec3::Y * lift) * Mat4::from_rotation_z(sign * brow)
                }
                _ => continue,
            };
            let pivot = b.inverse_bind_matrix.inverse().transform_point3(Vec3::ZERO);
            *m = *m * Mat4::from_translation(pivot) * delta * Mat4::from_translation(-pivot);
        }
        morphs
    }

    /// Fails when the track needs bones this rig does not have.
    pub fn check_acting(&self, acting: &ActingTrack) -> Result<(), String> {
        for limb in Limb::ALL {
            if acting.reach.iter().any(|k| k.limb == limb) && self.chain(limb).is_none() {
                return Err(format!(
                    "{} has no connected {limb:?} bones for {}",
                    self.name, acting.target
                ));
            }
        }
        for limb in [Limb::LeftArm, Limb::RightArm] {
            let grasps = acting
                .reach
                .iter()
                .any(|k| k.limb == limb && k.grasp.is_some());
            if grasps
                && HandGrasp::solve(self, limb.is_left(), luro_core::acting::HANDLE_RADIUS)
                    .is_none()
            {
                return Err(format!(
                    "{} has no {limb:?} hand and finger bones for grasp",
                    self.name
                ));
            }
        }
        for k in &acting.reach {
            if let Some(p) = k.grasp.and_then(|g| g.pen).filter(|_| k.limb.is_arm()) {
                if crate::pen::cached(self, k.limb.is_left(), p.radius, p.tip).is_none() {
                    return Err(format!(
                        "{} has no {:?} hand and finger bones for a pen grasp",
                        self.name, k.limb
                    ));
                }
            }
        }
        if !acting.gaze.is_empty() && self.bone(&["head"]).is_none() {
            return Err(format!("{} has no Head bone for gaze", self.name));
        }
        let face =
            !acting.visemes.is_empty() || !acting.face.is_empty() || !acting.blinks.is_empty();
        if face && self.bone(&["mouth"]).is_none() {
            return Err(format!(
                "{} has no Mouth bone for face and lip sync",
                self.name
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luro_core::acting::{
        Anchor, Expression, FaceKey, GazeKey, Limb, ReachKey, Viseme, VisemeKey,
    };

    fn rig() -> SkinnedAsset {
        SkinnedAsset::load_character("builtin://mara").unwrap()
    }
    fn rest(rig: &SkinnedAsset) -> LocalPose {
        (
            rig.bones.iter().map(|b| b.rest_translation).collect(),
            rig.bones.iter().map(|b| b.rest_rotation).collect(),
            rig.bones.iter().map(|b| b.rest_scale).collect(),
        )
    }
    fn index(rig: &SkinnedAsset, name: &str) -> usize {
        rig.bones.iter().position(|b| b.name == name).unwrap()
    }
    fn joint(rig: &SkinnedAsset, pose: &[Mat4], name: &str) -> Vec3 {
        let i = index(rig, name);
        pose[i].transform_point3(
            rig.bones[i]
                .inverse_bind_matrix
                .inverse()
                .transform_point3(Vec3::ZERO),
        )
    }
    fn track() -> ActingTrack {
        ActingTrack {
            target: "Mara".into(),
            crossfade: None,
            reach: vec![],
            gaze: vec![],
            face: vec![],
            blinks: vec![],
            visemes: vec![],
            motions: vec![],
        }
    }
    fn key(limb: Limb, time: f32, p: Vec3, rel: Option<&str>) -> ReachKey {
        ReachKey {
            time,
            limb,
            target: Anchor {
                position: p.to_array(),
                relative_to: rel.map(Into::into),
            },
            weight: 1.,
            pole: None,
            grip: 0.,
            plant: false,
            grasp: None,
        }
    }
    fn act(
        rig: &SkinnedAsset,
        a: &ActingTrack,
        time: f32,
        locate: &dyn Fn(&str, f32) -> Option<Mat4>,
    ) -> Vec<Mat4> {
        let stage = Stage {
            model: Mat4::IDENTITY,
            locate,
            motion: &|_| None,
        };
        rig.acted_pose(rest(rig), a, time, &stage)
    }
    fn nowhere(_: &str, _: f32) -> Option<Mat4> {
        None
    }

    #[test]
    fn arm_ik_reaches_targets_and_respects_the_pole() {
        let rig = rig();
        let base = rig.build_skin_matrices(&rest(&rig).0, &rest(&rig).1, &rest(&rig).2);
        let shoulder = joint(&rig, &base, "UpperArm.R");
        let target = joint(&rig, &base, "Hand.R") + Vec3::new(0., 0.25, 0.25);
        let mut a = track();
        a.reach.push(key(Limb::RightArm, 0., target, None));
        let pose = act(&rig, &a, 0., &nowhere);
        assert!((joint(&rig, &pose, "Hand.R") - target).length() < 1e-3);
        let len =
            |p: &[Mat4]| (joint(&rig, p, "Forearm.R") - joint(&rig, p, "UpperArm.R")).length();
        assert!((len(&pose) - len(&base)).abs() < 1e-4);
        assert_eq!(joint(&rig, &pose, "Hand.L"), joint(&rig, &base, "Hand.L"));
        let mut elbow = |z: f32| {
            a.reach[0].pole = Some(Anchor {
                position: (shoulder + Vec3::Z * z).to_array(),
                relative_to: None,
            });
            joint(&rig, &act(&rig, &a, 0., &nowhere), "Forearm.R").z
        };
        assert!(elbow(-1.) < elbow(1.) - 0.05);
        let far = shoulder + Vec3::new(0., 0., 2.);
        let mut b = track();
        b.reach.push(key(Limb::RightArm, 0., far, None));
        let stretched = act(&rig, &b, 0., &nowhere);
        let reach = joint(&rig, &stretched, "Hand.R") - shoulder;
        assert!(reach.normalize().dot(Vec3::Z) > 0.999 && reach.is_finite());
        assert!(stretched == act(&rig, &b, 0., &nowhere));
    }

    #[test]
    fn contacts_follow_moving_objects_and_planted_feet_stay() {
        let rig = rig();
        let cup = |t: f32| Vec3::new(-0.3 + 0.1 * t, 0.35, 0.3);
        let step = |t: f32| Vec3::new(0.12 + 0.05 * t, -0.70, 0.08);
        let locate = |name: &str, t: f32| match name {
            "Cup" => Some(Mat4::from_translation(cup(t))),
            "Step" => Some(Mat4::from_translation(step(t))),
            _ => None,
        };
        let mut a = track();
        a.reach
            .push(key(Limb::RightArm, 0., Vec3::ZERO, Some("Cup")));
        let mut foot = key(Limb::LeftLeg, 0., Vec3::ZERO, Some("Step"));
        foot.plant = true;
        a.reach.push(foot);
        for t in [0., 1.] {
            let pose = act(&rig, &a, t, &locate);
            assert!(
                (joint(&rig, &pose, "Hand.R") - cup(t)).length() < 1e-3,
                "hand at {t}"
            );
            assert!(
                (joint(&rig, &pose, "Foot.L") - step(0.)).length() < 1e-3,
                "foot at {t}"
            );
        }
    }

    #[test]
    fn grip_curls_fingers_toward_the_palm() {
        let rig = rig();
        let base = rig.build_skin_matrices(&rest(&rig).0, &rest(&rig).1, &rest(&rig).2);
        let mut a = track();
        let mut k = key(Limb::RightArm, 0., Vec3::ZERO, None);
        k.weight = 0.;
        k.grip = 1.;
        a.reach.push(k);
        let pose = act(&rig, &a, 0., &nowhere);
        assert_eq!(joint(&rig, &pose, "Hand.R"), joint(&rig, &base, "Hand.R"));
        let tip = |p: &[Mat4]| joint(&rig, p, "Index3.R").x.abs();
        assert!(
            tip(&pose) < tip(&base) - 0.005,
            "{} {}",
            tip(&pose),
            tip(&base)
        );
        let lengths =
            |p: &[Mat4]| (joint(&rig, p, "Index3.R") - joint(&rig, p, "Index2.R")).length();
        assert!((lengths(&pose) - lengths(&base)).abs() < 1e-4);
    }

    #[test]
    fn gaze_turns_neck_and_head_toward_the_target() {
        let rig = rig();
        let base = rig.build_skin_matrices(&rest(&rig).0, &rest(&rig).1, &rest(&rig).2);
        let head = joint(&rig, &base, "Head");
        let target = head + Vec3::new(0.5, 0.2, 1.);
        let mut a = track();
        a.gaze.push(GazeKey {
            time: 0.,
            target: Anchor {
                position: target.to_array(),
                relative_to: None,
            },
            weight: 1.,
        });
        let pose = act(&rig, &a, 0., &nowhere);
        let forward = |p: &[Mat4]| {
            let i = index(&rig, "Head");
            let (_, r, _) = p[i].to_scale_rotation_translation();
            (r * Vec3::Z).normalize()
        };
        let want = (target - head).normalize();
        assert!(
            forward(&pose).dot(want) > 0.99,
            "{}",
            forward(&pose).dot(want)
        );
        assert!(forward(&base).dot(want) < 0.95);
        let neck = index(&rig, "Neck");
        assert!(pose[neck] != base[neck]);
        a.gaze[0].weight = 0.;
        assert!(act(&rig, &a, 0., &nowhere) == base);
    }

    #[test]
    fn face_visemes_blinks_and_morph_weights() {
        let rig = rig();
        let mut a = track();
        a.visemes = vec![
            VisemeKey {
                time: 0.,
                viseme: Viseme::A,
                weight: 1.,
            },
            VisemeKey {
                time: 1.,
                viseme: Viseme::Mbp,
                weight: 1.,
            },
        ];
        a.blinks = vec![2.];
        a.face = vec![FaceKey {
            time: 0.,
            expression: Expression::Smile,
            weight: 1.,
        }];
        let mouth = index(&rig, "Mouth");
        let eye = index(&rig, "Eye.L");
        let sample = |t: f32| {
            let mut pose = act(&rig, &a, t, &nowhere);
            let morphs = rig.act_face(&mut pose, &a, t);
            (pose, morphs)
        };
        let (open, open_m) = sample(0.5);
        let (closed, closed_m) = sample(1.5);
        let (blink, blink_m) = sample(2.);
        assert!(open[mouth].y_axis.length() > closed[mouth].y_axis.length() * 3.);
        assert!(open_m.jaw > 0.9 && closed_m.jaw < 0.05 && open_m.smile == 1.);
        assert!(blink[eye].y_axis.length() < 0.2 && blink_m.blink == 1.);
        assert!(open[eye].y_axis.length() > 0.5);
        assert!(rig
            .act_face(&mut act(&rig, &track(), 0.5, &nowhere), &track(), 0.5)
            .is_zero());
    }

    #[test]
    fn storyboard_frames_show_acting_and_are_seek_stable() {
        use luro_core::{
            ActorKey, ActorTrack, CinematicKeyframe, EntityBlueprint, MeshComponent, SceneDocument,
            SceneMode,
        };
        let mut doc = SceneDocument::default_starter(SceneMode::D3);
        let mut e = EntityBlueprint::new("Mara");
        e.mesh = Some(MeshComponent::primitive("builtin://mara", [1.; 4]));
        doc.entities.push(e);
        let mut base = luro_core::CinematicTrack::preset_boss_reveal();
        base.keyframes = [0., 2.]
            .map(|time| CinematicKeyframe {
                time,
                camera_pos: [0., 1., 2.4],
                camera_target: [0., 0.9, 0.],
                fov_degrees: 40.,
                weather: None,
                subtitle: String::new(),
            })
            .to_vec();
        base.actors = vec![ActorTrack {
            target: "Mara".into(),
            keys: vec![ActorKey {
                time: 0.,
                position: [0., 0.85, 0.],
                yaw: 0.,
                clip: "Idle".into(),
                speed: 1.,
                ease: false,
            }],
        }];
        doc.cinematic_track = Some(base.clone());
        let plain = crate::movie::storyboard(&doc, &[1.]).unwrap();
        let mut a = track();
        a.reach
            .push(key(Limb::RightArm, 0., Vec3::new(-0.3, 1.9, 0.3), None));
        let mut acted = base;
        acted.acting.push(a);
        doc.cinematic_track = Some(acted);
        crate::movie::validate(&doc).unwrap();
        let raised = crate::movie::storyboard(&doc, &[1.]).unwrap();
        assert_ne!(plain[0], raised[0]);
        let seek = crate::movie::storyboard(&doc, &[1.5, 1.]).unwrap();
        assert_eq!(seek[1], raised[0]);
    }

    #[test]
    fn missing_bones_are_reported() {
        let hero = SkinnedAsset::procedural_rigged_hero();
        let mut a = track();
        assert!(hero.check_acting(&a).is_ok());
        a.reach.push(key(Limb::LeftLeg, 0., Vec3::ZERO, None));
        assert!(hero.check_acting(&a).is_err());
        assert!(rig().check_acting(&a).is_ok());
        a.reach.clear();
        a.visemes.push(VisemeKey {
            time: 0.,
            viseme: Viseme::O,
            weight: 1.,
        });
        assert!(hero.check_acting(&a).is_err());
        assert!(rig().check_acting(&a).is_ok());
    }
}
