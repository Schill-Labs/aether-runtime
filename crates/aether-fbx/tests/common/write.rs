//! Minimal binary FBX writer for synthetic fixtures. Not a general exporter.

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;

pub struct Node {
    pub name: String,
    pub props: Vec<Prop>,
    pub children: Vec<Node>,
}

pub enum Prop {
    I16(i16),
    Bool(bool),
    I32(i32),
    F32(f32),
    F64(f64),
    I64(i64),
    Bytes(Vec<u8>),
    F64s(Vec<f64>, bool),
    F32s(Vec<f32>, bool),
    I32s(Vec<i32>, bool),
    I64s(Vec<i64>, bool),
    Bools(Vec<bool>, bool),
}

pub fn write_fbx(version: u32, nodes: &[Node]) -> Vec<u8> {
    let wide = version >= 7500;
    let mut buf = b"Kaydara FBX Binary  \x00\x1a\x00".to_vec();
    buf.extend_from_slice(&version.to_le_bytes());
    for node in nodes {
        write_node(&mut buf, node, wide);
    }
    buf.extend(std::iter::repeat_n(0, if wide { 25 } else { 13 }));
    buf
}

fn write_node(buf: &mut Vec<u8>, node: &Node, wide: bool) {
    let start = buf.len();
    let name = node.name.as_bytes();
    let header = if wide { 25 } else { 13 };
    buf.extend(std::iter::repeat_n(0, header + name.len()));
    buf[start + header - 1] = u8::try_from(name.len()).unwrap_or(255);
    buf[start + header..start + header + name.len()].copy_from_slice(name);
    let prop_start = buf.len();
    for prop in &node.props {
        write_prop(buf, prop);
    }
    let prop_len = buf.len() - prop_start;
    for child in &node.children {
        write_node(buf, child, wide);
    }
    if !node.children.is_empty() {
        buf.extend(std::iter::repeat_n(0, if wide { 25 } else { 13 }));
    }
    let end = buf.len();
    patch(buf, start, wide, end, node.props.len(), prop_len);
}

fn patch(buf: &mut [u8], at: usize, wide: bool, end: usize, nprops: usize, prop_len: usize) {
    if wide {
        buf[at..at + 8].copy_from_slice(&(end as u64).to_le_bytes());
        buf[at + 8..at + 16].copy_from_slice(&(nprops as u64).to_le_bytes());
        buf[at + 16..at + 24].copy_from_slice(&(prop_len as u64).to_le_bytes());
    } else {
        buf[at..at + 4].copy_from_slice(&(end as u32).to_le_bytes());
        buf[at + 4..at + 8].copy_from_slice(&(nprops as u32).to_le_bytes());
        buf[at + 8..at + 12].copy_from_slice(&(prop_len as u32).to_le_bytes());
    }
}

fn write_prop(buf: &mut Vec<u8>, prop: &Prop) {
    match prop {
        Prop::I16(v) => {
            buf.push(b'Y');
            buf.extend_from_slice(&v.to_le_bytes());
        }
        Prop::Bool(v) => {
            buf.push(b'C');
            buf.push(u8::from(*v));
        }
        Prop::I32(v) => {
            buf.push(b'I');
            buf.extend_from_slice(&v.to_le_bytes());
        }
        Prop::F32(v) => {
            buf.push(b'F');
            buf.extend_from_slice(&v.to_le_bytes());
        }
        Prop::F64(v) => {
            buf.push(b'D');
            buf.extend_from_slice(&v.to_le_bytes());
        }
        Prop::I64(v) => {
            buf.push(b'L');
            buf.extend_from_slice(&v.to_le_bytes());
        }
        Prop::Bytes(v) => {
            buf.push(b'S');
            buf.extend_from_slice(&(v.len() as u32).to_le_bytes());
            buf.extend_from_slice(v);
        }
        Prop::F64s(v, compress) => write_array(buf, b'd', 8, v.len(), compress, |out| {
            for n in v {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }),
        Prop::F32s(v, compress) => write_array(buf, b'f', 4, v.len(), compress, |out| {
            for n in v {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }),
        Prop::I32s(v, compress) => write_array(buf, b'i', 4, v.len(), compress, |out| {
            for n in v {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }),
        Prop::I64s(v, compress) => write_array(buf, b'l', 8, v.len(), compress, |out| {
            for n in v {
                out.extend_from_slice(&n.to_le_bytes());
            }
        }),
        Prop::Bools(v, compress) => write_array(buf, b'b', 1, v.len(), compress, |out| {
            for n in v {
                out.push(u8::from(*n));
            }
        }),
    }
}

fn write_array(
    buf: &mut Vec<u8>,
    ty: u8,
    stride: usize,
    count: usize,
    compress: &bool,
    fill: impl FnOnce(&mut Vec<u8>),
) {
    buf.push(ty);
    buf.extend_from_slice(&(count as u32).to_le_bytes());
    let mut raw = Vec::with_capacity(count * stride);
    fill(&mut raw);
    if *compress && !raw.is_empty() {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw).expect("compress");
        let packed = enc.finish().expect("finish");
        buf.extend_from_slice(&1u32.to_le_bytes());
        buf.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        buf.extend_from_slice(&packed);
    } else {
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        buf.extend_from_slice(&raw);
    }
}

pub fn n(name: &str, props: Vec<Prop>, children: Vec<Node>) -> Node {
    Node {
        name: name.into(),
        props,
        children,
    }
}

pub fn s(text: &str) -> Prop {
    Prop::Bytes(text.as_bytes().to_vec())
}

pub fn raw_name(name: &str, class: &str) -> Prop {
    Prop::Bytes(format!("{name}\0\x01{class}").into_bytes())
}

pub fn p3(name: &str, typ: &str, v: [f64; 3]) -> Node {
    n(
        "P",
        vec![
            s(name),
            s(typ),
            s(""),
            s("A"),
            Prop::F64(v[0]),
            Prop::F64(v[1]),
            Prop::F64(v[2]),
        ],
        vec![],
    )
}

pub fn p1(name: &str, typ: &str, v: f64) -> Node {
    n(
        "P",
        vec![s(name), s(typ), s(""), s(""), Prop::F64(v)],
        vec![],
    )
}

pub fn pi(name: &str, v: i32) -> Node {
    n(
        "P",
        vec![s(name), s("int"), s("Integer"), s(""), Prop::I32(v)],
        vec![],
    )
}

pub fn pl(name: &str, v: i64) -> Node {
    n(
        "P",
        vec![s(name), s("KTime"), s("Time"), s(""), Prop::I64(v)],
        vec![],
    )
}

pub fn obj(kind: &str, id: i64, name: &str, class: &str, children: Vec<Node>) -> Node {
    n(
        kind,
        vec![Prop::I64(id), raw_name(name, kind), s(class)],
        children,
    )
}

pub fn oo(child: i64, parent: i64) -> Node {
    n(
        "C",
        vec![s("OO"), Prop::I64(child), Prop::I64(parent)],
        vec![],
    )
}

pub fn op(child: i64, parent: i64, prop: &str) -> Node {
    n(
        "C",
        vec![s("OP"), Prop::I64(child), Prop::I64(parent), s(prop)],
        vec![],
    )
}

pub fn settings(unit: f64, up: i32, sign: i32) -> Node {
    n(
        "GlobalSettings",
        vec![],
        vec![n(
            "Properties70",
            vec![],
            vec![
                p1("UnitScaleFactor", "double", unit),
                pi("UpAxis", up),
                pi("UpAxisSign", sign),
            ],
        )],
    )
}

pub fn array_node(name: &str, prop: Prop) -> Node {
    n(name, vec![prop], vec![])
}

pub fn string_node(name: &str, text: &str) -> Node {
    n(name, vec![s(text)], vec![])
}
