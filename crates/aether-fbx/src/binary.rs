//! Binary FBX node records, versions 7.1–7.7.
//! 32-bit offsets below 7500, 64-bit from 7500. Array encoding 1 is zlib.

use std::io::Read;

use crate::FbxError;

const MAGIC: &[u8] = b"Kaydara FBX Binary  \x00\x1a\x00";
const MAX_NODES: usize = 200_000;
const MAX_DEPTH: u32 = 64;
const MAX_PROPS: usize = 10_000;
const MAX_ARRAY_ELEMS: usize = 4_000_000;
const MAX_BYTES: usize = 64 * 1024 * 1024;

pub(crate) const HEADER_LEN: usize = 27;

#[derive(Debug)]
pub(crate) enum Prop {
    I16(i16),
    Bool(bool),
    I32(i32),
    F32(f32),
    F64(f64),
    I64(i64),
    F32s(Vec<f32>),
    F64s(Vec<f64>),
    I64s(Vec<i64>),
    I32s(Vec<i32>),
    Bools(#[allow(dead_code)] Vec<bool>),
    Bytes(Vec<u8>),
}

#[derive(Debug)]
pub(crate) struct Node {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Node>,
}

struct Cur<'a> {
    data: &'a [u8],
    pos: usize,
    nodes: usize,
}

pub(crate) fn parse_tree(data: &[u8]) -> Result<(u32, Vec<Node>), FbxError> {
    if data.len() < HEADER_LEN || &data[..MAGIC.len()] != MAGIC {
        if data.len() < MAGIC.len() || !data.starts_with(b"Kaydara FBX Binary") {
            return Err(FbxError::BadMagic);
        }
        return Err(FbxError::Truncated {
            offset: data.len(),
            needed: HEADER_LEN,
        });
    }
    let version = u32::from_le_bytes(data[23..27].try_into().unwrap());
    if !matches!(version, 7100 | 7200 | 7300 | 7400 | 7500 | 7600 | 7700) {
        return Err(FbxError::Unsupported { version });
    }
    let wide = version >= 7500;
    let sentinel = if wide { 25 } else { 13 };
    let mut cur = Cur {
        data,
        pos: HEADER_LEN,
        nodes: 0,
    };
    let mut roots = Vec::new();
    let mut saw_null = false;
    while cur.pos < data.len() {
        if data.len() - cur.pos < sentinel {
            break;
        }
        match parse_node(&mut cur, wide, 0, data.len())? {
            Some(node) => roots.push(node),
            None => {
                saw_null = true;
                break;
            }
        }
    }
    if roots.is_empty() && !saw_null {
        return Err(FbxError::Truncated {
            offset: cur.pos,
            needed: sentinel,
        });
    }
    Ok((version, roots))
}

fn parse_node(
    cur: &mut Cur<'_>,
    wide: bool,
    depth: u32,
    limit: usize,
) -> Result<Option<Node>, FbxError> {
    if depth > MAX_DEPTH {
        return Err(FbxError::Corrupt {
            offset: cur.pos,
            message: "node nesting exceeds 64",
        });
    }
    let start = cur.pos;
    let end = read_off(cur, wide)?;
    let nprops = read_off(cur, wide)?;
    let proplen = read_off(cur, wide)?;
    if end == 0 && nprops == 0 && proplen == 0 {
        let name_len = cur.u8()?;
        if name_len != 0 {
            return Err(FbxError::Corrupt {
                offset: start,
                message: "null node record is not zero",
            });
        }
        return Ok(None);
    }
    if end <= start || end > limit {
        return Err(if end > cur.data.len() {
            FbxError::Truncated {
                offset: start,
                needed: end.saturating_sub(cur.data.len()),
            }
        } else {
            FbxError::Corrupt {
                offset: start,
                message: "node end offset out of range",
            }
        });
    }
    cur.nodes += 1;
    if cur.nodes > MAX_NODES {
        return Err(FbxError::Corrupt {
            offset: start,
            message: "too many nodes",
        });
    }
    let name_len = cur.u8()? as usize;
    let name_bytes = cur.take(name_len)?;
    let name = String::from_utf8_lossy(name_bytes).into_owned();
    if nprops > MAX_PROPS || proplen > MAX_BYTES {
        return Err(FbxError::Corrupt {
            offset: start,
            message: "property list too large",
        });
    }
    let prop_end = cur.pos.checked_add(proplen).ok_or(FbxError::Corrupt {
        offset: start,
        message: "property list overflows",
    })?;
    if prop_end > end {
        return Err(FbxError::Corrupt {
            offset: start,
            message: "property list runs past node end",
        });
    }
    let mut props = Vec::with_capacity(nprops);
    for _ in 0..nprops {
        props.push(parse_prop(cur)?);
        if cur.pos > prop_end {
            return Err(FbxError::Corrupt {
                offset: cur.pos,
                message: "properties exceed propertyListLen",
            });
        }
    }
    if cur.pos < prop_end {
        cur.pos = prop_end;
    }
    let sentinel = if wide { 25 } else { 13 };
    let mut children = Vec::new();
    while cur.pos < end {
        if end - cur.pos < sentinel {
            return Err(FbxError::Corrupt {
                offset: cur.pos,
                message: "truncated child record",
            });
        }
        match parse_node(cur, wide, depth + 1, end)? {
            Some(child) => children.push(child),
            None => break,
        }
    }
    if cur.pos != end {
        return Err(FbxError::Corrupt {
            offset: cur.pos,
            message: "node did not end at endOffset",
        });
    }
    Ok(Some(Node {
        name,
        props,
        children,
    }))
}

fn parse_prop(cur: &mut Cur<'_>) -> Result<Prop, FbxError> {
    let ty = cur.u8()?;
    Ok(match ty {
        b'Y' => Prop::I16(cur.i16()?),
        b'C' => Prop::Bool(cur.u8()? != 0),
        b'I' => Prop::I32(cur.i32()?),
        b'F' => Prop::F32(cur.f32()?),
        b'D' => Prop::F64(cur.f64()?),
        b'L' => Prop::I64(cur.i64()?),
        b'f' => Prop::F32s(decode_f32(&read_array(cur, 4)?)?),
        b'd' => Prop::F64s(decode_f64(&read_array(cur, 8)?)?),
        b'l' => Prop::I64s(decode_i64(&read_array(cur, 8)?)?),
        b'i' => Prop::I32s(decode_i32(&read_array(cur, 4)?)?),
        b'b' => Prop::Bools(read_array(cur, 1)?.into_iter().map(|b| b != 0).collect()),
        b'S' | b'R' => {
            let len = cur.u32()? as usize;
            if len > MAX_BYTES {
                return Err(FbxError::Corrupt {
                    offset: cur.pos,
                    message: "string or raw property too large",
                });
            }
            Prop::Bytes(cur.take(len)?.to_vec())
        }
        _ => {
            return Err(FbxError::Corrupt {
                offset: cur.pos.saturating_sub(1),
                message: "unknown property type",
            })
        }
    })
}

fn read_array(cur: &mut Cur<'_>, stride: usize) -> Result<Vec<u8>, FbxError> {
    let count = cur.u32()? as usize;
    let encoding = cur.u32()?;
    let comp_len = cur.u32()? as usize;
    if count > MAX_ARRAY_ELEMS {
        return Err(FbxError::Corrupt {
            offset: cur.pos,
            message: "array length exceeds limit",
        });
    }
    let raw_len = count.checked_mul(stride).ok_or(FbxError::Corrupt {
        offset: cur.pos,
        message: "array byte length overflows",
    })?;
    if raw_len > MAX_BYTES || comp_len > MAX_BYTES {
        return Err(FbxError::Corrupt {
            offset: cur.pos,
            message: "array byte length exceeds limit",
        });
    }
    if count == 0 {
        let _ = cur.take(comp_len)?;
        return Ok(Vec::new());
    }
    let bytes = match encoding {
        0 => {
            if comp_len != raw_len {
                return Err(FbxError::Corrupt {
                    offset: cur.pos,
                    message: "uncompressed array length mismatch",
                });
            }
            cur.take(comp_len)?.to_vec()
        }
        1 => {
            let src = cur.take(comp_len)?;
            inflate(src, raw_len, cur.pos)?
        }
        _ => {
            return Err(FbxError::Corrupt {
                offset: cur.pos,
                message: "unknown array encoding",
            })
        }
    };
    if bytes.len() != raw_len {
        return Err(FbxError::Corrupt {
            offset: cur.pos,
            message: "array decoded length mismatch",
        });
    }
    Ok(bytes)
}

fn inflate(src: &[u8], expected: usize, offset: usize) -> Result<Vec<u8>, FbxError> {
    let mut dec = flate2::read::ZlibDecoder::new(src);
    let mut out = vec![0u8; expected];
    dec.read_exact(&mut out).map_err(|_| FbxError::Inflate {
        offset,
        message: "zlib array did not inflate to the declared size",
    })?;
    Ok(out)
}

fn decode_f32(bytes: &[u8]) -> Result<Vec<f32>, FbxError> {
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect())
}
fn decode_f64(bytes: &[u8]) -> Result<Vec<f64>, FbxError> {
    Ok(bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| f64::from_le_bytes(*c))
        .collect())
}
fn decode_i32(bytes: &[u8]) -> Result<Vec<i32>, FbxError> {
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| i32::from_le_bytes(*c))
        .collect())
}
fn decode_i64(bytes: &[u8]) -> Result<Vec<i64>, FbxError> {
    Ok(bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| i64::from_le_bytes(*c))
        .collect())
}

fn copy4(c: &[u8]) -> [u8; 4] {
    let mut a = [0; 4];
    a.copy_from_slice(c);
    a
}
fn copy8(c: &[u8]) -> [u8; 8] {
    let mut a = [0; 8];
    a.copy_from_slice(c);
    a
}

fn read_off(cur: &mut Cur<'_>, wide: bool) -> Result<usize, FbxError> {
    if wide {
        let v = cur.u64()?;
        usize::try_from(v).map_err(|_| FbxError::Corrupt {
            offset: cur.pos,
            message: "64-bit offset does not fit usize",
        })
    } else {
        Ok(cur.u32()? as usize)
    }
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FbxError> {
        let end = self.pos.checked_add(n).ok_or(FbxError::Truncated {
            offset: self.pos,
            needed: n,
        })?;
        if end > self.data.len() {
            return Err(FbxError::Truncated {
                offset: self.pos,
                needed: end - self.data.len(),
            });
        }
        let out = &self.data[self.pos..end];
        self.pos = end;
        Ok(out)
    }
    fn u8(&mut self) -> Result<u8, FbxError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, FbxError> {
        Ok(u32::from_le_bytes(copy4(self.take(4)?)))
    }
    fn u64(&mut self) -> Result<u64, FbxError> {
        Ok(u64::from_le_bytes(copy8(self.take(8)?)))
    }
    fn i16(&mut self) -> Result<i16, FbxError> {
        let mut a = [0; 2];
        a.copy_from_slice(self.take(2)?);
        Ok(i16::from_le_bytes(a))
    }
    fn i32(&mut self) -> Result<i32, FbxError> {
        Ok(self.u32()? as i32)
    }
    fn i64(&mut self) -> Result<i64, FbxError> {
        Ok(self.u64()? as i64)
    }
    fn f32(&mut self) -> Result<f32, FbxError> {
        Ok(f32::from_le_bytes(copy4(self.take(4)?)))
    }
    fn f64(&mut self) -> Result<f64, FbxError> {
        Ok(f64::from_le_bytes(copy8(self.take(8)?)))
    }
}

impl Node {
    pub(crate) fn child<'a>(&'a self, name: &str) -> Option<&'a Node> {
        self.children.iter().find(|c| c.name == name)
    }
    pub(crate) fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.name == name)
    }
    pub(crate) fn first_string(&self) -> Option<String> {
        self.props.iter().find_map(Prop::as_string)
    }
    pub(crate) fn f64_array(&self) -> Option<&[f64]> {
        self.props.iter().find_map(|p| match p {
            Prop::F64s(v) => Some(v.as_slice()),
            _ => None,
        })
    }
    pub(crate) fn f32_array(&self) -> Option<&[f32]> {
        self.props.iter().find_map(|p| match p {
            Prop::F32s(v) => Some(v.as_slice()),
            _ => None,
        })
    }
    pub(crate) fn i32_array(&self) -> Option<&[i32]> {
        self.props.iter().find_map(|p| match p {
            Prop::I32s(v) => Some(v.as_slice()),
            _ => None,
        })
    }
    pub(crate) fn i64_array(&self) -> Option<&[i64]> {
        self.props.iter().find_map(|p| match p {
            Prop::I64s(v) => Some(v.as_slice()),
            _ => None,
        })
    }
}

impl Prop {
    pub(crate) fn as_string(&self) -> Option<String> {
        match self {
            Prop::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        }
    }
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match *self {
            Prop::I64(v) => Some(v),
            Prop::I32(v) => Some(i64::from(v)),
            Prop::I16(v) => Some(i64::from(v)),
            Prop::Bool(v) => Some(i64::from(v)),
            _ => None,
        }
    }
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match *self {
            Prop::F64(v) => Some(v),
            Prop::F32(v) => Some(f64::from(v)),
            Prop::I64(v) => Some(v as f64),
            Prop::I32(v) => Some(f64::from(v)),
            Prop::I16(v) => Some(f64::from(v)),
            _ => None,
        }
    }
}

pub(crate) fn child_string(node: &Node, name: &str) -> Option<String> {
    node.child(name).and_then(Node::first_string)
}

pub(crate) fn child_f64s(node: &Node, name: &str) -> Option<Vec<f64>> {
    let child = node.child(name)?;
    if let Some(v) = child.f64_array() {
        return Some(v.to_vec());
    }
    child
        .f32_array()
        .map(|v| v.iter().map(|n| f64::from(*n)).collect())
}

pub(crate) fn child_i32s(node: &Node, name: &str) -> Option<Vec<i32>> {
    node.child(name)
        .and_then(|c| c.i32_array().map(|v| v.to_vec()))
}

pub(crate) fn child_i64s(node: &Node, name: &str) -> Option<Vec<i64>> {
    let child = node.child(name)?;
    if let Some(v) = child.i64_array() {
        return Some(v.to_vec());
    }
    child
        .i32_array()
        .map(|v| v.iter().map(|n| i64::from(*n)).collect())
}

pub(crate) fn fbx_name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}
