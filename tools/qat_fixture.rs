//! Shared input for the independent CLI and trainer integer paths. No model files required.
pub const TOKENS: [i32; 8] = [1, 42, 17, 255, 1, 9, 300, 12];

// CLI Candidate, single rounding, no guard. SHA-256 covers all 4096 little-endian Q9 logits.
pub const RECEIPTS: [([i32; 3], &str, [usize; 3]); 3] = [
    ([11; 3], "69035f1498fac7af024e70df4c8892d982f423df10395550b31694fa45c0ec84", [1, 0, 1]),
    ([8, 8, 9], "20742e102093f3ab493260821d15c28c9b648607de27971cbea671753aade310", [0, 0, 1]),
    ([6, 6, 9], "8847201c6a8e95971baf8939d184ff8662b325ca011d29ebc244cf7d43ee2091", [0, 0, 1]),
];

pub fn checkpoint() -> Vec<u8> {
    let mut bytes: Vec<u8> = [16i32, 32, 2, 4, 2, 512, 16]
        .into_iter()
        .flat_map(i32::to_le_bytes)
        .collect();
    let mut seed = 0x7434_5351u64;
    // Tied embeddings, two GQA layers in family order, final norm and legacy RoPE.
    for (family, n) in [8192, 32, 512, 256, 256, 512, 32, 1024, 1024, 1024, 16, 64]
        .into_iter()
        .enumerate()
    {
        for i in 0..n {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let v = match family {
                1 | 6 | 10 => 1.0,
                0 if i == 42 * 16 => 18.0, // Overflow one Q11 embedding lane.
                _ => (seed as i8) as f32 / 512.0,
            };
            bytes.extend(v.to_le_bytes());
        }
    }
    bytes
}
