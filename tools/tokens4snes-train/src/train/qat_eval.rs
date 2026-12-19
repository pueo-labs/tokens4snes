//! Score the exact last-forward codes. The journal's dev columns still describe
//! the float master after AdamW, which is a different model and update boundary.
use super::{CorpusData, ReplyBitset, Scored, piece_bytes, publish_checkpoint, sha256_hex};
use crate::qat::{ClampCounts, QuantizedModel, RomLuts, forward_int_batch};
use std::fmt::Write;
use std::path::Path;

#[derive(Default)]
struct Metrics {
    all: Scored,
    replies: Scored,
    clamps: ClampCounts,
    overflows: usize,
}

fn nats(logits: &[i16], target: usize) -> f64 {
    let peak = f64::from(*logits.iter().max().unwrap());
    let sum: f64 = logits.iter().map(|&q| ((f64::from(q) - peak) / 512.0).exp()).sum();
    sum.ln() + (peak - f64::from(logits[target])) / 512.0
}

fn evaluate(
    qm: &QuantizedModel,
    luts: &RomLuts,
    split: &CorpusData,
    windows: &[(u32, u32, u16)],
    mask: Option<&ReplyBitset>,
    vocab: &[Vec<u8>],
) -> Result<Metrics, String> {
    // Keep the reduction in window order across machines. Each worker uses a
    // fresh cache per window, no padding and a frozen copy of the exported scales.
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let score = |chunk: &[(u32, u32, u16)]| -> Result<Vec<Metrics>, String> {
        let mut scores = Vec::with_capacity(chunk.len());
        let mut shifts = qm.static_scales.clone();
        let mut ids = Vec::new();
        let mut flags = Vec::new();
        for &(d, start, len) in chunk {
            let (d, start, len) = (d as usize, start as usize, len as usize);
            split.read_window_u16(d, start, len, &mut ids);
            if let Some(mask) = mask {
                mask.read_window(split.doc_start(d) as usize, start, len, &mut flags);
            }
            let tokens: Vec<_> = ids[..len - 1].iter().copied().map(i32::from).collect();
            let out = forward_int_batch(qm, luts, &tokens, 1, len - 1, shifts.as_mut(), true)?;
            let mut row = Metrics {
                clamps: out.clamps,
                overflows: out.acc24_overflows,
                ..Metrics::default()
            };
            for (i, (pair, logits)) in ids.windows(2).zip(out.logits_q9.chunks_exact(qm.shape.vocab)).enumerate() {
                let loss = nats(logits, pair[1] as usize);
                let bytes = piece_bytes(vocab, pair[0], pair[1]);
                let add = |s: &mut Scored| {
                    s.nats += loss;
                    s.bytes += bytes;
                    s.count += 1;
                };
                add(&mut row.all);
                if mask.is_some() && flags[i] {
                    add(&mut row.replies);
                }
            }
            scores.push(row);
        }
        Ok(scores)
    };
    std::thread::scope(|scope| {
        let jobs: Vec<_> = windows
            .chunks(windows.len().div_ceil(threads).max(1))
            .map(|chunk| scope.spawn(move || score(chunk)))
            .collect();
        let mut total = Metrics::default();
        for job in jobs {
            for row in job.join().map_err(|_| "QAT dev worker failed")?? {
                for (sum, part) in [(&mut total.all, row.all), (&mut total.replies, row.replies)] {
                    sum.nats += part.nats;
                    sum.bytes += part.bytes;
                    sum.count += part.count;
                }
                total.clamps.add(row.clamps);
                total.overflows += row.overflows;
            }
        }
        total.all.validate("integer")?;
        if mask.is_some() {
            total.replies.validate("integer reply")?;
        }
        Ok(total)
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn publish(
    qm: &QuantizedModel,
    luts: &RomLuts,
    split: &CorpusData,
    windows: &[(u32, u32, u16)],
    mask: Option<&ReplyBitset>,
    vocab: &[Vec<u8>],
    dir: &Path,
    step: usize,
) -> Result<String, String> {
    let exported = qm.export_t4sq();
    let verified = QuantizedModel::import_t4sq(&exported)?;
    if verified != *qm {
        return Err("QAT direct export differed from last forward codes".into());
    }
    let m = evaluate(&verified, luts, split, windows, mask, vocab)?;
    let [r, g, a] = qm.fractions.0;
    let mut receipt = format!(
        "qat-dev step={step} mode={} fractions={r},{g},{a} export_sha256={} targets={} bytes={} integer_bpb={:.7} clamps=[{},{},{}] acc24_overflows={}",
        qm.mode.label(), sha256_hex(&exported), m.all.count, m.all.bytes, m.all.bits_per_byte(),
        m.clamps.residual, m.clamps.norm, m.clamps.other, m.overflows,
    );
    if mask.is_some() {
        write!(receipt, " reply_targets={} reply_bytes={} reply_integer_bpb={:.7}",
            m.replies.count, m.replies.bytes, m.replies.bits_per_byte()).unwrap();
    }
    publish_checkpoint(&dir.join(format!("qat-step{step:07}.t4sq")), &exported)?;
    publish_checkpoint(&dir.join(format!("qat-step{step:07}.txt")), format!("{receipt}\n").as_bytes())?;
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q9_loss_is_stable_at_both_extremes() {
        assert_eq!(nats(&[i16::MIN, i16::MIN], 1), std::f64::consts::LN_2);
        assert_eq!(nats(&[i16::MAX, i16::MIN], 1), 65535.0 / 512.0);
    }
}
