use crate::compile::Expr;
use crate::validate::channel;
use crate::{BinaryOp, Node, UnaryOp, Value, ValueType};

pub(crate) fn fold(
    node: &Node,
    ty: ValueType,
    ids: &[usize],
    expressions: &[Expr<'_>],
) -> Option<Value> {
    if let Node::Constant(value) = node {
        return Some(*value);
    }

    let mut values = [Value::Float(0.0); 4];
    for (slot, &id) in values.iter_mut().zip(ids) {
        *slot = expressions[id].constant?;
    }
    let [a, b, c, _] = values;
    let lane = |v: &Value, i: usize| {
        let lanes = v.lanes();
        lanes[if lanes.len() == 1 { 0 } else { i }]
    };
    let mut lanes = [0.0; 4];
    let result = &mut lanes[..ty.lanes()];
    match node {
        Node::Unary { op, .. } => {
            for (out, &x) in result.iter_mut().zip(a.lanes()) {
                *out = match op {
                    UnaryOp::Negate => -x,
                    UnaryOp::Abs => x.abs(),
                    UnaryOp::Floor => x.floor(),
                    UnaryOp::Fract => x - x.floor(),
                    UnaryOp::Saturate => x.clamp(0.0, 1.0),
                    // Keep normalization on the shader backend to use its WGSL precision.
                    UnaryOp::Normalize => return None,
                };
            }
        }
        Node::Binary {
            op: BinaryOp::Dot, ..
        } => {
            let mut products = a.lanes().iter().zip(b.lanes()).map(|(x, y)| x * y);
            let first = products.next()?;
            result[0] = products.fold(first, |sum, product| sum + product);
        }
        Node::Binary {
            op: BinaryOp::Cross,
            ..
        } => {
            for (out, (i, j)) in result.iter_mut().zip([(1, 2), (2, 0), (0, 1)]) {
                *out = lane(&a, i) * lane(&b, j) - lane(&a, j) * lane(&b, i);
            }
        }
        Node::Binary { op, .. } => {
            for (i, out) in result.iter_mut().enumerate() {
                let (x, y) = (lane(&a, i), lane(&b, i));
                *out = match op {
                    BinaryOp::Add => x + y,
                    BinaryOp::Subtract => x - y,
                    BinaryOp::Multiply => x * y,
                    BinaryOp::Divide => x / y,
                    // Select a fixed operand on ties, including +0.0 versus -0.0.
                    BinaryOp::Min => {
                        if x <= y {
                            x
                        } else {
                            y
                        }
                    }
                    BinaryOp::Max => {
                        if x >= y {
                            x
                        } else {
                            y
                        }
                    }
                    // Host libm can round pow differently across targets.
                    BinaryOp::Pow => return None,
                    BinaryOp::Dot | BinaryOp::Cross => unreachable!("handled above"),
                };
            }
        }
        Node::Lerp { .. } => {
            for (i, out) in result.iter_mut().enumerate() {
                let t = lane(&c, i);
                *out = lane(&a, i) * (1.0 - t) + lane(&b, i) * t;
            }
        }
        Node::Panner { .. } => {
            for (i, out) in result.iter_mut().enumerate() {
                *out = lane(&a, i) + lane(&b, i) * lane(&c, 0);
            }
        }
        Node::Swizzle { components, .. } => {
            for (out, ch) in result.iter_mut().zip(components.bytes()) {
                *out = lane(&a, channel(ch)?);
            }
        }
        Node::Compose(_) => {
            for (out, component) in result.iter_mut().zip(values) {
                *out = lane(&component, 0);
            }
        }
        _ => return None,
    }
    let value = Value::from_lanes(result);
    value.finite().then_some(value)
}
