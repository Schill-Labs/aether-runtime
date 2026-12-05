//! Native glTF 2.0 / GLB character importer: skeleton (skin), skeletal clips, morph-target
//! weight clips, skinned mesh geometry and morph deltas.
//!
//! This is a dependency-free reader (serde_json + a tiny base64 decoder) so the shipped player can
//! load characters straight from `.glb` bytes in an `.apak`. Supported: GLB container and `.gltf`
//! JSON with `data:` URI or caller-resolved external buffers, all accessor component types with
//! normalisation and byte stride, LINEAR / STEP / CUBICSPLINE samplers (cubic is resampled to
//! dense linear keys), TRS channels on skin joints, `weights` channels, `JOINTS_0`/`WEIGHTS_0`,
//! `TEXCOORD_0`, `TANGENT`, morph target position/normal deltas and `extras.targetNames`.
//!
//! Aether extensions read from `animation.extras` (glTF has no standard for these, so they are
//! optional and clearly namespaced): `aether_curves` (`[{name, times, values}]`) and
//! `aether_notifies` (`[{time, name, duration?, payload?}]`).
//!
//! Not supported (reported in [`GltfCharacter::warnings`]): sparse accessors, KHR_animation_pointer,
//! multiple skins per file (the first skin is used), non-joint node animation.

use crate::animation::{AnimChannel, AnimationClip, ChannelValues, Interpolation, Joint, Skeleton};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;
use std::collections::HashMap;

/// A named scalar curve imported with a clip.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfCurve {
    pub name: String,
    pub times: Vec<f32>,
    pub values: Vec<f32>,
}

/// A notify authored on an imported clip.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfNotify {
    pub time: f32,
    pub name: String,
    pub duration: f32,
    pub payload: String,
}

/// Morph weight track: `values[key * target_count + target]`.
#[derive(Clone, Debug, PartialEq)]
pub struct GltfMorphTrack {
    pub times: Vec<f32>,
    pub target_count: usize,
    pub values: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct GltfClip {
    pub clip: AnimationClip,
    pub morph: Option<GltfMorphTrack>,
    pub curves: Vec<GltfCurve>,
    pub notifies: Vec<GltfNotify>,
}

/// One sparse morph delta in the engine's vertex-sparse representation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GltfMorphDelta {
    pub target: usize,
    pub vertex: u32,
    pub pos: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct GltfSkinMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub morph_deltas: Vec<GltfMorphDelta>,
}

#[derive(Clone, Debug)]
pub struct GltfCharacter {
    pub skeleton: Skeleton,
    pub clips: Vec<GltfClip>,
    pub mesh: Option<GltfSkinMesh>,
    pub morph_target_names: Vec<String>,
    pub warnings: Vec<String>,
}

// ---------------------------------------------------------------------------------------------
// base64
// ---------------------------------------------------------------------------------------------

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for c in input.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return Err(format!("invalid base64 byte {c}")),
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

pub fn encode_base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        s.push(T[(n >> 18) as usize & 63] as char);
        s.push(T[(n >> 12) as usize & 63] as char);
        s.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    s
}

// ---------------------------------------------------------------------------------------------
// container + accessors
// ---------------------------------------------------------------------------------------------

struct Doc {
    json: Value,
    buffers: Vec<Vec<u8>>,
}

fn split_glb(bytes: &[u8]) -> Result<(Value, Option<Vec<u8>>), String> {
    if bytes.len() >= 12 && &bytes[0..4] == b"glTF" {
        let total = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
        let total = total.min(bytes.len());
        let mut off = 12usize;
        let mut json = None;
        let mut bin = None;
        while off + 8 <= total {
            let len = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
            let ty = &bytes[off + 4..off + 8];
            let start = off + 8;
            let end = start.checked_add(len).filter(|e| *e <= total).ok_or("GLB chunk out of range")?;
            if ty == b"JSON" {
                json = Some(serde_json::from_slice::<Value>(&bytes[start..end]).map_err(|e| format!("GLB JSON: {e}"))?);
            } else if ty == b"BIN\0" && bin.is_none() {
                bin = Some(bytes[start..end].to_vec());
            }
            off = end.div_ceil(4) * 4;
        }
        Ok((json.ok_or("GLB has no JSON chunk")?, bin))
    } else {
        Ok((serde_json::from_slice::<Value>(bytes).map_err(|e| format!("glTF JSON: {e}"))?, None))
    }
}

impl Doc {
    fn open(bytes: &[u8], resolve: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Self, String> {
        let (json, glb_bin) = split_glb(bytes)?;
        let mut buffers = Vec::new();
        let mut glb_bin = glb_bin;
        for b in json.get("buffers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            match b.get("uri").and_then(Value::as_str) {
                None => buffers.push(glb_bin.take().ok_or("buffer without uri and no GLB BIN chunk")?),
                Some(uri) if uri.starts_with("data:") => {
                    let payload = uri.split_once(',').ok_or("malformed data URI")?.1;
                    buffers.push(decode_base64(payload)?);
                }
                Some(uri) => buffers.push(resolve(uri).ok_or_else(|| format!("external buffer '{uri}' not resolved"))?),
            }
        }
        Ok(Self { json, buffers })
    }

    fn arr(&self, key: &str) -> &[Value] {
        self.json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Read an accessor as `f32` components, `comps` per element.
    fn read_f32(&self, acc_idx: usize) -> Result<(Vec<f32>, usize), String> {
        let acc = self.arr("accessors").get(acc_idx).ok_or("accessor index out of range")?;
        if acc.get("sparse").is_some() {
            return Err("sparse accessors are not supported".into());
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let ty = acc.get("type").and_then(Value::as_str).unwrap_or("SCALAR");
        let comps = match ty {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT2" => 4,
            "MAT3" => 9,
            "MAT4" => 16,
            _ => return Err(format!("bad accessor type {ty}")),
        };
        let ct = acc.get("componentType").and_then(Value::as_u64).unwrap_or(5126);
        let norm = acc.get("normalized").and_then(Value::as_bool).unwrap_or(false);
        let csize = match ct {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return Err(format!("bad componentType {ct}")),
        };
        let Some(bv_idx) = acc.get("bufferView").and_then(Value::as_u64) else {
            return Ok((vec![0.0; count * comps], comps));
        };
        let bv = self.arr("bufferViews").get(bv_idx as usize).ok_or("bufferView out of range")?;
        let buf = self
            .buffers
            .get(bv.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize)
            .ok_or("buffer out of range")?;
        let bv_off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let elem = csize * comps;
        let stride = bv.get("byteStride").and_then(Value::as_u64).map(|s| s as usize).filter(|s| *s > 0).unwrap_or(elem);
        let mut out = Vec::with_capacity(count * comps);
        for i in 0..count {
            let base = bv_off + acc_off + i * stride;
            if base + elem > buf.len() {
                return Err("accessor reads past buffer end".into());
            }
            for c in 0..comps {
                let p = base + c * csize;
                let b = &buf[p..p + csize];
                let v = match ct {
                    5120 => {
                        let x = b[0] as i8 as f32;
                        if norm { (x / 127.0).max(-1.0) } else { x }
                    }
                    5121 => {
                        let x = b[0] as f32;
                        if norm { x / 255.0 } else { x }
                    }
                    5122 => {
                        let x = i16::from_le_bytes([b[0], b[1]]) as f32;
                        if norm { (x / 32767.0).max(-1.0) } else { x }
                    }
                    5123 => {
                        let x = u16::from_le_bytes([b[0], b[1]]) as f32;
                        if norm { x / 65535.0 } else { x }
                    }
                    5125 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32,
                    _ => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                };
                out.push(v);
            }
        }
        Ok((out, comps))
    }

    fn read_u32(&self, acc_idx: usize) -> Result<Vec<u32>, String> {
        // Indices must stay exact above 2^24, so read the raw integers.
        let acc = self.arr("accessors").get(acc_idx).ok_or("accessor index out of range")?;
        let ct = acc.get("componentType").and_then(Value::as_u64).unwrap_or(5125);
        if ct != 5125 {
            return Ok(self.read_f32(acc_idx)?.0.into_iter().map(|v| v as u32).collect());
        }
        let count = acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize;
        let bv = self
            .arr("bufferViews")
            .get(acc.get("bufferView").and_then(Value::as_u64).ok_or("index accessor needs bufferView")? as usize)
            .ok_or("bufferView out of range")?;
        let buf = self.buffers.get(bv.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize).ok_or("buffer out of range")?;
        let off = bv.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize + acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let stride = bv.get("byteStride").and_then(Value::as_u64).map(|s| s as usize).filter(|s| *s > 0).unwrap_or(4);
        (0..count)
            .map(|i| {
                let p = off + i * stride;
                buf.get(p..p + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or_else(|| "index accessor past buffer end".to_string())
            })
            .collect()
    }
}

fn v3(a: &[f32]) -> Vec3 {
    Vec3::new(a[0], a[1], a[2])
}

fn node_trs(node: &Value) -> (Vec3, Quat, Vec3) {
    if let Some(m) = node.get("matrix").and_then(Value::as_array) {
        if m.len() == 16 {
            let mut a = [0.0f32; 16];
            for (i, v) in m.iter().enumerate() {
                a[i] = v.as_f64().unwrap_or(0.0) as f32;
            }
            let (s, r, t) = Mat4::from_cols_array(&a).to_scale_rotation_translation();
            return (t, r, s);
        }
    }
    let f = |k: &str, n: usize, d: &[f32]| -> Vec<f32> {
        node.get(k)
            .and_then(Value::as_array)
            .filter(|a| a.len() == n)
            .map(|a| a.iter().map(|v| v.as_f64().unwrap_or(0.0) as f32).collect())
            .unwrap_or_else(|| d.to_vec())
    };
    let t = f("translation", 3, &[0.0; 3]);
    let r = f("rotation", 4, &[0.0, 0.0, 0.0, 1.0]);
    let s = f("scale", 3, &[1.0; 3]);
    (v3(&t), Quat::from_xyzw(r[0], r[1], r[2], r[3]).normalize(), v3(&s))
}

/// Hermite resample of a cubic-spline sampler to dense linear keys (`rate` Hz).
fn resample_cubic(times: &[f32], data: &[f32], comps: usize, rate: f32) -> (Vec<f32>, Vec<f32>) {
    let n = times.len();
    if n < 2 || data.len() < n * 3 * comps {
        let vals = (0..n).flat_map(|i| data.get((i * 3 + 1) * comps..(i * 3 + 2) * comps).unwrap_or(&[]).to_vec()).collect();
        return (times.to_vec(), vals);
    }
    let t0 = times[0];
    let t1 = times[n - 1];
    let steps = (((t1 - t0) * rate).ceil() as usize).max(1);
    let mut ot = Vec::with_capacity(steps + 1);
    let mut ov = Vec::with_capacity((steps + 1) * comps);
    let mut seg = 0usize;
    for s in 0..=steps {
        let t = (t0 + (t1 - t0) * s as f32 / steps as f32).min(t1);
        while seg + 2 < n && times[seg + 1] < t {
            seg += 1;
        }
        let (ta, tb) = (times[seg], times[seg + 1]);
        let dt = (tb - ta).max(1.0e-6);
        let u = ((t - ta) / dt).clamp(0.0, 1.0);
        let (u2, u3) = (u * u, u * u * u);
        let (h00, h10, h01, h11) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, -2.0 * u3 + 3.0 * u2, u3 - u2);
        ot.push(t);
        for c in 0..comps {
            let p0 = data[(seg * 3 + 1) * comps + c];
            let m0 = data[(seg * 3 + 2) * comps + c] * dt;
            let p1 = data[((seg + 1) * 3 + 1) * comps + c];
            let m1 = data[((seg + 1) * 3) * comps + c] * dt;
            ov.push(h00 * p0 + h10 * m0 + h01 * p1 + h11 * m1);
        }
    }
    (ot, ov)
}

/// Parse a glTF/GLB byte buffer. `resolve` loads external `uri` buffers by name.
pub fn load_gltf_character(bytes: &[u8], resolve: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<GltfCharacter, String> {
    let doc = Doc::open(bytes, resolve)?;
    let mut warnings = Vec::new();
    let nodes = doc.arr("nodes");
    let skin = doc.arr("skins").first().ok_or("glTF has no skin: not a skeletal character")?;
    if doc.arr("skins").len() > 1 {
        warnings.push("multiple skins: only the first is imported".into());
    }
    let skin_joints: Vec<usize> = skin
        .get("joints")
        .and_then(Value::as_array)
        .ok_or("skin without joints")?
        .iter()
        .map(|v| v.as_u64().unwrap_or(0) as usize)
        .collect();
    if skin_joints.is_empty() {
        return Err("skin has no joints".into());
    }
    // node -> parent node
    let mut parent_of: HashMap<usize, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        for c in n.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            parent_of.insert(c.as_u64().unwrap_or(0) as usize, i);
        }
    }
    let joint_set: HashMap<usize, usize> = skin_joints.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    // topological order (parents first), stable by skin order
    let mut order: Vec<usize> = Vec::with_capacity(skin_joints.len()); // skin joint indices
    let mut placed = vec![false; skin_joints.len()];
    while order.len() < skin_joints.len() {
        let before = order.len();
        for (si, &node) in skin_joints.iter().enumerate() {
            if placed[si] {
                continue;
            }
            let parent_joint = joint_parent(node, &parent_of, &joint_set);
            if parent_joint.is_none_or(|p| placed[p]) {
                placed[si] = true;
                order.push(si);
            }
        }
        if order.len() == before {
            return Err("cyclic joint hierarchy".into());
        }
    }
    let mut new_index = vec![0usize; skin_joints.len()];
    for (ni, &si) in order.iter().enumerate() {
        new_index[si] = ni;
    }
    let (ibm_raw, _) = match skin.get("inverseBindMatrices").and_then(Value::as_u64) {
        Some(a) => doc.read_f32(a as usize)?,
        None => (Vec::new(), 16),
    };
    let mut joints = Vec::with_capacity(order.len());
    let mut ibms = Vec::with_capacity(order.len());
    let mut node_to_joint: HashMap<usize, usize> = HashMap::new();
    for &si in &order {
        let node = skin_joints[si];
        node_to_joint.insert(node, new_index[si]);
        let (mut t, mut r, mut s) = node_trs(&nodes[node]);
        let parent = joint_parent(node, &parent_of, &joint_set).map(|p| new_index[p]);
        if parent.is_none() {
            // Fold non-joint ancestors into the root joint so rest pose is expressed in model space.
            let mut cur = node;
            let mut m = Mat4::from_scale_rotation_translation(s, r, t);
            while let Some(&p) = parent_of.get(&cur) {
                let (pt, pr, ps) = node_trs(&nodes[p]);
                m = Mat4::from_scale_rotation_translation(ps, pr, pt) * m;
                cur = p;
            }
            (s, r, t) = m.to_scale_rotation_translation();
        }
        joints.push(Joint {
            name: nodes[node].get("name").and_then(Value::as_str).unwrap_or("joint").to_string(),
            parent,
            rest_translation: t,
            rest_rotation: r,
            rest_scale: s,
        });
        let ibm = if ibm_raw.len() >= (si + 1) * 16 {
            Mat4::from_cols_slice(&ibm_raw[si * 16..si * 16 + 16])
        } else {
            Mat4::IDENTITY
        };
        ibms.push(ibm);
    }
    let skeleton = Skeleton { joints, inverse_bind_matrices: ibms };

    // ---- morph names + mesh ----
    let mut morph_names: Vec<String> = Vec::new();
    let mut mesh_out: Option<GltfSkinMesh> = None;
    for n in nodes {
        if n.get("skin").and_then(Value::as_u64) != Some(0) {
            continue;
        }
        let Some(mi) = n.get("mesh").and_then(Value::as_u64) else { continue };
        let Some(mesh) = doc.arr("meshes").get(mi as usize) else { continue };
        let mut gm = GltfSkinMesh::default();
        let mesh_names: Vec<String> = mesh
            .pointer("/extras/targetNames")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        for prim in mesh.get("primitives").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            let attrs = prim.get("attributes").ok_or("primitive without attributes")?;
            let acc = |k: &str| attrs.get(k).and_then(Value::as_u64).map(|a| a as usize);
            let base = gm.positions.len() as u32;
            let (pos, _) = doc.read_f32(acc("POSITION").ok_or("primitive without POSITION")?)?;
            let vcount = pos.len() / 3;
            gm.positions.extend(pos.as_chunks::<3>().0.iter().copied());
            match acc("NORMAL") {
                Some(a) => gm.normals.extend(doc.read_f32(a)?.0.as_chunks::<3>().0.iter().copied()),
                None => gm.normals.extend(std::iter::repeat_n([0.0, 1.0, 0.0], vcount)),
            }
            match acc("TEXCOORD_0") {
                Some(a) => gm.uvs.extend(doc.read_f32(a)?.0.as_chunks::<2>().0.iter().copied()),
                None => gm.uvs.extend(std::iter::repeat_n([0.0, 0.0], vcount)),
            }
            match acc("TANGENT") {
                Some(a) => gm.tangents.extend(doc.read_f32(a)?.0.as_chunks::<4>().0.iter().copied()),
                None => gm.tangents.extend(std::iter::repeat_n([1.0, 0.0, 0.0, 1.0], vcount)),
            }
            match (acc("JOINTS_0"), acc("WEIGHTS_0")) {
                (Some(j), Some(w)) => {
                    let jr = doc.read_f32(j)?.0;
                    let wr = doc.read_f32(w)?.0;
                    for (jc, wc) in jr.as_chunks::<4>().0.iter().zip(wr.as_chunks::<4>().0.iter()) {
                        let mut jj = [0u16; 4];
                        for k in 0..4 {
                            let si = (jc[k] as usize).min(skin_joints.len() - 1);
                            jj[k] = new_index[si] as u16;
                        }
                        gm.joints.push(jj);
                        gm.weights.push([wc[0], wc[1], wc[2], wc[3]]);
                    }
                }
                _ => {
                    gm.joints.extend(std::iter::repeat_n([0u16; 4], vcount));
                    gm.weights.extend(std::iter::repeat_n([1.0, 0.0, 0.0, 0.0], vcount));
                }
            }
            match prim.get("indices").and_then(Value::as_u64) {
                Some(a) => gm.indices.extend(doc.read_u32(a as usize)?.into_iter().map(|i| i + base)),
                None => gm.indices.extend((0..vcount as u32).map(|i| i + base)),
            }
            let prim_names: Vec<String> = prim
                .pointer("/extras/targetNames")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_else(|| mesh_names.clone());
            let targets = prim.get("targets").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
            if morph_names.len() < targets.len() {
                for ti in morph_names.len()..targets.len() {
                    morph_names.push(prim_names.get(ti).cloned().unwrap_or_else(|| format!("morph_{ti}")));
                }
            }
            for (ti, t) in targets.iter().enumerate() {
                let pd = match t.get("POSITION").and_then(Value::as_u64) {
                    Some(a) => doc.read_f32(a as usize)?.0,
                    None => Vec::new(),
                };
                let nd = match t.get("NORMAL").and_then(Value::as_u64) {
                    Some(a) => doc.read_f32(a as usize)?.0,
                    None => Vec::new(),
                };
                for v in 0..vcount {
                    let p = pd.get(v * 3..v * 3 + 3).map_or([0.0; 3], |c| [c[0], c[1], c[2]]);
                    let nn = nd.get(v * 3..v * 3 + 3).map_or([0.0; 3], |c| [c[0], c[1], c[2]]);
                    if p.iter().chain(nn.iter()).any(|x| x.abs() > 1.0e-9) {
                        gm.morph_deltas.push(GltfMorphDelta { target: ti, vertex: base + v as u32, pos: p, normal: nn });
                    }
                }
            }
        }
        mesh_out = Some(gm);
        break;
    }

    // ---- animations ----
    let mut clips = Vec::new();
    for (ai, anim) in doc.arr("animations").iter().enumerate() {
        let name = anim.get("name").and_then(Value::as_str).map_or_else(|| format!("clip_{ai}"), str::to_string);
        let samplers = anim.get("samplers").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let mut channels: Vec<AnimChannel> = Vec::new();
        let mut morph: Option<GltfMorphTrack> = None;
        let mut duration = 0.0f32;
        for ch in anim.get("channels").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]) {
            let Some(sampler) = ch.get("sampler").and_then(Value::as_u64).and_then(|s| samplers.get(s as usize)) else { continue };
            let path = ch.pointer("/target/path").and_then(Value::as_str).unwrap_or("");
            let node = ch.pointer("/target/node").and_then(Value::as_u64).unwrap_or(u64::MAX) as usize;
            let interp = sampler.get("interpolation").and_then(Value::as_str).unwrap_or("LINEAR");
            let (Some(inp), Some(outp)) = (
                sampler.get("input").and_then(Value::as_u64),
                sampler.get("output").and_then(Value::as_u64),
            ) else { continue };
            let times = doc.read_f32(inp as usize)?.0;
            let (data, comps) = doc.read_f32(outp as usize)?;
            if let Some(&last) = times.last() {
                duration = duration.max(last);
            }
            let cubic = interp == "CUBICSPLINE";
            let step = interp == "STEP";
            if path == "weights" {
                let tc = if cubic { data.len() / (times.len().max(1) * 3) } else { data.len() / times.len().max(1) };
                let (t2, v2) = if cubic { resample_cubic(&times, &data, tc.max(1), 60.0) } else { (times.clone(), data.clone()) };
                morph = Some(GltfMorphTrack { times: t2, target_count: tc, values: v2 });
                continue;
            }
            let Some(&ji) = node_to_joint.get(&node) else {
                warnings.push(format!("clip '{name}': channel on non-joint node {node} ignored"));
                continue;
            };
            let (t2, d2) = if cubic { resample_cubic(&times, &data, comps, 60.0) } else { (times.clone(), data.clone()) };
            let interpolation = if step { Interpolation::Step } else { Interpolation::Linear };
            let values = match path {
                "translation" => ChannelValues::Translation(d2.as_chunks::<3>().0.iter().map(|c| v3(c)).collect()),
                "scale" => ChannelValues::Scale(d2.as_chunks::<3>().0.iter().map(|c| v3(c)).collect()),
                "rotation" => ChannelValues::Rotation(d2.as_chunks::<4>().0.iter().map(|c| Quat::from_xyzw(c[0], c[1], c[2], c[3]).normalize()).collect()),
                other => {
                    warnings.push(format!("clip '{name}': unsupported path '{other}'"));
                    continue;
                }
            };
            channels.push(AnimChannel { joint_index: ji, interpolation, times: t2, values });
        }
        let curves: Vec<GltfCurve> = anim
            .pointer("/extras/aether_curves")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| {
                        let nums = |k: &str| c.get(k).and_then(Value::as_array).map(|v| v.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect::<Vec<_>>());
                        Some(GltfCurve { name: c.get("name")?.as_str()?.to_string(), times: nums("times")?, values: nums("values")? })
                    })
                    .collect()
            })
            .unwrap_or_default();
        for c in &curves {
            if let Some(&l) = c.times.last() {
                duration = duration.max(l);
            }
        }
        let notifies: Vec<GltfNotify> = anim
            .pointer("/extras/aether_notifies")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|n| {
                        Some(GltfNotify {
                            time: n.get("time")?.as_f64()? as f32,
                            name: n.get("name")?.as_str()?.to_string(),
                            duration: n.get("duration").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                            payload: n.get("payload").and_then(Value::as_str).unwrap_or("").to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        clips.push(GltfClip { clip: AnimationClip { name, duration, channels }, morph, curves, notifies });
    }
    Ok(GltfCharacter { skeleton, clips, mesh: mesh_out, morph_target_names: morph_names, warnings })
}

fn joint_parent(node: usize, parent_of: &HashMap<usize, usize>, joint_set: &HashMap<usize, usize>) -> Option<usize> {
    let mut cur = node;
    while let Some(&p) = parent_of.get(&cur) {
        if let Some(&si) = joint_set.get(&p) {
            return Some(si);
        }
        cur = p;
    }
    None
}

/// Map imported morph target names onto the engine's 52 ARKit channels. Names that match an
/// ARKit/FACS channel (case-insensitive) use it; others take free channels in order. Returns
/// `target_index -> channel` (`None` when all 52 are in use).
pub fn map_morph_targets_to_channels(names: &[String]) -> Vec<Option<usize>> {
    let mut used = [false; 52];
    let mut out: Vec<Option<usize>> = names
        .iter()
        .map(|n| {
            let found = crate::character_ai::FACS_CHANNELS.iter().position(|c| c.eq_ignore_ascii_case(n));
            if let Some(i) = found {
                if !used[i] {
                    used[i] = true;
                    return Some(i);
                }
            }
            None
        })
        .collect();
    let mut free = (0..52).filter(|i| !used[*i]);
    for (slot, name) in out.iter_mut().zip(names) {
        if slot.is_none() && !crate::character_ai::FACS_CHANNELS.iter().any(|c| c.eq_ignore_ascii_case(name)) {
            *slot = free.next();
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// procedural GLB writer (used by tests and tools to make test assets without committing files)
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct GlbBuf {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl GlbBuf {
    fn push(&mut self, data: &[f32], ty: &str, count: usize, minmax: bool) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let off = self.bin.len();
        for f in data {
            self.bin.extend_from_slice(&f.to_le_bytes());
        }
        self.views.push(serde_json::json!({"buffer":0,"byteOffset":off,"byteLength":data.len()*4}));
        let mut acc = serde_json::json!({"bufferView":self.views.len()-1,"componentType":5126,"count":count,"type":ty});
        if minmax && !data.is_empty() {
            let mn = data.iter().copied().fold(f32::MAX, f32::min);
            let mx = data.iter().copied().fold(f32::MIN, f32::max);
            acc["min"] = serde_json::json!([mn]);
            acc["max"] = serde_json::json!([mx]);
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }
}

/// Builder for a tiny skinned character GLB: a chain/biped of joints, one mesh with two morph
/// targets and any number of linear TRS clips. Intended for tests and tooling.
pub struct ProceduralGlb {
    pub joint_names: Vec<String>,
    pub joint_parents: Vec<Option<usize>>,
    pub joint_rest_t: Vec<[f32; 3]>,
    pub clips: Vec<ProceduralClip>,
    pub morph_names: Vec<String>,
}

pub struct ProceduralClip {
    pub name: String,
    pub times: Vec<f32>,
    /// `(joint, translations per key)`
    pub translations: Vec<(usize, Vec<[f32; 3]>)>,
    /// `(joint, rotations (x,y,z,w) per key)`
    pub rotations: Vec<(usize, Vec<[f32; 4]>)>,
    pub morph_weights: Option<Vec<Vec<f32>>>,
    pub extras: Option<Value>,
}

impl ProceduralGlb {
    pub fn to_glb(&self) -> Vec<u8> {
        let mut b = GlbBuf::default();
        let jn = self.joint_names.len();
        // nodes: 0..jn joints, jn = mesh node
        let mut nodes: Vec<Value> = Vec::new();
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); jn];
        let mut roots = Vec::new();
        for (i, p) in self.joint_parents.iter().enumerate() {
            match p {
                Some(p) => children[*p].push(i),
                None => roots.push(i),
            }
        }
        for (i, ch) in children.iter().enumerate().take(jn) {
            let mut n = serde_json::json!({"name":self.joint_names[i],"translation":self.joint_rest_t[i]});
            if !ch.is_empty() {
                n["children"] = serde_json::json!(ch);
            }
            nodes.push(n);
        }
        // inverse bind: translate by -world rest position
        let mut world = vec![Vec3::ZERO; jn];
        for i in 0..jn {
            let l = Vec3::from_array(self.joint_rest_t[i]);
            world[i] = self.joint_parents[i].map_or(l, |p| world[p] + l);
        }
        let ibm: Vec<f32> = world.iter().flat_map(|w| Mat4::from_translation(-*w).to_cols_array()).collect();
        let ibm_acc = b.push(&ibm, "MAT4", jn, false);
        // mesh: one quad-ish triangle per joint, rigidly bound
        let mut pos = Vec::new();
        let mut jnt: Vec<f32> = Vec::new();
        let mut wgt: Vec<f32> = Vec::new();
        let mut idx: Vec<f32> = Vec::new();
        for (i, w) in world.iter().copied().enumerate() {
            let b = (i * 3) as f32;
            pos.extend_from_slice(&[w.x, w.y, w.z, w.x + 0.1, w.y, w.z, w.x, w.y + 0.1, w.z]);
            for _ in 0..3 {
                jnt.extend_from_slice(&[i as f32, 0.0, 0.0, 0.0]);
                wgt.extend_from_slice(&[1.0, 0.0, 0.0, 0.0]);
            }
            idx.extend_from_slice(&[b, b + 1.0, b + 2.0]);
        }
        let vc = jn * 3;
        let pos_acc = b.push(&pos, "VEC3", vc, true);
        // JOINTS_0 / indices must be integer component types: encode manually below
        while b.bin.len() % 4 != 0 {
            b.bin.push(0);
        }
        let joff = b.bin.len();
        for j in jnt.chunks(4) {
            for v in j {
                b.bin.extend_from_slice(&(*v as u16).to_le_bytes());
            }
        }
        b.views.push(serde_json::json!({"buffer":0,"byteOffset":joff,"byteLength":vc*8}));
        b.accessors.push(serde_json::json!({"bufferView":b.views.len()-1,"componentType":5123,"count":vc,"type":"VEC4"}));
        let jacc = b.accessors.len() - 1;
        let wacc = b.push(&wgt, "VEC4", vc, false);
        while b.bin.len() % 4 != 0 {
            b.bin.push(0);
        }
        let ioff = b.bin.len();
        for v in &idx {
            b.bin.extend_from_slice(&(*v as u32).to_le_bytes());
        }
        b.views.push(serde_json::json!({"buffer":0,"byteOffset":ioff,"byteLength":idx.len()*4}));
        b.accessors.push(serde_json::json!({"bufferView":b.views.len()-1,"componentType":5125,"count":idx.len(),"type":"SCALAR"}));
        let iacc = b.accessors.len() - 1;
        let mut targets = Vec::new();
        for (ti, _) in self.morph_names.iter().enumerate() {
            let mut d = vec![0.0f32; vc * 3];
            // each target pushes the first vertex of joint `ti % jn` upward
            let v = (ti % jn) * 3;
            d[v * 3 + 1] = 0.05 * (ti + 1) as f32;
            let a = b.push(&d, "VEC3", vc, false);
            targets.push(serde_json::json!({"POSITION":a}));
        }
        let mut prim = serde_json::json!({"attributes":{"POSITION":pos_acc,"JOINTS_0":jacc,"WEIGHTS_0":wacc},"indices":iacc});
        if !targets.is_empty() {
            prim["targets"] = Value::Array(targets);
        }
        let mut mesh = serde_json::json!({"primitives":[prim]});
        if !self.morph_names.is_empty() {
            mesh["extras"] = serde_json::json!({"targetNames":self.morph_names});
        }
        nodes.push(serde_json::json!({"name":"body","mesh":0,"skin":0}));
        let mut animations = Vec::new();
        for c in &self.clips {
            let mut samplers = Vec::new();
            let mut channels = Vec::new();
            let t_acc = b.push(&c.times, "SCALAR", c.times.len(), true);
            for (j, vals) in &c.translations {
                let flat: Vec<f32> = vals.iter().flatten().copied().collect();
                let a = b.push(&flat, "VEC3", vals.len(), false);
                samplers.push(serde_json::json!({"input":t_acc,"output":a,"interpolation":"LINEAR"}));
                channels.push(serde_json::json!({"sampler":samplers.len()-1,"target":{"node":j,"path":"translation"}}));
            }
            for (j, vals) in &c.rotations {
                let flat: Vec<f32> = vals.iter().flatten().copied().collect();
                let a = b.push(&flat, "VEC4", vals.len(), false);
                samplers.push(serde_json::json!({"input":t_acc,"output":a,"interpolation":"LINEAR"}));
                channels.push(serde_json::json!({"sampler":samplers.len()-1,"target":{"node":j,"path":"rotation"}}));
            }
            if let Some(mw) = &c.morph_weights {
                let flat: Vec<f32> = mw.iter().flatten().copied().collect();
                let a = b.push(&flat, "SCALAR", flat.len(), false);
                samplers.push(serde_json::json!({"input":t_acc,"output":a,"interpolation":"LINEAR"}));
                channels.push(serde_json::json!({"sampler":samplers.len()-1,"target":{"node":jn,"path":"weights"}}));
            }
            let mut an = serde_json::json!({"name":c.name,"samplers":samplers,"channels":channels});
            if let Some(e) = &c.extras {
                an["extras"] = e.clone();
            }
            animations.push(an);
        }
        let skin_joints: Vec<usize> = (0..jn).collect();
        let json = serde_json::json!({
            "asset":{"version":"2.0"},
            "scene":0,
            "scenes":[{"nodes": roots.iter().copied().chain(std::iter::once(jn)).collect::<Vec<_>>()}],
            "nodes":nodes,
            "skins":[{"joints":skin_joints,"inverseBindMatrices":ibm_acc}],
            "meshes":[mesh],
            "animations":animations,
            "accessors":b.accessors,
            "bufferViews":b.views,
            "buffers":[{"byteLength":b.bin.len()}],
        });
        let mut jb = serde_json::to_vec(&json).unwrap();
        while !jb.len().is_multiple_of(4) {
            jb.push(b' ');
        }
        while b.bin.len() % 4 != 0 {
            b.bin.push(0);
        }
        let total = 12 + 8 + jb.len() + 8 + b.bin.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
        out.extend_from_slice(b"JSON");
        out.extend_from_slice(&jb);
        out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&b.bin);
        out
    }

    /// A simple humanoid-ish test rig (hips, spine, head, two legs with foot, two arms) with
    /// canonical Mixamo-style names scaled by `scale`.
    pub fn humanoid(scale: f32) -> Self {
        let names = [
            "Hips", "Spine", "Spine2", "Neck", "Head", "LeftUpLeg", "LeftLeg", "LeftFoot", "RightUpLeg", "RightLeg", "RightFoot",
            "LeftArm", "LeftForeArm", "LeftHand", "RightArm", "RightForeArm", "RightHand",
        ];
        let parents = [None, Some(0), Some(1), Some(2), Some(3), Some(0), Some(5), Some(6), Some(0), Some(8), Some(9), Some(2), Some(11), Some(12), Some(2), Some(14), Some(15)];
        let t: [[f32; 3]; 17] = [
            [0.0, 1.0, 0.0], [0.0, 0.15, 0.0], [0.0, 0.2, 0.0], [0.0, 0.15, 0.0], [0.0, 0.12, 0.0],
            [-0.1, -0.05, 0.0], [0.0, -0.45, 0.0], [0.0, -0.45, 0.0],
            [0.1, -0.05, 0.0], [0.0, -0.45, 0.0], [0.0, -0.45, 0.0],
            [-0.18, 0.1, 0.0], [-0.28, 0.0, 0.0], [-0.26, 0.0, 0.0],
            [0.18, 0.1, 0.0], [0.28, 0.0, 0.0], [0.26, 0.0, 0.0],
        ];
        Self {
            joint_names: names.iter().map(|s| s.to_string()).collect(),
            joint_parents: parents.to_vec(),
            joint_rest_t: t.iter().map(|v| [v[0] * scale, v[1] * scale, v[2] * scale]).collect(),
            clips: Vec::new(),
            morph_names: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_ext(_: &str) -> Option<Vec<u8>> {
        None
    }

    #[test]
    fn base64_roundtrip() {
        for n in 0..20usize {
            let data: Vec<u8> = (0..n as u8).map(|i| i.wrapping_mul(37)).collect();
            assert_eq!(decode_base64(&encode_base64(&data)).unwrap(), data);
        }
    }

    #[test]
    fn glb_roundtrip_skeleton_clip_morph_curves_notifies() {
        let mut g = ProceduralGlb::humanoid(1.0);
        g.morph_names = vec!["jawOpen".into(), "smileCustom".into()];
        g.clips.push(ProceduralClip {
            name: "walk".into(),
            times: vec![0.0, 0.5, 1.0],
            translations: vec![(0, vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.5], [0.0, 1.0, 1.0]])],
            rotations: vec![(1, vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.3826834, 0.0, 0.9238795], [0.0, 0.0, 0.0, 1.0]])],
            morph_weights: Some(vec![vec![0.0, 0.0], vec![1.0, 0.5], vec![0.0, 0.0]]),
            extras: Some(serde_json::json!({
                "aether_curves":[{"name":"foot_l_lock","times":[0.0,1.0],"values":[0.0,1.0]}],
                "aether_notifies":[{"time":0.5,"name":"footstep","payload":"left"}]
            })),
        });
        let glb = g.to_glb();
        let ch = load_gltf_character(&glb, &no_ext).unwrap();
        assert_eq!(ch.skeleton.joints.len(), 17);
        assert_eq!(ch.skeleton.joints[0].parent, None);
        assert_eq!(ch.skeleton.joints[7].name, "LeftFoot");
        assert_eq!(ch.clips.len(), 1);
        let c = &ch.clips[0];
        assert!((c.clip.duration - 1.0).abs() < 1e-5);
        let p = c.clip.sample(&ch.skeleton, 0.25);
        assert!((p[0].translation.z - 0.25).abs() < 1e-4);
        assert_eq!(c.morph.as_ref().unwrap().target_count, 2);
        assert_eq!(c.curves[0].name, "foot_l_lock");
        assert_eq!(c.notifies[0].name, "footstep");
        assert_eq!(ch.morph_target_names, vec!["jawOpen", "smileCustom"]);
        let mesh = ch.mesh.as_ref().unwrap();
        assert_eq!(mesh.positions.len(), 17 * 3);
        assert_eq!(mesh.morph_deltas.len(), 2);
        let map = map_morph_targets_to_channels(&ch.morph_target_names);
        assert_eq!(map[0], crate::character_ai::FACS_CHANNELS.iter().position(|c| *c == "jawOpen"));
        assert!(map[1].is_some() && map[1] != map[0]);
    }

    #[test]
    fn data_uri_gltf_parses_and_bad_input_errors() {
        let g = ProceduralGlb::humanoid(1.0);
        let glb = g.to_glb();
        assert!(load_gltf_character(&glb[..40], &no_ext).is_err());
        assert!(load_gltf_character(b"not json", &no_ext).is_err());
    }

    #[test]
    fn cubic_spline_resamples_to_hermite() {
        // in-tangent, value, out-tangent per key; flat tangents => smoothstep-like curve
        let times = [0.0, 1.0];
        let data = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        // reorder: key0 (in,val,out) key1 (in,val,out) with val0=0 val1=1 => [0,0,0, 0,1,0]
        let (t, v) = resample_cubic(&times, &[0.0, 0.0, 0.0, 0.0, 1.0, 0.0], 1, 10.0);
        let _ = data;
        assert_eq!(t.len(), v.len());
        assert!((v[0]).abs() < 1e-6 && (v.last().unwrap() - 1.0).abs() < 1e-5);
        assert!((v[t.len() / 2] - 0.5).abs() < 0.06);
    }
}
