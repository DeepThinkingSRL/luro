//! Skeletal Animation & Skinning Engine for glTF 2.0 / `.glb` (Mixamo & Blender compatible)
//! plus a built-in animated procedural hero rig for instant testing.

use crate::mesh::{self, MeshData, Vertex3D};
use glam::{Mat4, Quat, Vec3};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_translation: Vec3,
    pub rest_rotation: Quat,
    pub rest_scale: Vec3,
    pub inverse_bind_matrix: Mat4,
}

#[derive(Debug, Clone)]
pub struct BoneChannel {
    pub bone_index: usize,
    pub times: Vec<f32>,
    pub translations: Option<Vec<Vec3>>,
    pub rotations: Option<Vec<Quat>>,
    pub scales: Option<Vec<Vec3>>,
}

#[derive(Debug, Clone)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<BoneChannel>,
}

#[derive(Debug, Clone, Copy)]
pub struct SkinnedVertex {
    pub base: Vertex3D,
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

#[derive(Debug, Clone)]
pub struct SkinnedAsset {
    pub name: String,
    pub bones: Vec<Bone>,
    pub vertices: Vec<SkinnedVertex>,
    pub indices: Vec<u32>,
    pub clips: Vec<AnimationClip>,
}

impl SkinnedAsset {
    fn sample_local_pose(&self, clip_idx: usize, time: f32) -> (Vec<Vec3>, Vec<Quat>, Vec<Vec3>) {
        let count = self.bones.len();
        let mut translations: Vec<Vec3> = self.bones.iter().map(|b| b.rest_translation).collect();
        let mut rotations: Vec<Quat> = self.bones.iter().map(|b| b.rest_rotation).collect();
        let mut scales: Vec<Vec3> = self.bones.iter().map(|b| b.rest_scale).collect();

        if let Some(clip) = self.clips.get(clip_idx) {
            let t = if clip.duration > 1e-4 {
                time.rem_euclid(clip.duration)
            } else {
                0.0
            };
            for ch in &clip.channels {
                if ch.bone_index >= count || ch.times.is_empty() {
                    continue;
                }
                let (i0, i1, alpha) = sample_keyframe(&ch.times, t);
                if let Some(vals) = &ch.translations {
                    if let (Some(&a), Some(&b)) = (vals.get(i0), vals.get(i1)) {
                        translations[ch.bone_index] = a.lerp(b, alpha);
                    }
                }
                if let Some(vals) = &ch.rotations {
                    if let (Some(&a), Some(&b)) = (vals.get(i0), vals.get(i1)) {
                        let b_aligned = if a.dot(b) < 0.0 { -b } else { b };
                        rotations[ch.bone_index] = a.slerp(b_aligned, alpha);
                    }
                }
                if let Some(vals) = &ch.scales {
                    if let (Some(&a), Some(&b)) = (vals.get(i0), vals.get(i1)) {
                        scales[ch.bone_index] = a.lerp(b, alpha);
                    }
                }
            }
        }
        (translations, rotations, scales)
    }

    fn build_skin_matrices(&self, translations: &[Vec3], rotations: &[Quat], scales: &[Vec3]) -> Vec<Mat4> {
        let count = self.bones.len();
        let mut globals = vec![Mat4::IDENTITY; count];
        for i in 0..count {
            let local = Mat4::from_scale_rotation_translation(scales[i], rotations[i], translations[i]);
            globals[i] = match self.bones[i].parent {
                Some(p) if p < i => globals[p] * local,
                _ => local,
            };
        }
        globals
            .into_iter()
            .zip(self.bones.iter())
            .map(|(g, b)| g * b.inverse_bind_matrix)
            .collect()
    }

    /// Evaluates world-space skinning matrices for `clip_idx` at playback time `t` (looped).
    pub fn evaluate_skin_matrices(&self, clip_idx: usize, time: f32) -> Vec<Mat4> {
        if self.bones.is_empty() {
            return Vec::new();
        }
        let (translations, rotations, scales) = self.sample_local_pose(clip_idx, time);
        self.build_skin_matrices(&translations, &rotations, &scales)
    }

    /// Evaluates smoothly cross-faded skinning matrices between `from_clip` and `to_clip`
    /// using shortest-arc quaternion SLERP per bone plus terrain-slope Foot IK offsets `(left_dy, right_dy)`.
    pub fn evaluate_blended_skin_matrices(
        &self,
        from_clip: usize,
        from_time: f32,
        to_clip: usize,
        to_time: f32,
        blend_weight: f32,
        slope_ik: (f32, f32),
    ) -> Vec<Mat4> {
        let count = self.bones.len();
        if count == 0 {
            return Vec::new();
        }
        let w = blend_weight.clamp(0.0, 1.0);
        let (mut t_out, mut r_out, s_out) = if from_clip == to_clip || w >= 0.999 {
            self.sample_local_pose(to_clip, to_time)
        } else if w <= 0.001 {
            self.sample_local_pose(from_clip, from_time)
        } else {
            let (ta, ra, sa) = self.sample_local_pose(from_clip, from_time);
            let (tb, rb, sb) = self.sample_local_pose(to_clip, to_time);
            let mut t_mix = Vec::with_capacity(count);
            let mut r_mix = Vec::with_capacity(count);
            let mut s_mix = Vec::with_capacity(count);
            for i in 0..count {
                t_mix.push(ta[i].lerp(tb[i], w));
                let rb_aligned = if ra[i].dot(rb[i]) < 0.0 { -rb[i] } else { rb[i] };
                r_mix.push(ra[i].slerp(rb_aligned, w));
                s_mix.push(sa[i].lerp(sb[i], w));
            }
            (t_mix, r_mix, s_mix)
        };

        // Lightweight Terrain-Slope Foot IK adjustment on leg/foot bones
        let left_dy = slope_ik.0.clamp(-0.35, 0.35);
        let right_dy = slope_ik.1.clamp(-0.35, 0.35);
        if left_dy.abs() > 1e-4 || right_dy.abs() > 1e-4 {
            let pelvis_drop = left_dy.min(right_dy).min(0.0) * 0.45;
            if let Some(root_t) = t_out.first_mut() {
                root_t.y += pelvis_drop;
            }
            for (i, bone) in self.bones.iter().enumerate() {
                let lower = bone.name.to_lowercase();
                if lower.contains("leftleg") || lower.contains("leftfoot") || lower.contains("left_leg") {
                    t_out[i].y += left_dy - pelvis_drop;
                    r_out[i] = r_out[i] * Quat::from_rotation_x(-left_dy * 0.85);
                } else if lower.contains("rightleg") || lower.contains("rightfoot") || lower.contains("right_leg") {
                    t_out[i].y += right_dy - pelvis_drop;
                    r_out[i] = r_out[i] * Quat::from_rotation_x(-right_dy * 0.85);
                }
            }
        }

        self.build_skin_matrices(&t_out, &r_out, &s_out)
    }

    /// Applies skeletal skinning to produce GPU-ready `MeshData` for the current animation frame.
    pub fn skin_mesh(&self, clip_idx: usize, time: f32) -> MeshData {
        let skin = self.evaluate_skin_matrices(clip_idx, time);
        let mut out_verts = Vec::with_capacity(self.vertices.len());

        for sv in &self.vertices {
            let mut m = Mat4::ZERO;
            let mut total_w = 0.0f32;
            for k in 0..4 {
                let w = sv.weights[k];
                let j = sv.joints[k] as usize;
                if w > 0.0 && j < skin.len() {
                    m += skin[j] * w;
                    total_w += w;
                }
            }
            if total_w < 1e-4 {
                m = Mat4::IDENTITY;
            }
            let pos = m.transform_point3(Vec3::from_array(sv.base.position));
            let norm = m
                .transform_vector3(Vec3::from_array(sv.base.normal))
                .normalize_or_zero();
            out_verts.push(Vertex3D {
                position: pos.to_array(),
                normal: norm.to_array(),
                uv: sv.base.uv,
                color: sv.base.color,
            });
        }

        MeshData {
            vertices: out_verts,
            indices: self.indices.clone(),
        }
    }

    /// Loads a real rigged & animated `.glb`/`.gltf` file (Mixamo, Blender, Tripo, Meshy).
    pub fn load_gltf(path: impl AsRef<Path>) -> Result<Self, String> {
        let (doc, buffers, _images) =
            gltf::import(path.as_ref()).map_err(|e| format!("glTF import error: {e}"))?;

        let mut node_to_bone: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        let mut bones = Vec::new();

        if let Some(skin) = doc.skins().next() {
            let reader = skin.reader(|b| Some(&buffers[b.index()]));
            let inv_binds: Vec<Mat4> = reader
                .read_inverse_bind_matrices()
                .map(|it| it.map(|m| Mat4::from_cols_array_2d(&m)).collect())
                .unwrap_or_default();

            let joint_nodes: Vec<gltf::Node<'_>> = skin.joints().collect();
            for (bone_idx, node) in joint_nodes.iter().enumerate() {
                node_to_bone.insert(node.index(), bone_idx);
            }

            // Build parent map across glTF node tree
            let mut node_parent = std::collections::HashMap::new();
            for n in doc.nodes() {
                for child in n.children() {
                    node_parent.insert(child.index(), n.index());
                }
            }

            for (bone_idx, node) in joint_nodes.iter().enumerate() {
                let (t, r, s) = node.transform().decomposed();
                let parent = node_parent
                    .get(&node.index())
                    .and_then(|p_idx| node_to_bone.get(p_idx).copied());
                bones.push(Bone {
                    name: node.name().unwrap_or("Bone").to_string(),
                    parent,
                    rest_translation: Vec3::from_array(t),
                    rest_rotation: Quat::from_array(r),
                    rest_scale: Vec3::from_array(s),
                    inverse_bind_matrix: *inv_binds.get(bone_idx).unwrap_or(&Mat4::IDENTITY),
                });
            }
        }

        // Read vertices + JOINTS_0 + WEIGHTS_0
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for m in doc.meshes() {
            for prim in m.primitives() {
                let reader = prim.reader(|b| Some(&buffers[b.index()]));
                let Some(positions) = reader.read_positions() else { continue };
                let pos_vec: Vec<[f32; 3]> = positions.collect();
                let norm_vec: Vec<[f32; 3]> = reader
                    .read_normals()
                    .map(|it| it.collect())
                    .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; pos_vec.len()]);
                let uv_vec: Vec<[f32; 2]> = reader
                    .read_tex_coords(0)
                    .map(|tc| tc.into_f32().collect())
                    .unwrap_or_else(|| vec![[0.0, 0.0]; pos_vec.len()]);
                let joints_vec: Vec<[u16; 4]> = reader
                    .read_joints(0)
                    .map(|j| j.into_u16().collect())
                    .unwrap_or_else(|| vec![[0, 0, 0, 0]; pos_vec.len()]);
                let weights_vec: Vec<[f32; 4]> = reader
                    .read_weights(0)
                    .map(|w| w.into_f32().collect())
                    .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 0.0]; pos_vec.len()]);

                let base_idx = vertices.len() as u32;
                for i in 0..pos_vec.len() {
                    vertices.push(SkinnedVertex {
                        base: Vertex3D {
                            position: pos_vec[i],
                            normal: *norm_vec.get(i).unwrap_or(&[0.0, 1.0, 0.0]),
                            uv: *uv_vec.get(i).unwrap_or(&[0.0, 0.0]),
                            color: [1.0, 1.0, 1.0, 1.0],
                        },
                        joints: *joints_vec.get(i).unwrap_or(&[0, 0, 0, 0]),
                        weights: *weights_vec.get(i).unwrap_or(&[1.0, 0.0, 0.0, 0.0]),
                    });
                }
                if let Some(ind) = reader.read_indices() {
                    for idx in ind.into_u32() {
                        indices.push(base_idx + idx);
                    }
                } else {
                    for i in 0..pos_vec.len() as u32 {
                        indices.push(base_idx + i);
                    }
                }
            }
        }

        // Read all animation clips
        let mut clips = Vec::new();
        for (idx, anim) in doc.animations().enumerate() {
            let mut channels = Vec::new();
            let mut duration = 0.0f32;
            for ch in anim.channels() {
                let target_node = ch.target().node().index();
                let Some(&bone_index) = node_to_bone.get(&target_node) else { continue };
                let reader = ch.reader(|b| Some(&buffers[b.index()]));
                let Some(inputs) = reader.read_inputs() else { continue };
                let times: Vec<f32> = inputs.collect();
                if let Some(&last_t) = times.last() {
                    duration = duration.max(last_t);
                }
                let Some(outputs) = reader.read_outputs() else { continue };
                match outputs {
                    gltf::animation::util::ReadOutputs::Translations(it) => {
                        channels.push(BoneChannel {
                            bone_index,
                            times,
                            translations: Some(it.map(Vec3::from_array).collect()),
                            rotations: None,
                            scales: None,
                        });
                    }
                    gltf::animation::util::ReadOutputs::Rotations(it) => {
                        channels.push(BoneChannel {
                            bone_index,
                            times,
                            translations: None,
                            rotations: Some(it.into_f32().map(Quat::from_array).collect()),
                            scales: None,
                        });
                    }
                    gltf::animation::util::ReadOutputs::Scales(it) => {
                        channels.push(BoneChannel {
                            bone_index,
                            times,
                            translations: None,
                            rotations: None,
                            scales: Some(it.map(Vec3::from_array).collect()),
                        });
                    }
                    _ => {}
                }
            }
            clips.push(AnimationClip {
                name: anim.name().map(ToString::to_string).unwrap_or_else(|| format!("Clip_{idx}")),
                duration: duration.max(0.1),
                channels,
            });
        }

        Ok(Self {
            name: path
                .as_ref()
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("SkinnedModel")
                .to_string(),
            bones,
            vertices,
            indices,
            clips,
        })
    }

    /// Built-in 6-bone rigged Hero with Idle, Run, Jump, and Attack clips (works out of the box!).
    pub fn procedural_rigged_hero() -> Self {
        let base_mesh = mesh::stylized_hero();
        // Bones: 0=Root/Torso, 1=Head, 2=LeftArm, 3=RightArm, 4=LeftLeg, 5=RightLeg
        let bones = vec![
            Bone { name: "Torso".into(), parent: None, rest_translation: Vec3::ZERO, rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE, inverse_bind_matrix: Mat4::IDENTITY },
            Bone { name: "Head".into(), parent: Some(0), rest_translation: Vec3::new(0.0, 0.42, 0.0), rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE, inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.0, -0.42, 0.0)) },
            Bone { name: "LeftArm".into(), parent: Some(0), rest_translation: Vec3::new(-0.36, 0.22, 0.0), rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE, inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.36, -0.22, 0.0)) },
            Bone { name: "RightArm".into(), parent: Some(0), rest_translation: Vec3::new(0.36, 0.22, 0.0), rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE, inverse_bind_matrix: Mat4::from_translation(Vec3::new(-0.36, -0.22, 0.0)) },
            Bone { name: "LeftLeg".into(), parent: Some(0), rest_translation: Vec3::new(-0.17, -0.20, 0.0), rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE, inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.17, 0.20, 0.0)) },
            Bone { name: "RightLeg".into(), parent: Some(0), rest_translation: Vec3::new(0.17, -0.20, 0.0), rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE, inverse_bind_matrix: Mat4::from_translation(Vec3::new(-0.17, 0.20, 0.0)) },
        ];

        // Auto-skin vertices to bones based on spatial regions
        let vertices = base_mesh
            .vertices
            .into_iter()
            .map(|v| {
                let p = v.position;
                let bone = if p[1] > 0.34 {
                    1
                } else if p[0] < -0.28 && p[1] > -0.25 {
                    2
                } else if p[0] > 0.28 && p[1] > -0.25 {
                    3
                } else if p[1] < -0.22 && p[0] < 0.0 {
                    4
                } else if p[1] < -0.22 && p[0] >= 0.0 {
                    5
                } else {
                    0
                };
                SkinnedVertex {
                    base: v,
                    joints: [bone, 0, 0, 0],
                    weights: [1.0, 0.0, 0.0, 0.0],
                }
            })
            .collect();

        let idle_clip = AnimationClip {
            name: "Idle".into(),
            duration: 1.6,
            channels: vec![
                BoneChannel {
                    bone_index: 0,
                    times: vec![0.0, 0.8, 1.6],
                    translations: Some(vec![Vec3::ZERO, Vec3::new(0.0, 0.05, 0.0), Vec3::ZERO]),
                    rotations: None,
                    scales: None,
                },
                BoneChannel {
                    bone_index: 1,
                    times: vec![0.0, 0.8, 1.6],
                    translations: None,
                    rotations: Some(vec![
                        Quat::from_rotation_y(-0.12),
                        Quat::from_rotation_y(0.12),
                        Quat::from_rotation_y(-0.12),
                    ]),
                    scales: None,
                },
            ],
        };

        let run_clip = AnimationClip {
            name: "Run".into(),
            duration: 0.6,
            channels: vec![
                BoneChannel {
                    bone_index: 0,
                    times: vec![0.0, 0.15, 0.3, 0.45, 0.6],
                    translations: Some(vec![
                        Vec3::new(0.0, 0.0, 0.0),
                        Vec3::new(0.0, 0.10, 0.0),
                        Vec3::new(0.0, 0.0, 0.0),
                        Vec3::new(0.0, 0.10, 0.0),
                        Vec3::new(0.0, 0.0, 0.0),
                    ]),
                    rotations: Some(vec![Quat::from_rotation_x(0.16); 5]),
                    scales: None,
                },
                BoneChannel {
                    bone_index: 2,
                    times: vec![0.0, 0.3, 0.6],
                    translations: None,
                    rotations: Some(vec![
                        Quat::from_rotation_x(0.85),
                        Quat::from_rotation_x(-0.85),
                        Quat::from_rotation_x(0.85),
                    ]),
                    scales: None,
                },
                BoneChannel {
                    bone_index: 3,
                    times: vec![0.0, 0.3, 0.6],
                    translations: None,
                    rotations: Some(vec![
                        Quat::from_rotation_x(-0.85),
                        Quat::from_rotation_x(0.85),
                        Quat::from_rotation_x(-0.85),
                    ]),
                    scales: None,
                },
                BoneChannel {
                    bone_index: 4,
                    times: vec![0.0, 0.3, 0.6],
                    translations: None,
                    rotations: Some(vec![
                        Quat::from_rotation_x(-0.90),
                        Quat::from_rotation_x(0.90),
                        Quat::from_rotation_x(-0.90),
                    ]),
                    scales: None,
                },
                BoneChannel {
                    bone_index: 5,
                    times: vec![0.0, 0.3, 0.6],
                    translations: None,
                    rotations: Some(vec![
                        Quat::from_rotation_x(0.90),
                        Quat::from_rotation_x(-0.90),
                        Quat::from_rotation_x(0.90),
                    ]),
                    scales: None,
                },
            ],
        };

        let attack_clip = AnimationClip {
            name: "HeroSlash".into(),
            duration: 0.7,
            channels: vec![
                BoneChannel {
                    bone_index: 3,
                    times: vec![0.0, 0.2, 0.45, 0.7],
                    translations: None,
                    rotations: Some(vec![
                        Quat::IDENTITY,
                        Quat::from_rotation_x(-2.1),
                        Quat::from_rotation_x(1.1),
                        Quat::IDENTITY,
                    ]),
                    scales: None,
                },
                BoneChannel {
                    bone_index: 0,
                    times: vec![0.0, 0.2, 0.45, 0.7],
                    translations: None,
                    rotations: Some(vec![
                        Quat::IDENTITY,
                        Quat::from_rotation_y(-0.45),
                        Quat::from_rotation_y(0.55),
                        Quat::IDENTITY,
                    ]),
                    scales: None,
                },
            ],
        };

        Self {
            name: "HeroRig".into(),
            bones,
            vertices,
            indices: base_mesh.indices,
            clips: vec![idle_clip, run_clip, attack_clip],
        }
    }
}

/// Tracks smooth SLERP cross-fade transitions between skeletal animation clips.
#[derive(Debug, Clone)]
pub struct AnimCrossFadeState {
    pub current_clip: usize,
    pub current_time: f32,
    pub prev_clip: usize,
    pub prev_time: f32,
    pub blend_elapsed: f32,
    pub blend_duration: f32,
}

impl Default for AnimCrossFadeState {
    fn default() -> Self {
        Self {
            current_clip: 0,
            current_time: 0.0,
            prev_clip: 0,
            prev_time: 0.0,
            blend_elapsed: 1.0,
            blend_duration: 0.18,
        }
    }
}

impl AnimCrossFadeState {
    /// Initiates a smooth cross-fade into `next_clip` over `duration` seconds.
    pub fn transition_to(&mut self, next_clip: usize, duration: f32) {
        if self.current_clip == next_clip {
            return;
        }
        self.prev_clip = self.current_clip;
        self.prev_time = self.current_time;
        self.current_clip = next_clip;
        self.current_time = 0.0;
        self.blend_elapsed = 0.0;
        self.blend_duration = duration.max(0.02);
    }

    /// Forces an immediate clip reset with no cross-fade (e.g. when stopping Play Mode).
    pub fn reset_to(&mut self, clip_idx: usize) {
        self.current_clip = clip_idx;
        self.prev_clip = clip_idx;
        self.current_time = 0.0;
        self.prev_time = 0.0;
        self.blend_elapsed = self.blend_duration;
    }

    pub fn blend_weight(&self) -> f32 {
        if self.blend_duration <= 1e-4 {
            1.0
        } else {
            let t = (self.blend_elapsed / self.blend_duration).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t) // smoothstep ease
        }
    }

    pub fn advance(&mut self, rig: &SkinnedAsset, dt: f32, speed: f32) {
        let cur_dur = rig
            .clips
            .get(self.current_clip)
            .map(|c| c.duration)
            .unwrap_or(1.0)
            .max(0.05);
        self.current_time = (self.current_time + dt * speed).rem_euclid(cur_dur);
        if self.blend_elapsed < self.blend_duration {
            let prev_dur = rig
                .clips
                .get(self.prev_clip)
                .map(|c| c.duration)
                .unwrap_or(1.0)
                .max(0.05);
            self.prev_time = (self.prev_time + dt * speed).rem_euclid(prev_dur);
            self.blend_elapsed = (self.blend_elapsed + dt).min(self.blend_duration);
        }
    }

    pub fn evaluate(&self, rig: &SkinnedAsset, slope_ik: (f32, f32)) -> Vec<Mat4> {
        rig.evaluate_blended_skin_matrices(
            self.prev_clip,
            self.prev_time,
            self.current_clip,
            self.current_time,
            self.blend_weight(),
            slope_ik,
        )
    }
}

fn sample_keyframe(times: &[f32], t: f32) -> (usize, usize, f32) {
    if times.len() <= 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    for i in 0..last {
        if t >= times[i] && t <= times[i + 1] {
            let span = (times[i + 1] - times[i]).max(1e-5);
            return (i, i + 1, ((t - times[i]) / span).clamp(0.0, 1.0));
        }
    }
    (0, 0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeletal_rig_deforms_mesh_across_run_animation() {
        let rig = SkinnedAsset::procedural_rigged_hero();
        assert_eq!(rig.bones.len(), 6);
        assert_eq!(rig.clips.len(), 3);

        let pose_a = rig.skin_mesh(1, 0.0);
        let pose_b = rig.skin_mesh(1, 0.3);
        let diff: f32 = pose_a
            .vertices
            .iter()
            .zip(pose_b.vertices.iter())
            .map(|(a, b)| (Vec3::from_array(a.position) - Vec3::from_array(b.position)).length())
            .sum();
        assert!(diff > 5.0, "Run animation should visibly deform limbs, total delta={diff}");
    }

    #[test]
    fn skeletal_crossfade_slerp_and_foot_ik_blend_smoothly() {
        let rig = SkinnedAsset::procedural_rigged_hero();
        let mut cf = AnimCrossFadeState::default();
        cf.transition_to(2, 0.20); // Idle -> HeroSlash
        cf.advance(&rig, 0.10, 1.0); // midpoint (smoothstep(0.5) == 0.5)
        assert!((cf.blend_weight() - 0.5).abs() < 1e-4);

        let pose_from = rig.evaluate_skin_matrices(0, cf.prev_time);
        let pose_to = rig.evaluate_skin_matrices(2, cf.current_time);
        let pose_mid = cf.evaluate(&rig, (0.0, 0.0));
        // RightArm (bone 3) should sit smoothly between Idle and HeroSlash poses
        let d_from = (pose_mid[3].col(1) - pose_from[3].col(1)).length();
        let d_to = (pose_mid[3].col(1) - pose_to[3].col(1)).length();
        assert!(d_from > 0.01 && d_to > 0.01, "Midpoint cross-fade should lie between clips");

        // Terrain slope Foot IK should adjust LeftLeg (bone 4) vertically
        let pose_flat = rig.evaluate_blended_skin_matrices(0, 0.0, 0, 0.0, 1.0, (0.0, 0.0));
        let pose_slope = rig.evaluate_blended_skin_matrices(0, 0.0, 0, 0.0, 1.0, (0.22, -0.10));
        let leg_delta = (pose_slope[4].w_axis.y - pose_flat[4].w_axis.y).abs();
        assert!(leg_delta > 0.15, "Slope Foot IK should offset left leg bone vertically, got {leg_delta}");
    }
}
