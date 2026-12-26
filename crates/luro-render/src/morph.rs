//! glTF morph targets (blend shapes) for facial acting. Targets are read once per model
//! and blended on the CPU into the skinned vertex buffer, only while weights change.
use crate::skeleton::SkinnedVertex;
use std::path::Path;

/// Sparse position deltas of one named morph target, indexed like `SkinnedAsset::vertices`.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphTarget {
    pub name: String,
    pub deltas: Vec<(u32, [f32; 3])>,
}

/// Facial morph weights produced by acting (0 to 1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FaceMorphs {
    pub blink: f32,
    pub smile: f32,
    pub jaw: f32,
}

impl FaceMorphs {
    /// Weight for a target name, matching LuRo (`Blink`, `Smile`, `JawOpen`) and common
    /// ARKit-style names (`eyeBlinkLeft`, `mouthSmileRight`, `jawOpen`).
    pub fn weight_for(&self, name: &str) -> f32 {
        let n: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        if n.contains("blink") {
            self.blink
        } else if n.contains("smile") {
            self.smile
        } else if n.contains("jawopen") || n == "mouthopen" {
            self.jaw
        } else {
            0.
        }
    }

    pub fn is_zero(&self) -> bool {
        self.blink == 0. && self.smile == 0. && self.jaw == 0.
    }
}

/// Loads morph targets of a skinned glTF in the same vertex order as `SkinnedAsset::load_gltf`.
pub fn load(uri: &str) -> Result<Vec<MorphTarget>, String> {
    let (doc, buffers, _) = crate::mesh::import_gltf(Path::new(uri))?;
    let names = read_asset(uri, 128 << 20)
        .ok()
        .and_then(|b| target_names(&b))
        .unwrap_or_default();
    let mut out: Vec<MorphTarget> = Vec::new();
    let mut base = 0u32;
    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let count = positions.count() as u32;
            for (k, (displacements, _, _)) in reader.read_morph_targets().enumerate() {
                let Some(displacements) = displacements else {
                    continue;
                };
                let name = names
                    .get(mesh.index())
                    .and_then(|n| n.get(k))
                    .cloned()
                    .unwrap_or_else(|| format!("Morph{k}"));
                let slot = match out.iter().position(|t| t.name == name) {
                    Some(i) => i,
                    None => {
                        out.push(MorphTarget {
                            name,
                            deltas: Vec::new(),
                        });
                        out.len() - 1
                    }
                };
                for (i, d) in displacements.enumerate().take(count as usize) {
                    if d.iter().any(|v| !v.is_finite() || v.abs() > 100.) {
                        return Err("Morph target delta out of range".into());
                    }
                    if d != [0.; 3] {
                        out[slot].deltas.push((base + i as u32, d));
                    }
                }
            }
            base += count;
        }
    }
    if out.len() > 256 {
        return Err("More than 256 morph targets".into());
    }
    Ok(out)
}

/// Raw bytes of a bundled, packed (`lpak://bundle#entry`) or file asset, capped at `limit`.
pub(crate) fn read_asset(uri: &str, limit: u64) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if let Some(asset) = crate::library::get(uri).filter(|a| a.uri == uri) {
        return Ok(asset.bytes.to_vec());
    }
    if let Some((bundle, entry)) = uri.strip_prefix("lpak://").and_then(|v| v.rsplit_once('#')) {
        let file = std::fs::File::open(bundle).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        let item = archive.by_name(entry).map_err(|e| e.to_string())?;
        if item.size() > limit {
            return Err(format!("{entry} is too large"));
        }
        let mut bytes = Vec::new();
        item.take(limit)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        return Ok(bytes);
    }
    let file = std::fs::File::open(uri).map_err(|e| format!("{uri}: {e}"))?;
    if file.metadata().map_err(|e| e.to_string())?.len() > limit {
        return Err(format!("{uri} is too large"));
    }
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// `meshes[i].extras.targetNames` from a GLB JSON chunk or a `.gltf` document.
fn target_names(bytes: &[u8]) -> Option<Vec<Vec<String>>> {
    let json = if bytes.starts_with(b"glTF") {
        let len = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
        if bytes.get(16..20)? != b"JSON" {
            return None;
        }
        bytes.get(20..20 + len)?
    } else {
        bytes
    };
    let root: serde_json::Value = serde_json::from_slice(json).ok()?;
    Some(
        root["meshes"]
            .as_array()?
            .iter()
            .map(|m| {
                m["extras"]["targetNames"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|n| n.as_str().unwrap_or("").to_string())
                            .collect()
                    })
                    .unwrap_or_default()
            })
            .collect(),
    )
}

/// Base positions with weighted deltas added.
pub fn apply(
    base: &[SkinnedVertex],
    targets: &[MorphTarget],
    morphs: &FaceMorphs,
) -> Vec<[f32; 3]> {
    let mut out: Vec<[f32; 3]> = base.iter().map(|v| v.base.position).collect();
    for target in targets {
        let w = morphs.weight_for(&target.name);
        if w == 0. {
            continue;
        }
        for &(i, d) in &target.deltas {
            if let Some(p) = out.get_mut(i as usize) {
                for k in 0..3 {
                    p[k] += d[k] * w;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SkinnedAsset;

    #[test]
    fn bundled_humanoid_morphs_load_and_open_the_jaw() {
        let rig = SkinnedAsset::load_character("builtin://mara").unwrap();
        let targets = load("builtin://mara").unwrap();
        let names: Vec<&str> = targets.iter().map(|t| t.name.as_str()).collect();
        for name in ["Blink", "Smile", "JawOpen"] {
            assert!(names.contains(&name), "{names:?}");
        }
        assert!(targets.iter().all(|t| !t.deltas.is_empty()
            && t.deltas.iter().all(
                |(i, d)| (*i as usize) < rig.vertices.len() && d.iter().all(|v| v.is_finite())
            )));
        let rest = apply(&rig.vertices, &targets, &FaceMorphs::default());
        assert!(rest
            .iter()
            .zip(&rig.vertices)
            .all(|(p, v)| *p == v.base.position));
        let open = apply(
            &rig.vertices,
            &targets,
            &FaceMorphs {
                jaw: 1.,
                ..Default::default()
            },
        );
        let drop = rest
            .iter()
            .zip(&open)
            .map(|(a, b)| a[1] - b[1])
            .fold(0f32, f32::max);
        assert!(drop > 0.005, "{drop}");
    }

    #[test]
    fn arkit_style_names_map_to_face_channels() {
        let m = FaceMorphs {
            blink: 0.25,
            smile: 0.5,
            jaw: 0.75,
        };
        assert_eq!(m.weight_for("Blink"), 0.25);
        assert_eq!(m.weight_for("eyeBlinkLeft"), 0.25);
        assert_eq!(m.weight_for("mouthSmile_R"), 0.5);
        assert_eq!(m.weight_for("JawOpen"), 0.75);
        assert_eq!(m.weight_for("browInnerUp"), 0.);
    }
}
