//! A small runner for neural networks stored as ONNX: just the operations that the model of the
//! strong noise filter needs, on the processor, with fixed sizes. A whole runtime would be
//! several times as large as the rest of the app.
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub struct Tensor {
    pub shape: Vec<usize>,
    pub data: Arc<Vec<f32>>,
}

impl Tensor {
    pub fn new(shape: &[usize], data: Vec<f32>) -> Self {
        debug_assert_eq!(shape.iter().product::<usize>(), data.len());
        Tensor { shape: shape.into(), data: Arc::new(data) }
    }
}

#[derive(Debug)]
enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Sqrt,
    Log,
    Relu,
    Sigmoid,
    Tanh,
    /// One number, or summed up, along an axis
    ReduceSum {
        axes: Vec<i64>,
        keep: bool,
    },
    /// (axis, start, end, step)
    Slice(Vec<(i64, i64, i64, usize)>),
    /// Reshape, Flatten, Squeeze and Unsqueeze only give the same numbers another shape
    Reshape(Shape),
    Gather {
        axis: i64,
        index: usize,
    },
    Concat(i64),
    Transpose(Vec<usize>),
    Split {
        axis: i64,
        sizes: Vec<usize>,
    },
    PadReflect(Vec<usize>),
    Conv {
        strides: [usize; 2],
        pads: [usize; 4],
        groups: usize,
    },
    /// For each direction the weights of the input and of the memory
    Gru {
        hidden: usize,
        weights: Vec<[Matrix; 2]>,
    },
    MatMul,
    Gemm(Matrix),
    LayerNorm(f32),
}

/// Weights in the order in which the processor needs them: blocks of rows, and in them column by column
#[derive(Debug, Default)]
struct Matrix {
    rows: usize,
    data: Vec<f32>,
}

impl Matrix {
    fn new(rows: usize, data: &[f32]) -> Self {
        let width = data.len() / rows;
        let mut packed = Vec::with_capacity(data.len());
        for block in data.chunks(fast::ROWS * width) {
            (0..width).for_each(|column| packed.extend(block.iter().skip(column).step_by(width)));
        }
        Matrix { rows, data: packed }
    }

    /// out += matrix * x
    fn times(&self, x: &[f32], out: &mut [f32]) {
        fast::times(&self.data, x, out);
    }
}

#[derive(Debug)]
enum Shape {
    To(Vec<i64>),
    Flat(i64),
    Without(Vec<i64>),
    With(Vec<i64>),
}

struct Node {
    op: Op,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    /// Values nobody needs after this node
    done: Vec<usize>,
}

pub struct Network {
    nodes: Vec<Node>,
    values: Vec<Tensor>,
    inputs: Vec<usize>,
    outputs: Vec<usize>,
    pub about: HashMap<String, String>,
}

/// The fields of a protobuf message
enum Field<'a> {
    Number(u64),
    Float(f32),
    Bytes(&'a [u8]),
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (first, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(first & 127) << shift;
        if first & 128 == 0 {
            return Some(value);
        }
    }
    None
}

fn fields(mut bytes: &[u8]) -> impl Iterator<Item = (u64, Field<'_>)> {
    std::iter::from_fn(move || {
        let key = varint(&mut bytes)?;
        let field = match key & 7 {
            0 => Field::Number(varint(&mut bytes)?),
            2 => {
                let length = varint(&mut bytes)? as usize;
                let (data, rest) = bytes.split_at_checked(length)?;
                bytes = rest;
                Field::Bytes(data)
            }
            5 => {
                let (data, rest) = bytes.split_first_chunk::<4>()?;
                bytes = rest;
                Field::Float(f32::from_le_bytes(*data))
            }
            _ => return None,
        };
        Some((key >> 3, field))
    })
}

/// A list of whole numbers, packed or not
fn numbers(field: &Field, out: &mut Vec<i64>) {
    match *field {
        Field::Number(n) => out.push(n as i64),
        Field::Bytes(mut data) => {
            while let Some(n) = varint(&mut data) {
                out.push(n as i64);
            }
        }
        Field::Float(_) => {}
    }
}

fn text(field: &Field) -> String {
    if let Field::Bytes(data) = field { String::from_utf8_lossy(data).into_owned() } else { String::new() }
}

#[derive(Default)]
struct Raw {
    shape: Vec<usize>,
    floats: Vec<f32>,
    whole: Vec<i64>,
}

fn constant(bytes: &[u8]) -> (String, Raw) {
    let (mut name, mut raw, mut kind, mut data, mut shape) = (String::new(), Raw::default(), 0, &[][..], Vec::new());
    for (number, field) in fields(bytes) {
        match (number, &field) {
            (1, _) => numbers(&field, &mut shape),
            (2, Field::Number(n)) => kind = *n,
            (4, Field::Bytes(d)) => raw.floats = d.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
            (7, _) => numbers(&field, &mut raw.whole),
            (8, _) => name = text(&field),
            (9, Field::Bytes(d)) => data = d,
            _ => {}
        }
    }
    raw.shape = shape.iter().map(|n| *n as usize).collect();
    match kind {
        1 if !data.is_empty() => raw.floats = data.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
        10 => raw.floats = data.as_chunks().0.iter().map(|b| half(u16::from_le_bytes(*b))).collect(),
        7 if !data.is_empty() => raw.whole = data.as_chunks().0.iter().map(|b| i64::from_le_bytes(*b)).collect(),
        _ => {}
    }
    (name, raw)
}

/// A number with 16 bits
fn half(bits: u16) -> f32 {
    let (sign, exponent, rest) = (u32::from(bits >> 15) << 31, u32::from(bits >> 10 & 31), u32::from(bits & 1023));
    match exponent {
        0 => f32::from_bits(sign | (rest as f32 / 16_777_216.0).to_bits()),
        _ => f32::from_bits(sign | (exponent + 112) << 23 | rest << 13),
    }
}

#[derive(Default)]
struct Attributes {
    whole: HashMap<String, Vec<i64>>,
    float: HashMap<String, f32>,
}

impl Attributes {
    fn read(&mut self, bytes: &[u8]) {
        let (mut name, mut whole) = (String::new(), Vec::new());
        let mut float = None;
        for (number, field) in fields(bytes) {
            match (number, &field) {
                (1, _) => name = text(&field),
                (2, Field::Float(f)) => float = Some(*f),
                (3 | 8, _) => numbers(&field, &mut whole),
                _ => {}
            }
        }
        if let Some(f) = float {
            self.float.insert(name.clone(), f);
        }
        self.whole.insert(name, whole);
    }

    fn one(&self, name: &str, otherwise: i64) -> i64 {
        self.whole.get(name).and_then(|v| v.first().copied()).unwrap_or(otherwise)
    }

    fn all(&self, name: &str) -> Vec<i64> {
        self.whole.get(name).cloned().unwrap_or_default()
    }
}

fn at(axis: i64, rank: usize) -> usize {
    if axis < 0 { (axis + rank as i64) as usize } else { axis as usize }
}

fn sizes(numbers: &[i64]) -> Vec<usize> {
    numbers.iter().map(|n| *n as usize).collect()
}

impl Network {
    pub fn read(bytes: &[u8]) -> Result<Network, String> {
        let mut net = Network { nodes: Vec::new(), values: Vec::new(), inputs: Vec::new(), outputs: Vec::new(), about: HashMap::new() };
        let mut graph = &[][..];
        for (number, field) in fields(bytes) {
            match (number, field) {
                (7, Field::Bytes(g)) => graph = g,
                (14, Field::Bytes(entry)) => {
                    let pair: Vec<String> = fields(entry).map(|(_, f)| text(&f)).collect();
                    if let [key, value] = &pair[..] {
                        net.about.insert(key.clone(), value.clone());
                    }
                }
                _ => {}
            }
        }
        let mut names: HashMap<String, usize> = HashMap::new();
        let mut whole: HashMap<String, Vec<i64>> = HashMap::new();
        for (_, field) in fields(graph).filter(|f| f.0 == 5) {
            let Field::Bytes(bytes) = field else { continue };
            let (name, raw) = constant(bytes);
            if raw.floats.is_empty() {
                whole.insert(name, raw.whole);
            } else {
                names.insert(name, net.values.len());
                net.values.push(Tensor::new(&raw.shape, raw.floats));
            }
        }
        let constants = net.values.len();
        let slot = |names: &mut HashMap<String, usize>, name: String, values: &mut Vec<Tensor>| {
            *names.entry(name).or_insert_with(|| {
                values.push(Tensor::default());
                values.len() - 1
            })
        };
        for (number, field) in fields(graph) {
            let Field::Bytes(bytes) = field else { continue };
            let name = |bytes| fields(bytes).find(|f| f.0 == 1).map(|f| text(&f.1)).unwrap_or_default();
            match number {
                11 => net.inputs.push(slot(&mut names, name(bytes), &mut net.values)),
                12 => net.outputs.push(slot(&mut names, name(bytes), &mut net.values)),
                1 => {
                    let (mut inputs, mut outputs, mut kind, mut more) = (Vec::new(), Vec::new(), String::new(), Attributes::default());
                    for (number, field) in fields(bytes) {
                        match (number, &field) {
                            (1, _) => inputs.push(text(&field)),
                            (2, _) => outputs.push(text(&field)),
                            (4, _) => kind = text(&field),
                            (5, Field::Bytes(a)) => more.read(a),
                            _ => {}
                        }
                    }
                    let fixed = |i: usize| inputs.get(i).and_then(|n| whole.get(n)).cloned().unwrap_or_default();
                    let weights =
                        |i: usize| inputs.get(i).and_then(|n| names.get(n)).map(|v| &net.values[*v]).filter(|v| !v.data.is_empty()).ok_or(format!("{kind} without fixed weights"));
                    let op = match kind.as_str() {
                        "Add" => Op::Add,
                        "Sub" => Op::Sub,
                        "Mul" => Op::Mul,
                        "Div" => Op::Div,
                        "Pow" => Op::Pow,
                        "Sqrt" => Op::Sqrt,
                        "Log" => Op::Log,
                        "Relu" => Op::Relu,
                        "Sigmoid" => Op::Sigmoid,
                        "Tanh" => Op::Tanh,
                        "ReduceSum" => Op::ReduceSum { axes: fixed(1), keep: more.one("keepdims", 1) != 0 },
                        "Slice" => {
                            let (from, to, axes, steps) = (fixed(1), fixed(2), fixed(3), fixed(4));
                            Op::Slice((0..from.len()).map(|i| (axes.get(i).copied().unwrap_or(i as i64), from[i], to[i], steps.get(i).map_or(1, |s| *s as usize))).collect())
                        }
                        "Reshape" => Op::Reshape(Shape::To(fixed(1))),
                        "Flatten" => Op::Reshape(Shape::Flat(more.one("axis", 1))),
                        "Squeeze" => Op::Reshape(Shape::Without(fixed(1))),
                        "Unsqueeze" => Op::Reshape(Shape::With(fixed(1))),
                        "Gather" => Op::Gather { axis: more.one("axis", 0), index: fixed(1).first().copied().ok_or("Gather without a fixed index")? as usize },
                        "Concat" => Op::Concat(more.one("axis", 0)),
                        "Transpose" => Op::Transpose(sizes(&more.all("perm"))),
                        "Split" => Op::Split { axis: more.one("axis", 0), sizes: sizes(&fixed(1)) },
                        "Pad" => Op::PadReflect(sizes(&fixed(1))),
                        "Conv" => {
                            let pair = |name| <[usize; 2]>::try_from(sizes(&more.all(name))).map_err(|_| "Conv is not flat");
                            Op::Conv {
                                strides: pair("strides")?,
                                pads: sizes(&more.all("pads")).try_into().map_err(|_| "Conv without pads")?,
                                groups: more.one("group", 1) as usize,
                            }
                        }
                        "GRU" => {
                            let hidden = more.one("hidden_size", 0) as usize;
                            let part = |i, d| {
                                let all: &Tensor = weights(i)?;
                                let size = all.data.len() / all.shape[0];
                                Ok::<_, String>(Matrix::new(3 * hidden, &all.data[d * size..][..size]))
                            };
                            let directions = weights(1)?.shape[0];
                            Op::Gru { hidden, weights: (0..directions).map(|d| Ok([part(1, d)?, part(2, d)?])).collect::<Result<_, String>>()? }
                        }
                        "MatMul" => Op::MatMul,
                        "Gemm" => weights(1).map(|w| Op::Gemm(Matrix::new(w.shape[0], &w.data)))?,
                        "LayerNormalization" => Op::LayerNorm(more.float.get("epsilon").copied().unwrap_or(1e-5)),
                        other => return Err(format!("the model needs {other}")),
                    };
                    // whole numbers are part of the operation already
                    let inputs = inputs.into_iter().filter(|n| !n.is_empty() && !whole.contains_key(n)).map(|n| slot(&mut names, n, &mut net.values)).collect();
                    let outputs = outputs.into_iter().filter(|n| !n.is_empty()).map(|n| slot(&mut names, n, &mut net.values)).collect();
                    net.nodes.push(Node { op, inputs, outputs, done: Vec::new() });
                }
                _ => {}
            }
        }
        let mut last: HashMap<usize, usize> = HashMap::new();
        for (i, node) in net.nodes.iter().enumerate() {
            node.inputs.iter().filter(|v| **v >= constants && !net.outputs.contains(v)).for_each(|v| _ = last.insert(*v, i));
        }
        last.into_iter().for_each(|(value, node)| net.nodes[node].done.push(value));
        // what is packed into a matrix is not needed a second time
        let packed = |n: &Node, i: usize| i == 1 && matches!(n.op, Op::Gemm(_)) || (i == 1 || i == 2) && matches!(n.op, Op::Gru { .. });
        for v in 0..constants {
            if net.nodes.iter().all(|n| n.inputs.iter().enumerate().all(|(i, u)| *u != v || packed(n, i))) {
                net.values[v] = Tensor::default();
            }
        }
        if net.nodes.is_empty() { Err("not a model".into()) } else { Ok(net) }
    }

    /// One pass: the inputs in the order of the model, and so the outputs
    pub fn run(&mut self, inputs: Vec<Tensor>) -> Vec<Tensor> {
        for (slot, value) in self.inputs.iter().zip(inputs) {
            self.values[*slot] = value;
        }
        for node in &self.nodes {
            let inputs: Vec<&Tensor> = node.inputs.iter().map(|i| &self.values[*i]).collect();
            let outputs = apply(&node.op, &inputs);
            for (slot, value) in node.outputs.iter().zip(outputs) {
                self.values[*slot] = value;
            }
            node.done.iter().for_each(|v| self.values[*v] = Tensor::default());
        }
        self.outputs.iter().map(|o| std::mem::take(&mut self.values[*o])).collect()
    }
}

fn apply(op: &Op, inputs: &[&Tensor]) -> Vec<Tensor> {
    let a = inputs[0];
    let each = |f: fn(f32) -> f32| Tensor::new(&a.shape, a.data.iter().map(|x| f(*x)).collect());
    vec![match op {
        Op::Add => pairs(a, inputs[1], |a, b| a + b),
        Op::Sub => pairs(a, inputs[1], |a, b| a - b),
        Op::Mul => pairs(a, inputs[1], |a, b| a * b),
        Op::Div => pairs(a, inputs[1], |a, b| a / b),
        Op::Pow if inputs[1].data[..] == [2.0] => each(|x| x * x),
        Op::Pow => pairs(a, inputs[1], f32::powf),
        Op::Sqrt => each(f32::sqrt),
        Op::Log => each(f32::ln),
        Op::Relu => each(|x| x.max(0.0)),
        Op::Sigmoid => {
            let mut data = a.data.to_vec();
            fast::sigmoid(&mut data);
            Tensor::new(&a.shape, data)
        }
        Op::Tanh => {
            let mut data = a.data.to_vec();
            fast::tanh(&mut data);
            Tensor::new(&a.shape, data)
        }
        Op::ReduceSum { axes, keep } => {
            let mut out = a.clone();
            let mut axes: Vec<usize> = axes.iter().map(|x| at(*x, a.shape.len())).collect();
            axes.sort_unstable();
            for axis in axes.into_iter().rev() {
                out = sum(&out, axis, *keep);
            }
            out
        }
        Op::Slice(parts) => parts.iter().fold(a.clone(), |t, (axis, from, to, step)| {
            let axis = at(*axis, t.shape.len());
            let size = t.shape[axis] as i64;
            let place = |n: i64| if n < 0 { n + size } else { n }.clamp(0, size) as usize;
            if *step == 1 { part(&t, axis, place(*from), place(*to)) } else { take(&t, axis, (place(*from)..place(*to)).step_by(*step)) }
        }),
        Op::Reshape(shape) => Tensor { shape: shape.of(&a.shape), data: a.data.clone() },
        Op::Gather { axis, index } => {
            let axis = at(*axis, a.shape.len());
            let mut out = part(a, axis, *index, index + 1);
            out.shape.remove(axis);
            out
        }
        Op::Concat(axis) => {
            let axis = at(*axis, a.shape.len());
            let (outer, mut shape) = (a.shape[..axis].iter().product::<usize>(), a.shape.clone());
            shape[axis] = inputs.iter().map(|t| t.shape[axis]).sum();
            let mut data = Vec::with_capacity(shape.iter().product());
            for i in 0..outer {
                for t in inputs {
                    let size = t.data.len() / outer;
                    data.extend_from_slice(&t.data[i * size..][..size]);
                }
            }
            Tensor::new(&shape, data)
        }
        Op::Transpose(order) => transpose(a, order),
        Op::Split { axis, sizes } => {
            let axis = at(*axis, a.shape.len());
            let mut from = 0;
            return sizes
                .iter()
                .map(|size| {
                    from += size;
                    part(a, axis, from - size, from)
                })
                .collect();
        }
        Op::PadReflect(pads) => {
            let rank = a.shape.len();
            (0..rank).filter(|i| pads[*i] + pads[i + rank] > 0).fold(a.clone(), |t, axis| {
                let size = t.shape[axis];
                let (before, after) = (pads[axis], pads[axis + rank]);
                take(&t, axis, (1..=before).rev().chain(0..size).chain((0..after).map(|i| size - 2 - i)))
            })
        }
        Op::Conv { strides, pads, groups } => conv(a, inputs[1], inputs.get(2).copied(), *strides, *pads, *groups),
        Op::Gru { hidden, weights } => return gru(inputs, *hidden, weights),
        Op::MatMul => matmul(a, inputs[1]),
        Op::Gemm(weights) => {
            let mut data = Vec::with_capacity(a.shape[0] * weights.rows);
            for x in a.data.chunks_exact(a.shape[1]) {
                let from = data.len();
                data.extend_from_slice(&inputs[2].data);
                weights.times(x, &mut data[from..]);
            }
            Tensor::new(&[a.shape[0], weights.rows], data)
        }
        Op::LayerNorm(epsilon) => {
            let (scale, shift) = (&inputs[1].data, &inputs[2].data);
            let mut data = a.data.to_vec();
            for part in data.chunks_exact_mut(scale.len()) {
                let count = part.len() as f32;
                let mean = part.iter().sum::<f32>() / count;
                let spread = (part.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / count + epsilon).sqrt();
                part.iter_mut().zip(scale.iter().zip(shift.iter())).for_each(|(x, (s, b))| *x = (*x - mean) / spread * s + b);
            }
            Tensor::new(&a.shape, data)
        }
    }]
}

impl Shape {
    fn of(&self, old: &[usize]) -> Vec<usize> {
        match self {
            Shape::To(wanted) => {
                let mut new: Vec<usize> = wanted.iter().enumerate().map(|(i, n)| if *n == 0 { old[i] } else { n.max(&1).to_owned() as usize }).collect();
                if let Some(open) = wanted.iter().position(|n| *n == -1) {
                    new[open] = old.iter().product::<usize>() / new.iter().product::<usize>();
                }
                new
            }
            Shape::Flat(axis) => {
                let (a, b) = old.split_at(at(*axis, old.len()));
                vec![a.iter().product(), b.iter().product()]
            }
            Shape::Without(axes) => {
                let axes: Vec<usize> = axes.iter().map(|a| at(*a, old.len())).collect();
                old.iter().enumerate().filter(|(i, _)| !axes.contains(i)).map(|(_, n)| *n).collect()
            }
            Shape::With(axes) => {
                let mut axes: Vec<usize> = axes.iter().map(|a| at(*a, old.len() + axes.len())).collect();
                axes.sort_unstable();
                let mut new = old.to_vec();
                axes.into_iter().for_each(|a| new.insert(a, 1));
                new
            }
        }
    }
}

/// Two tensors number by number; where one has only one number along an axis, it counts for all
fn pairs(a: &Tensor, b: &Tensor, f: impl Fn(f32, f32) -> f32) -> Tensor {
    if a.shape == b.shape {
        return Tensor::new(&a.shape, a.data.iter().zip(b.data.iter()).map(|(a, b)| f(*a, *b)).collect());
    }
    if let ([one], true) = (&b.data[..], a.shape.len() >= b.shape.len()) {
        return Tensor::new(&a.shape, a.data.iter().map(|a| f(*a, *one)).collect());
    }
    if let ([one], true) = (&a.data[..], b.shape.len() >= a.shape.len()) {
        return Tensor::new(&b.shape, b.data.iter().map(|b| f(*one, *b)).collect());
    }
    let rank = a.shape.len().max(b.shape.len());
    let full = |t: &Tensor| [vec![1; rank - t.shape.len()], t.shape.clone()].concat();
    let (sa, sb) = (full(a), full(b));
    let shape: Vec<usize> = sa.iter().zip(&sb).map(|(a, b)| *a.max(b)).collect();
    let steps = |s: &[usize]| {
        let mut step = 1;
        let mut all: Vec<usize> = s
            .iter()
            .rev()
            .map(|n| {
                let this = if *n == 1 { 0 } else { step };
                step *= n;
                this
            })
            .collect();
        all.reverse();
        all
    };
    let (ta, tb) = (steps(&sa), steps(&sb));
    let inner = shape[rank - 1];
    let mut data = Vec::with_capacity(shape.iter().product());
    walk(&shape[..rank - 1], |place| {
        let start = |steps: &[usize]| place.iter().zip(steps).map(|(p, s)| p * s).sum::<usize>();
        let (from_a, from_b) = (start(&ta), start(&tb));
        data.extend((0..inner).map(|i| f(a.data[from_a + i * ta[rank - 1]], b.data[from_b + i * tb[rank - 1]])));
    });
    Tensor::new(&shape, data)
}

/// Visits every place in a shape, the last axis fastest
fn walk(shape: &[usize], mut visit: impl FnMut(&[usize])) {
    let mut place = vec![0; shape.len()];
    for _ in 0..shape.iter().product() {
        visit(&place);
        for axis in (0..shape.len()).rev() {
            place[axis] += 1;
            if place[axis] < shape[axis] {
                break;
            }
            place[axis] = 0;
        }
    }
}

fn sum(t: &Tensor, axis: usize, keep: bool) -> Tensor {
    let inner: usize = t.shape[axis + 1..].iter().product();
    let mut shape = t.shape.clone();
    let mut data = Vec::with_capacity(t.data.len() / shape[axis]);
    for part in t.data.chunks_exact(inner * shape[axis]) {
        let from = data.len();
        data.resize(from + inner, 0.0);
        part.chunks_exact(inner).for_each(|row| data[from..].iter_mut().zip(row).for_each(|(s, x)| *s += x));
    }
    if keep {
        shape[axis] = 1
    } else {
        _ = shape.remove(axis)
    }
    Tensor::new(&shape, data)
}

/// The places `from` until `to` along an axis
fn part(t: &Tensor, axis: usize, from: usize, to: usize) -> Tensor {
    let inner: usize = t.shape[axis + 1..].iter().product();
    let mut shape = t.shape.clone();
    let whole = inner * shape[axis];
    if from == 0 && to == shape[axis] {
        return t.clone();
    }
    shape[axis] = to - from;
    let data = if whole == t.data.len() {
        t.data[from * inner..to * inner].to_vec()
    } else {
        let mut data = Vec::with_capacity(shape.iter().product());
        t.data.chunks_exact(whole).for_each(|all| data.extend_from_slice(&all[from * inner..to * inner]));
        data
    };
    Tensor::new(&shape, data)
}

/// Only these places along an axis
fn take(t: &Tensor, axis: usize, places: impl Iterator<Item = usize> + Clone) -> Tensor {
    let inner: usize = t.shape[axis + 1..].iter().product();
    let mut shape = t.shape.clone();
    let whole = inner * shape[axis];
    shape[axis] = places.clone().count();
    let mut data = Vec::with_capacity(shape.iter().product());
    for part in t.data.chunks_exact(whole) {
        places.clone().for_each(|p| data.extend_from_slice(&part[p * inner..][..inner]));
    }
    Tensor::new(&shape, data)
}

fn transpose(t: &Tensor, order: &[usize]) -> Tensor {
    let shape: Vec<usize> = order.iter().map(|o| t.shape[*o]).collect();
    // nothing moves if only axes of length one change their place
    let long: Vec<usize> = order.iter().copied().filter(|o| t.shape[*o] > 1).collect();
    if long.is_sorted() {
        return Tensor { shape, data: t.data.clone() };
    }
    // the frequent case: some axes go behind all others, like the rows and columns of a table changing places
    let old: Vec<usize> = (0..t.shape.len()).filter(|o| t.shape[*o] > 1).collect();
    let same = old.iter().zip(&long).take_while(|(a, b)| a == b).count();
    let (old, new) = (&old[same..], &long[same..]);
    let moved = old.iter().position(|o| *o == new[0]).unwrap_or(0);
    if new[..new.len() - moved] == old[moved..] && new[new.len() - moved..] == old[..moved] {
        let count = |axes: &[usize]| axes.iter().map(|o| t.shape[*o]).product::<usize>();
        let (high, wide) = (count(&old[..moved]), count(&old[moved..]));
        let mut data = vec![0.0; t.data.len()];
        for (out, from) in data.chunks_exact_mut(high * wide).zip(t.data.chunks_exact(high * wide)) {
            for (block, lines) in from.chunks(8 * wide).enumerate() {
                for (column, out) in out.chunks_exact_mut(high).enumerate() {
                    out[block * 8..].iter_mut().zip(lines.iter().skip(column).step_by(wide)).for_each(|(o, x)| *o = *x);
                }
            }
        }
        return Tensor::new(&shape, data);
    }
    let steps: Vec<usize> = order.iter().map(|o| t.shape[o + 1..].iter().product()).collect();
    let (last, step) = (shape[shape.len() - 1], steps[steps.len() - 1]);
    let mut data = Vec::with_capacity(t.data.len());
    walk(&shape[..shape.len() - 1], |place| {
        let from: usize = place.iter().zip(&steps).map(|(p, s)| p * s).sum();
        match step {
            1 => data.extend_from_slice(&t.data[from..from + last]),
            _ => data.extend(t.data[from..].iter().step_by(step).take(last)),
        }
    });
    Tensor::new(&shape, data)
}

/// `x`: [1, channels, height, width]; `weights`: [out, channels / groups, height, width]
fn conv(x: &Tensor, weights: &Tensor, bias: Option<&Tensor>, strides: [usize; 2], pads: [usize; 4], groups: usize) -> Tensor {
    let [_, channels, height, width] = x.shape[..] else {
        return Tensor::default();
    };
    let [out, per_group, kh, kw] = weights.shape[..] else {
        return Tensor::default();
    };
    let rows = (height + pads[0] + pads[2] - kh) / strides[0] + 1;
    let columns = (width + pads[1] + pads[3] - kw) / strides[1] + 1;
    let mut data = vec![0.0; out * rows * columns];
    if ([kh, kw], groups, strides, pads) == ([1, 1], 1, [1, 1], [0; 4]) {
        for (o, plane) in data.chunks_exact_mut(height * width).enumerate() {
            plane.fill(bias.map_or(0.0, |b| b.data[o]));
            fast::mix(plane, &x.data, &weights.data[o * channels..][..channels]);
        }
        return Tensor::new(&[1, out, height, width], data);
    }
    for (o, plane) in data.chunks_exact_mut(rows * columns).enumerate() {
        plane.fill(bias.map_or(0.0, |b| b.data[o]));
        let first = o / (out / groups) * (channels / groups);
        for (row, line) in plane.chunks_exact_mut(columns).enumerate() {
            for c in 0..per_group {
                for h in 0..kh {
                    let Some(y) = (row * strides[0] + h).checked_sub(pads[0]).filter(|y| *y < height) else {
                        continue;
                    };
                    let source = &x.data[((first + c) * height + y) * width..][..width];
                    for w in 0..kw {
                        let weight = weights.data[((o * per_group + c) * kh + h) * kw + w];
                        // the columns for which this weight meets a real number
                        let start = pads[1].saturating_sub(w).div_ceil(strides[1]);
                        let from = start * strides[1] + w - pads[1];
                        if from >= width {
                            continue;
                        }
                        if strides[1] == 1 {
                            fast::add(&mut line[start..], &source[from..], weight);
                        } else {
                            line[start..].iter_mut().zip(source[from..].iter().step_by(strides[1])).for_each(|(l, s)| *l += s * weight);
                        }
                    }
                }
            }
        }
    }
    Tensor::new(&[1, out, rows, columns], data)
}

fn matmul(a: &Tensor, b: &Tensor) -> Tensor {
    let (ra, rb) = (a.shape.len(), b.shape.len());
    let (n, inner, m) = (a.shape[ra - 2], a.shape[ra - 1], b.shape[rb - 1]);
    let (count_a, count_b) = (a.data.len() / (n * inner), b.data.len() / (inner * m));
    let count = count_a.max(count_b);
    let mut data = vec![0.0; count * n * m];
    for (i, out) in data.chunks_exact_mut(n * m).enumerate() {
        let left = &a.data[(i % count_a) * n * inner..][..n * inner];
        let right = &b.data[(i % count_b) * inner * m..][..inner * m];
        for (line, row) in out.chunks_exact_mut(m).zip(left.chunks_exact(inner)) {
            fast::mix(line, right, row);
        }
    }
    let mut shape = if ra >= rb { a.shape[..ra - 2].to_vec() } else { b.shape[..rb - 2].to_vec() };
    shape.extend([n, m]);
    Tensor::new(&shape, data)
}

/// Both directions, reset after the multiplication, one sequence at a time
fn gru(inputs: &[&Tensor], hidden: usize, weights: &[[Matrix; 2]]) -> Vec<Tensor> {
    let [x, _, _, bias, start] = inputs[..] else {
        return Vec::new();
    };
    let [length, count, width] = x.shape[..] else {
        return Vec::new();
    };
    let directions = weights.len();
    let mut all = vec![0.0; length * directions * count * hidden];
    let mut ends = Vec::with_capacity(directions * count * hidden);
    for (d, [from_input, from_memory]) in weights.iter().enumerate() {
        let (wb, rb) = bias.data[d * 6 * hidden..][..6 * hidden].split_at(3 * hidden);
        for n in 0..count {
            let mut h = start.data[(d * count + n) * hidden..][..hidden].to_vec();
            let (mut from_x, mut from_h) = (vec![0.0; 3 * hidden], vec![0.0; 3 * hidden]);
            for step in 0..length {
                let t = if d == 0 { step } else { length - 1 - step };
                from_x.copy_from_slice(wb);
                from_input.times(&x.data[(t * count + n) * width..][..width], &mut from_x);
                from_h.copy_from_slice(rb);
                from_memory.times(&h, &mut from_h);
                // in the order update, reset, new
                let (gates, new) = from_x.split_at_mut(2 * hidden);
                gates.iter_mut().zip(&from_h).for_each(|(g, r)| *g += r);
                fast::sigmoid(gates);
                let (update, reset) = gates.split_at(hidden);
                new.iter_mut().zip(reset.iter().zip(&from_h[2 * hidden..])).for_each(|(n, (r, h))| *n += r * h);
                fast::tanh(new);
                h.iter_mut().zip(update.iter().zip(&*new)).for_each(|(h, (z, n))| *h = z * *h + (1.0 - z) * n);
                all[((t * directions + d) * count + n) * hidden..][..hidden].copy_from_slice(&h);
            }
            ends.extend(h);
        }
    }
    vec![Tensor::new(&[length, directions, count, hidden], all), Tensor::new(&[directions, count, hidden], ends)]
}

/// The few loops in which nearly all of the time goes, for the processor at hand
mod fast {
    macro_rules! both {
        ($(fn $name:ident($($arg:ident: $kind:ty),*) $body:block)*) => {$(
            #[inline]
            pub fn $name($($arg: $kind),*) {
                #[inline(always)]
                fn plain<const FMA: bool>($($arg: $kind),*) $body
                #[cfg(target_arch = "x86_64")]
                {
                    #[target_feature(enable = "avx2,fma")]
                    fn wide($($arg: $kind),*) {
                        plain::<true>($($arg),*)
                    }
                    if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                        // SAFETY: the processor has just said that it knows these instructions
                        return unsafe { wide($($arg),*) };
                    }
                }
                plain::<false>($($arg),*)
            }
        )*};
    }

    /// So many rows of a matrix at once: enough for the processor to never wait for a result
    pub const ROWS: usize = 64;

    /// a * b + c, in one step where the processor can do that
    #[inline(always)]
    fn sum<const FMA: bool>(a: f32, b: f32, c: f32) -> f32 {
        if FMA { a.mul_add(b, c) } else { a * b + c }
    }

    /// Close enough to `exp` and without a branch, so the compiler can do several at once
    #[inline(always)]
    fn exp(x: f32) -> f32 {
        let x = x.clamp(-87.0, 87.0) * std::f32::consts::LOG2_E;
        // rounds, as adding this leaves no room for the fraction
        let whole = (x + 12_582_912.0) - 12_582_912.0;
        let r = (x - whole) * std::f32::consts::LN_2;
        let power = 1.0 + r * (1.0 + r * (0.5 + r * (1.0 / 6.0 + r * (1.0 / 24.0 + r * (1.0 / 120.0 + r * (1.0 / 720.0))))));
        // SAFETY: at most 126 after the clamp, so it fits
        let whole: i32 = unsafe { whole.to_int_unchecked() };
        power * f32::from_bits(((whole + 127) << 23) as u32)
    }

    both! {
        /* out += x * weight */
        fn add(out: &mut [f32], x: &[f32], weight: f32) {
            out.iter_mut().zip(x).for_each(|(o, x)| *o = sum::<FMA>(*x, weight, *o));
        }

        /* out += matrix * x, with the matrix in blocks of rows */
        fn times(matrix: &[f32], x: &[f32], out: &mut [f32]) {
            for (out, block) in out.chunks_mut(ROWS).zip(matrix.chunks(ROWS * x.len())) {
                if let Ok(out) = <&mut [f32; ROWS]>::try_from(&mut *out) {
                    let mut sums = *out;
                    for (column, x) in block.as_chunks::<ROWS>().0.iter().zip(x) {
                        for i in 0..ROWS {
                            sums[i] = sum::<FMA>(column[i], *x, sums[i]);
                        }
                    }
                    *out = sums;
                } else {
                    for (column, x) in block.chunks_exact(out.len()).zip(x) {
                        out.iter_mut().zip(column).for_each(|(o, c)| *o = sum::<FMA>(*c, *x, *o));
                    }
                }
            }
        }

        /* out += each row of `rows` times its weight */
        fn mix(out: &mut [f32], rows: &[f32], weights: &[f32]) {
            let width = out.len();
            let (fours, rest) = weights.as_chunks::<4>();
            let mut lines = rows.chunks_exact(width);
            for w in fours {
                let [Some(a), Some(b), Some(c), Some(d)] = [lines.next(), lines.next(), lines.next(), lines.next()] else { return };
                for i in 0..width {
                    out[i] = sum::<FMA>(a[i], w[0], sum::<FMA>(b[i], w[1], sum::<FMA>(c[i], w[2], sum::<FMA>(d[i], w[3], out[i]))));
                }
            }
            for (line, w) in lines.zip(rest) {
                out.iter_mut().zip(line).for_each(|(o, x)| *o = sum::<FMA>(*x, *w, *o));
            }
        }

        fn sigmoid(data: &mut [f32]) {
            data.iter_mut().for_each(|x| *x = 1.0 / (1.0 + exp(-*x)));
        }

        fn tanh(data: &mut [f32]) {
            data.iter_mut().for_each(|x| *x = 1.0 - 2.0 / (1.0 + exp(2.0 * *x)));
        }
    }
}
