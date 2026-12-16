//! Vector operations for host-only reverse differentiation of the stock transformer.
use super::super::softmax_f64;

type Id = usize;

enum Op {
    Leaf,
    Lookup(Id, usize),
    Linear(Id, Id),
    Add(Id, Id),
    Norm(Id, Id),
    Rotary(Id, usize),
    Gate(Id, Id),
    Attention {
        q: Id,
        keys: Vec<Id>,
        values: Vec<Id>,
        probabilities: Vec<Vec<f64>>,
    },
}
struct Node {
    value: Vec<f64>,
    gradient: Vec<f64>,
    op: Op,
}

#[derive(Default)]
pub(super) struct Tape {
    nodes: Vec<Node>,
}

impl Tape {
    fn push(&mut self, value: Vec<f64>, op: Op) -> Id {
        let id = self.nodes.len();
        self.nodes.push(Node {
            gradient: vec![0.; value.len()],
            value,
            op,
        });
        id
    }
    pub(super) fn leaf(&mut self, values: &[f32]) -> Id {
        self.push(values.iter().map(|&v| f64::from(v)).collect(), Op::Leaf)
    }
    pub(super) fn values(&self, id: Id) -> &[f64] {
        &self.nodes[id].value
    }
    pub(super) fn gradient(&self, id: Id) -> &[f64] {
        &self.nodes[id].gradient
    }
    pub(super) fn lookup(&mut self, table: Id, token: usize) -> Id {
        self.push(
            self.values(table)[token * 64..(token + 1) * 64].to_vec(),
            Op::Lookup(table, token),
        )
    }
    pub(super) fn linear(&mut self, input: Id, weights: Id) -> Id {
        let x = self.values(input);
        let output = self
            .values(weights)
            .chunks_exact(x.len())
            .map(|row| dot(row, x))
            .collect();
        self.push(output, Op::Linear(input, weights))
    }
    pub(super) fn add(&mut self, a: Id, b: Id) -> Id {
        self.push(
            self.values(a)
                .iter()
                .zip(self.values(b))
                .map(|(a, b)| a + b)
                .collect(),
            Op::Add(a, b),
        )
    }
    pub(super) fn norm(&mut self, a: Id, gain: Id) -> Id {
        let x = self.values(a);
        let inv = inverse_rms(x);
        self.push(
            x.iter()
                .zip(self.values(gain))
                .map(|(x, g)| x * inv * g)
                .collect(),
            Op::Norm(a, gain),
        )
    }
    pub(super) fn rotate(&mut self, a: Id, pos: usize) -> Id {
        self.push(rotated(self.values(a), pos, 1.), Op::Rotary(a, pos))
    }
    pub(super) fn gate(&mut self, a: Id, b: Id) -> Id {
        self.push(
            self.values(a)
                .iter()
                .zip(self.values(b))
                .map(|(&a, &b)| a * sigmoid(a) * b)
                .collect(),
            Op::Gate(a, b),
        )
    }
    pub(super) fn attention(&mut self, q: Id, keys: &[Id], values: &[Id]) -> Id {
        let mut output = vec![0.; 64];
        let mut probabilities = Vec::new();
        for (head, query) in self.values(q).as_chunks::<8>().0.iter().enumerate() {
            let offset = (head / 2) * 8;
            let scores: Vec<_> = keys
                .iter()
                .map(|&k| dot(query, &self.values(k)[offset..offset + 8]) / 8f64.sqrt())
                .collect();
            let probs = softmax_f64(&scores);
            for (&v, &p) in values.iter().zip(&probs) {
                saxpy(
                    &mut output[head * 8..head * 8 + 8],
                    &self.values(v)[offset..offset + 8],
                    p,
                );
            }
            probabilities.push(probs);
        }
        self.push(
            output,
            Op::Attention {
                q,
                keys: keys.to_vec(),
                values: values.to_vec(),
                probabilities,
            },
        )
    }
    pub(super) fn seed_loss(&mut self, logits: Id, target: usize, weight: f64) -> f64 {
        let p = softmax_f64(self.values(logits));
        let loss = -p[target].ln() * weight;
        saxpy(&mut self.nodes[logits].gradient, &p, weight);
        self.nodes[logits].gradient[target] -= weight;
        loss
    }
    pub(super) fn backward(&mut self) {
        for index in (0..self.nodes.len()).rev() {
            let (prior, current) = self.nodes.split_at_mut(index);
            let node = &current[0];
            let grad = &node.gradient;
            match &node.op {
                Op::Leaf => (),
                Op::Lookup(table, token) => saxpy(
                    &mut prior[*table].gradient[token * 64..(token + 1) * 64],
                    grad,
                    1.,
                ),
                Op::Add(a, b) => {
                    saxpy(&mut prior[*a].gradient, grad, 1.);
                    saxpy(&mut prior[*b].gradient, grad, 1.);
                }
                Op::Linear(a, w) => {
                    let n = prior[*a].value.len();
                    let mut dx = vec![0.; n];
                    let (left, right) = prior.split_at_mut(*a); // parameter nodes precede activation nodes
                    for (r, &dy) in grad.iter().enumerate() {
                        saxpy(
                            &mut left[*w].gradient[r * n..(r + 1) * n],
                            &right[0].value,
                            dy,
                        );
                        saxpy(&mut dx, &left[*w].value[r * n..(r + 1) * n], dy);
                    }
                    saxpy(&mut right[0].gradient, &dx, 1.);
                }
                Op::Norm(a, w) => {
                    let (left, right) = prior.split_at_mut(*a);
                    let x = &mut right[0];
                    let gain = &mut left[*w];
                    let inv = inverse_rms(&x.value);
                    let correction = grad
                        .iter()
                        .zip(&gain.value)
                        .zip(&x.value)
                        .map(|((d, g), x)| d * g * x)
                        .sum::<f64>()
                        * inv.powi(3)
                        / grad.len() as f64;
                    for (i, &dy) in grad.iter().enumerate() {
                        gain.gradient[i] += dy * x.value[i] * inv;
                        x.gradient[i] += dy * gain.value[i] * inv - x.value[i] * correction;
                    }
                }
                Op::Rotary(a, pos) => saxpy(&mut prior[*a].gradient, &rotated(grad, *pos, -1.), 1.),
                Op::Gate(a, b) => {
                    for (i, &dy) in grad.iter().enumerate() {
                        let u = prior[*a].value[i];
                        let v = prior[*b].value[i];
                        let s = sigmoid(u);
                        prior[*a].gradient[i] += dy * v * s * (1. + u * (1. - s));
                        prior[*b].gradient[i] += dy * u * s;
                    }
                }
                Op::Attention {
                    q,
                    keys,
                    values,
                    probabilities,
                } => {
                    for (h, probs) in probabilities.iter().enumerate() {
                        let query = h * 8;
                        let shared = (h / 2) * 8;
                        let dy = &grad[query..query + 8];
                        let mean = dot(dy, &node.value[query..query + 8]);
                        for ((&k, &v), &p) in keys.iter().zip(values).zip(probs) {
                            let ds = p * (dot(dy, &prior[v].value[shared..shared + 8]) - mean)
                                / 8f64.sqrt();
                            for (j, &dy_j) in dy.iter().enumerate() {
                                prior[v].gradient[shared + j] += p * dy_j;
                                prior[k].gradient[shared + j] += ds * prior[*q].value[query + j];
                                prior[*q].gradient[query + j] += ds * prior[k].value[shared + j];
                            }
                        }
                    }
                }
            }
        }
    }
}
fn saxpy(y: &mut [f64], x: &[f64], alpha: f64) {
    for (y, x) in y.iter_mut().zip(x) {
        *y += alpha * x;
    }
}
fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}
fn inverse_rms(x: &[f64]) -> f64 {
    (dot(x, x) / x.len() as f64 + 1e-5).sqrt().recip()
}
fn sigmoid(x: f64) -> f64 {
    1. / (1. + (-x).exp())
}
fn rotated(x: &[f64], pos: usize, direction: f64) -> Vec<f64> {
    let mut out = x.to_vec();
    for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let angle = direction * pos as f64 / 10000f64.powf((2 * i % 8) as f64 / 8.);
        let (s, c) = angle.sin_cos();
        let (a, b) = (pair[0], pair[1]);
        pair[0] = a * c - b * s;
        pair[1] = a * s + b * c;
    }
    out
}
