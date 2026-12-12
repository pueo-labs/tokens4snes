//! The llama2.c v0 float checkpoint: a 7-int header, the weights with a
//! shared classifier, and the legacy RoPE block. A student keeps its
//! parent's header and RoPE block; a new shape gets a generated block.

/// The model shape from the llama2.c header, in header order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub dim: usize,
    pub hidden: usize,
    pub layers: usize,
    pub heads: usize,
    pub kv_heads: usize,
    pub vocab: usize,
    pub context: usize,
}

/// The vocabulary of the pinned tok512 tokenizer, the only one supported.
pub const VOCAB: usize = 512;

/// Number of trainable tensor families, in file order.
pub const TRAINABLE_FAMILIES: usize = 11;

impl Shape {
    /// The published stories260K shape.
    pub const STOCK: Shape = Shape {
        dim: 64,
        hidden: 172,
        layers: 5,
        heads: 8,
        kv_heads: 4,
        vocab: VOCAB,
        context: 512,
    };

    /// Check that the shape is one the trainer can run.
    pub fn validate(self) -> Result<Self, String> {
        let s = self;
        if s.vocab != VOCAB {
            return Err(format!(
                "vocab {} is not supported: the trainer uses the pinned tok512 tokenizer, so vocab must be {VOCAB}",
                s.vocab
            ));
        }
        if [s.dim, s.hidden, s.layers, s.heads, s.kv_heads, s.context].contains(&0) {
            return Err(format!("shape {s:?} has a zero field"));
        }
        if !s.dim.is_multiple_of(s.heads) || !s.head().is_multiple_of(2) {
            return Err(format!(
                "dim {} must split into {} heads of even size",
                s.dim, s.heads
            ));
        }
        if !s.heads.is_multiple_of(s.kv_heads) {
            return Err(format!(
                "{} heads must be a multiple of {} key/value heads",
                s.heads, s.kv_heads
            ));
        }
        if s.context < 2 {
            return Err("context must be at least 2".into());
        }
        // Every float count and the byte size must fit the i32 header and usize.
        let words = s
            .families()
            .iter()
            .try_fold(0usize, |a, f| a.checked_add(f.1));
        if s.header_checked().is_none() || words.and_then(|w| w.checked_mul(4)).is_none() {
            return Err(format!("shape {s:?} is too large"));
        }
        Ok(s)
    }

    /// Read a llama2.c header. A negative vocab (an unshared classifier)
    /// and any vocab other than tok512's are refused.
    pub fn from_header(h: [i32; 7]) -> Result<Self, String> {
        if h.iter().any(|&v| v < 0) {
            return Err(format!(
                "unsupported header {h:?}: negative fields (unshared classifier) are not supported"
            ));
        }
        let u = |i: usize| h[i] as usize;
        Shape {
            dim: u(0),
            hidden: u(1),
            layers: u(2),
            heads: u(3),
            kv_heads: u(4),
            vocab: u(5),
            context: u(6),
        }
        .validate()
    }

    /// Parse `DIM,HIDDEN,LAYERS,HEADS,KV_HEADS` with tok512's vocab.
    pub fn parse(text: &str, context: usize) -> Result<Self, String> {
        let v: Vec<usize> = text
            .split(',')
            .map(|f| f.trim().parse::<usize>())
            .collect::<Result<_, _>>()
            .map_err(|_| format!("--shape {text}: expected DIM,HIDDEN,LAYERS,HEADS,KV_HEADS"))?;
        let [dim, hidden, layers, heads, kv_heads] = v[..] else {
            return Err(format!(
                "--shape {text}: expected DIM,HIDDEN,LAYERS,HEADS,KV_HEADS"
            ));
        };
        Shape {
            dim,
            hidden,
            layers,
            heads,
            kv_heads,
            vocab: VOCAB,
            context,
        }
        .validate()
    }

    fn header_checked(&self) -> Option<[i32; 7]> {
        let s = self;
        let f = [
            s.dim, s.hidden, s.layers, s.heads, s.kv_heads, s.vocab, s.context,
        ];
        let mut h = [0i32; 7];
        for (o, v) in h.iter_mut().zip(f) {
            *o = i32::try_from(v).ok()?;
        }
        Some(h)
    }

    pub fn header(&self) -> [i32; 7] {
        self.header_checked().expect("validated shape")
    }

    pub fn head(&self) -> usize {
        self.dim / self.heads
    }

    /// Width of the key and value projections.
    pub fn kv(&self) -> usize {
        self.head() * self.kv_heads
    }

    /// Float counts of each tensor family in file order. The final entry is
    /// the legacy RoPE block, which training never changes.
    pub fn families(&self) -> [(&'static str, usize); 12] {
        let (d, h, l, kv) = (self.dim, self.hidden, self.layers, self.kv());
        [
            ("emb", self.vocab * d),
            ("rms_att", l * d),
            ("wq", l * d * d),
            ("wk", l * kv * d),
            ("wv", l * kv * d),
            ("wo", l * d * d),
            ("rms_ffn", l * d),
            ("w1", l * h * d),
            ("w2", l * d * h),
            ("w3", l * h * d),
            ("rms_final", d),
            ("rope", self.context * self.head()),
        ]
    }

    /// Every trainable scalar: everything except the legacy RoPE block.
    pub fn trainable(&self) -> usize {
        self.families()[..TRAINABLE_FAMILIES]
            .iter()
            .map(|f| f.1)
            .sum()
    }

    /// Bytes of a checkpoint file with this shape.
    pub fn file_bytes(&self) -> usize {
        28 + 4 * self.families().iter().map(|f| f.1).sum::<usize>()
    }

    /// `64,172,5,8,4,512,512` in header order.
    pub fn label(&self) -> String {
        self.header().map(|v| v.to_string()).join(",")
    }

    /// The legacy RoPE block as llama2.c's legacy export writes it:
    /// freq_cis_real then freq_cis_imag, each `context * head / 2` floats.
    /// Frequencies and angles follow `precompute_freqs_cis` in float32;
    /// each power, cosine and sine is evaluated in f64 and rounded once.
    /// PyTorch's float32 kernels are not correctly rounded, so about 5% of
    /// the stock block differs from `stories260K.bin` by one unit in the
    /// last place. No reader uses these values: llama2.c's `run.c`, the
    /// CLI and this trainer all skip the block and compute RoPE themselves.
    pub fn rope_block(&self) -> Vec<f32> {
        let head = self.head();
        let freqs: Vec<f32> = (0..head / 2)
            .map(|i| 1.0f32 / 10000.0f64.powf(((2 * i) as f32 / head as f32) as f64) as f32)
            .collect();
        let angles: Vec<f32> = (0..self.context)
            .flat_map(|t| freqs.iter().map(move |&f| t as f32 * f))
            .collect();
        let cos = angles.iter().map(|&a| (a as f64).cos() as f32);
        let sin = angles.iter().map(|&a| (a as f64).sin() as f32);
        cos.chain(sin).collect()
    }
}

pub struct Checkpoint {
    pub shape: Shape,
    pub raw: Vec<u8>,
}

impl Checkpoint {
    pub fn parse(raw: Vec<u8>) -> Result<Self, String> {
        if raw.len() < 28 {
            return Err(format!(
                "expected a 28-byte header, read {} bytes",
                raw.len()
            ));
        }
        let header: [i32; 7] =
            std::array::from_fn(|i| i32::from_le_bytes(raw[4 * i..4 * i + 4].try_into().unwrap()));
        let shape = Shape::from_header(header)?;
        if raw.len() != shape.file_bytes() {
            return Err(format!(
                "expected {} bytes, read {}",
                shape.file_bytes(),
                raw.len()
            ));
        }
        Ok(Self { shape, raw })
    }

    /// A new file for `shape`: zero weights and the generated RoPE block.
    pub fn blank(shape: Shape) -> Self {
        let mut raw = Vec::with_capacity(shape.file_bytes());
        for v in shape.header() {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        raw.resize(28 + 4 * shape.trainable(), 0);
        for v in shape.rope_block() {
            raw.extend_from_slice(&v.to_le_bytes());
        }
        Self { shape, raw }
    }

    pub fn floats(&self) -> Vec<f32> {
        self.raw[28..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    /// The trainable families, split in file order.
    pub fn families(&self) -> Vec<Vec<f32>> {
        let all = self.floats();
        let mut at = 0;
        self.shape.families()[..TRAINABLE_FAMILIES]
            .iter()
            .map(|&(_, n)| {
                let v = all[at..at + n].to_vec();
                at += n;
                v
            })
            .collect()
    }

    /// Replace the trainable families and keep the header and RoPE block.
    pub fn with_families(&self, families: &[Vec<f32>]) -> Result<Vec<u8>, String> {
        let mut raw = self.raw.clone();
        let mut at = 28;
        for (values, &(name, n)) in families
            .iter()
            .zip(&self.shape.families()[..TRAINABLE_FAMILIES])
        {
            if values.len() != n {
                return Err(format!("{name}: {} values, expected {n}", values.len()));
            }
            for v in values {
                if !v.is_finite() {
                    return Err(format!("nonfinite {name}"));
                }
                raw[at..at + 4].copy_from_slice(&v.to_le_bytes());
                at += 4;
            }
        }
        Ok(raw)
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Shape = Shape {
        dim: 128,
        hidden: 344,
        layers: 6,
        heads: 8,
        kv_heads: 2,
        vocab: 512,
        context: 256,
    };

    fn pinned() -> Option<Vec<u8>> {
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../models/stories260K.bin"
        ))
        .ok()
    }

    #[test]
    fn trainable_count_matches_the_documented_total() {
        assert_eq!(Shape::STOCK.trainable(), 260_032);
        assert_eq!(Shape::STOCK.families()[11].1, 512 * 8);
        assert_eq!(Shape::STOCK.file_bytes(), 28 + 4 * (260_032 + 4096));
    }

    #[test]
    fn non_stock_family_sizes_follow_the_shape() {
        let f = SMALL.families();
        // kv width = head 16 * 2 key/value heads.
        let want = [
            512 * 128,
            6 * 128,
            6 * 128 * 128,
            6 * 32 * 128,
            6 * 32 * 128,
            6 * 128 * 128,
            6 * 128,
            6 * 344 * 128,
            6 * 128 * 344,
            6 * 344 * 128,
            128,
            256 * 16,
        ];
        assert_eq!(f.map(|x| x.1), want);
        assert_eq!(SMALL.trainable(), want[..11].iter().sum::<usize>());
        assert_eq!(SMALL.trainable(), 1_105_536);
    }

    #[test]
    fn shape_round_trips_through_the_header() {
        for s in [Shape::STOCK, SMALL] {
            assert_eq!(Shape::from_header(s.header()), Ok(s));
        }
        assert_eq!(Shape::STOCK.header(), [64, 172, 5, 8, 4, 512, 512]);
        assert_eq!(Shape::parse("64,172,5,8,4", 512), Ok(Shape::STOCK));
        let blank = Checkpoint::blank(SMALL);
        assert_eq!(blank.raw.len(), SMALL.file_bytes());
        let back = Checkpoint::parse(blank.raw.clone()).unwrap();
        assert_eq!(back.shape, SMALL);
        assert!(back.families().iter().flatten().all(|&v| v == 0.0));
    }

    #[test]
    fn other_vocabularies_are_refused() {
        let mut h = Shape::STOCK.header();
        h[5] = 32_000;
        let err = Shape::from_header(h).unwrap_err();
        assert!(err.contains("tok512"), "{err}");
        h[5] = -512;
        assert!(Shape::from_header(h).is_err());
    }

    #[test]
    fn inconsistent_shapes_and_sizes_are_refused() {
        assert!(Shape::parse("64,172,5,7,4", 512).is_err());
        assert!(Shape::parse("64,172,5,8,3", 512).is_err());
        assert!(Shape::parse("64,172,5,8", 512).is_err());
        assert!(Shape::parse("64,172,5,8,4", 1).is_err());
        let mut raw = Checkpoint::blank(SMALL).raw;
        raw.pop();
        assert_eq!(
            Checkpoint::parse(raw).err(),
            Some(format!(
                "expected {} bytes, read {}",
                SMALL.file_bytes(),
                SMALL.file_bytes() - 1
            ))
        );
    }

    #[test]
    fn generated_rope_block_follows_the_pinned_checkpoint() {
        let Some(raw) = pinned() else { return };
        let ckpt = Checkpoint::parse(raw).unwrap();
        assert_eq!(ckpt.shape, Shape::STOCK);
        let blank = Checkpoint::blank(Shape::STOCK);
        assert!(blank.raw[..28] == ckpt.raw[..28]);
        let at = 28 + 4 * Shape::STOCK.trainable();
        let floats = |r: &[u8]| -> Vec<i64> {
            r[at..]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| i32::from_le_bytes(*b) as i64)
                .collect()
        };
        let (got, want) = (floats(&blank.raw), floats(&ckpt.raw));
        assert_eq!(got.len(), want.len());
        // Same layout and values to within one unit in the last place (no
        // sign changes, so the bit patterns are adjacent). On the owner's
        // machine 3,897 of the 4,096 floats are bit-identical; the platform
        // libm may move a few, so the gate is 95%.
        assert!(got.iter().zip(&want).all(|(g, w)| (g - w).abs() <= 1));
        assert!(got.iter().zip(&want).filter(|(g, w)| g == w).count() >= 3_892);
        // Writing the pinned weights into a parent-derived file rebuilds it exactly.
        assert!(ckpt.with_families(&ckpt.families()).unwrap() == ckpt.raw);
    }
}
