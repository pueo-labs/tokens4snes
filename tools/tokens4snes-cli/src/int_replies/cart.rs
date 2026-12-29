//! Bind one greedy assistant trace to the fixed-prefix stock cartridge.
//! Probe text is data, never parsed as command-line arguments.
use super::{
    Candidate, EXPECTED_TOK_SHA256, HashSet, Path, Reply, cases, decode, load_inputs, read_capped,
    sha256_hex,
};

pub(crate) struct Probe {
    pub(crate) text: String,
    reply: Reply,
    logits: Vec<Vec<i16>>,
    cache: Vec<u8>,
}

impl Probe {
    // The final prompt position produces the first decision. The terminating
    // ID is checked but never fed back into the model.
    fn positions(&self) -> Result<usize, String> {
        let n = self.reply.prompt_ids.len();
        if !(1..=16).contains(&n) || self.reply.prompt_ids.first() != Some(&1) {
            return Err(
                "probe-cart requires a BOS prefix of at most 16 IDs, without truncation".into(),
            );
        }
        if self.reply.token_ids.is_empty() {
            return Err("no assistant decision to replay".into());
        }
        let count = n - 1 + self.reply.token_ids.len();
        if !(2..=255).contains(&count)
            || self.logits.len() != count
            || self.cache.len() != 340 * count
        {
            return Err(format!(
                "invalid stock trace length at {count} processed positions"
            ));
        }
        Ok(count)
    }

    pub(crate) fn check_prompt(&self, ids: &[usize], count: u16) -> Result<(), String> {
        if ids != self.reply.prompt_ids || self.positions()? != usize::from(count) {
            return Err("candidate and cartridge prefix or position budget differ".into());
        }
        Ok(())
    }

    pub(crate) fn check_logits(&self, pos: usize, values: &[i16]) -> Result<(), String> {
        if values.len() != 512 || self.logits.get(pos).map(Vec::as_slice) != Some(values) {
            return Err(format!(
                "candidate and canonical logits differ at position {pos}"
            ));
        }
        Ok(())
    }

    pub(crate) fn check_sequence(&self, decisions: &[usize], kv: &[u8]) -> Result<(), String> {
        if decisions.len() != self.positions()?
            || decisions.get(self.reply.prompt_ids.len() - 1..)
                != Some(self.reply.token_ids.as_slice())
        {
            return Err("candidate and canonical continuation IDs differ".into());
        }
        if kv != self.cache {
            let first = kv
                .iter()
                .zip(&self.cache)
                .take_while(|(a, b)| a == b)
                .count();
            return Err(format!(
                "candidate and canonical KV differ at byte {first}, position {}, layer {}",
                first / 340,
                first % 340 / 68
            ));
        }
        Ok(())
    }
}

fn options(args: &[String]) -> Result<(usize, usize), String> {
    let mut seen = HashSet::new();
    let mut args = args.iter().skip(1);
    let (mut index, mut tokens) = (0, 4);
    while let Some(flag) = args.next() {
        if !seen.insert(flag.as_str()) {
            return Err(format!("duplicate {flag}"));
        }
        if flag == "--json" {
            continue;
        }
        let value = args
            .next()
            .filter(|s| !s.is_empty() && !s.starts_with("--"))
            .ok_or_else(|| format!("missing value for {flag}"))?;
        match flag.as_str() {
            "--index" => index = value.parse().map_err(|_| "expected a zero-based --index")?,
            "--tokens" => {
                tokens = value
                    .parse()
                    .ok()
                    .filter(|n| (1..=256).contains(n))
                    .ok_or("--tokens expects 1 through 256")?
            }
            "--model" | "--model-sha256" | "--tokenizer" | "--repo-root" | "--probes" => {}
            _ => return Err(format!("unknown probe-cart option {flag}")),
        }
    }
    Ok((index, tokens))
}

fn prepare(repo: &Path, args: &[String]) -> Result<(Probe, Vec<String>, String), String> {
    let (index, tokens) = options(args)?;
    let path =
        crate::flag_path(args, "--probes").unwrap_or_else(|| repo.join("test/assist/probes.tsv"));
    let raw = read_capped(&path, 4 * 1024 * 1024)?;
    let (kind, text, _) =
        cases::parse_probes(std::str::from_utf8(&raw).map_err(|_| "probe input needs UTF-8")?)?
            .into_iter()
            .nth(index)
            .ok_or("probe index outside input")?;
    let mut flags = args.to_vec();
    flags.extend(["--rounding".into(), "single".into()]);
    let inputs = load_inputs(repo, &flags)?;
    let mut candidate = Candidate::build(&inputs.net, inputs.format)?;
    let (reply, logits) =
        decode::greedy_trace(&mut candidate, &inputs.tokenizer, &text, tokens, 256)?;
    let probe = Probe {
        text,
        reply,
        logits,
        cache: candidate.stock_cache()?,
    };
    let count = probe.positions()?;
    // Build a closed option set. The stock converter verifies the full raw
    // header, the same checkpoint and pinned tokenizer again before packing.
    let mut sequence = vec![
        "sequence".into(),
        "--emu".into(),
        "--count".into(),
        count.to_string(),
        "--model".into(),
        crate::flag_value(args, "--model").ok_or("missing model")?,
        "--model-sha256".into(),
        inputs.digest.clone(),
    ];
    if let Some(path) = crate::flag_value(args, "--tokenizer") {
        sequence.extend(["--tokenizer".into(), path]);
    }
    let mut report = format!(
        "Stock int8-single-11-11-11 model {} input {} tokenizer {EXPECTED_TOK_SHA256} tokens {tokens} positions 256\n",
        inputs.digest,
        sha256_hex(&raw)
    );
    super::trace(&mut report, index, &kind, &probe.reply);
    Ok((probe, sequence, report))
}

pub(crate) fn run(repo: &Path, args: &[String]) -> Result<String, String> {
    let (probe, sequence, report) = prepare(repo, args)?;
    let native = crate::projection::probe_cart(repo, &sequence, &probe)?;
    Ok(format!(
        "{report}Candidate matched canonical Rust at all {} positions, 512 logits per position, {} KV bytes and {} generated IDs. Host selected the stop position. Native T1/T2 checked IDs, cache, final logits and {}.\n{native}",
        probe.logits.len(),
        probe.cache.len(),
        probe.reply.token_ids.len(),
        if probe.logits.len() > 16 {
            "layer CRCs plus selected residuals"
        } else {
            "every layer residual"
        }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant_decode::StopReason;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    fn example() -> Probe {
        Probe {
            text: "x".into(),
            reply: Reply {
                text: "".into(),
                stopped: true,
                prompt_ids: vec![1, 2, 3],
                token_ids: vec![88, 2],
                reason: StopReason::EndToken,
            },
            logits: vec![vec![0; 512]; 4],
            cache: vec![0; 1360],
        }
    }

    #[test]
    fn refuses_side_options_duplicates_and_unknown_budgets() {
        assert_eq!(options(&args("probe-cart")).unwrap(), (0, 4));
        assert_eq!(options(&args("probe-cart --json --index 9 --tokens 256 --repo-root a --model b --model-sha256 c --tokenizer d --probes e")).unwrap(),(9,256));
        for flags in [
            "--tokens 0",
            "--tokens 257",
            "--tokens 3 --tokens 3",
            "--index -1",
            "--index",
            "--index --json",
            "--json --json",
            "--mapping fast",
            "--prompt test",
            "--rounding single",
            "--fraction-bits 8,8,9",
            "--positions 9",
            "--dry",
            "--core a",
        ] {
            assert!(
                options(&args(&format!("probe-cart {flags}"))).is_err(),
                "{flags}"
            );
        }
    }

    #[test]
    fn rejects_a_single_changed_decision_logit_or_cache_byte() {
        let probe = example();
        probe.check_prompt(&[1, 2, 3], 4).unwrap();
        assert!(probe.check_prompt(&[1, 3, 2], 4).is_err());
        assert!(probe.check_prompt(&[1, 2, 3], 5).is_err());
        let mut values = vec![0; 512];
        probe.check_logits(0, &values).unwrap();
        assert!(probe.check_logits(4, &values).is_err());
        values[511] = -1;
        assert!(probe.check_logits(0, &values).is_err());
        let mut kv = probe.cache.clone();
        probe.check_sequence(&[0, 0, 88, 2], &kv).unwrap();
        assert!(probe.check_sequence(&[0, 0, 88, 1], &kv).is_err());
        assert!(probe.check_sequence(&[0, 0, 88], &kv).is_err());
        kv[1359] = 1;
        assert!(
            probe
                .check_sequence(&[0, 0, 88, 2], &kv)
                .unwrap_err()
                .contains("position 3, layer 4")
        );
        let mut probe = example();
        probe.reply.prompt_ids.resize(17, 2);
        assert!(probe.positions().unwrap_err().contains("16 IDs"));
        probe.reply.prompt_ids.clear();
        assert!(probe.positions().is_err());
        let mut probe = example();
        probe.cache.pop();
        assert!(probe.positions().is_err());
        probe.reply.token_ids.clear();
        assert!(probe.positions().is_err());
    }

    #[test]
    fn rejects_a_nonstock_context_before_generating() {
        let scratch = crate::scratch::Scratch::new("cart-header").unwrap();
        let path = scratch.path().join("model.bin");
        let bytes = [64i32, 172, 5, 8, 4, 512, 256]
            .map(i32::to_le_bytes)
            .concat();
        std::fs::write(&path, &bytes).unwrap();
        let check = |digest: &str| {
            let cmd = vec![
                "probe-cart".into(),
                "--model".into(),
                path.to_string_lossy().into_owned(),
                "--model-sha256".into(),
                digest.to_owned(),
            ];
            run(&crate::rombuild::repo_root_from_manifest(), &cmd).unwrap_err()
        };
        assert!(check(&"0".repeat(64)).contains("SHA-256 mismatch"));
        assert!(check(&sha256_hex(&bytes)).contains("260K stock shape"));
    }

    #[test]
    fn stock_probe_prefix_and_both_oracles_match_when_present() {
        let root = crate::rombuild::repo_root_from_manifest();
        let model = root.join("models/stories260K.bin");
        let tok = root.join("models/tok512.bin");
        if !crate::sfc::stock_files_present(&[&model, &tok]) {
            return;
        }
        let cmd = vec![
            "probe-cart".into(),
            "--model".into(),
            model.to_string_lossy().into_owned(),
            "--model-sha256".into(),
            crate::sfc::EXPECTED_MODEL_SHA256.to_owned(),
            "--tokenizer".into(),
            tok.to_string_lossy().into_owned(),
        ];
        let (probe, flags, report) = prepare(&root, &cmd).unwrap();
        assert_eq!(
            probe.reply.prompt_ids,
            [1, 410, 471, 419, 285, 467, 320, 417, 383, 443, 13]
        );
        assert!(report.contains("case 0 chat prompt IDs"));
        assert_eq!(
            crate::flag_value(&flags, "--count").unwrap(),
            probe.logits.len().to_string()
        );
        assert!(flags.iter().any(|f| f == "--emu"));
        assert!(flags.iter().all(|f| !f.contains("User:")));
        let mut bad = cmd;
        bad.extend(["--index".into(), "9999".into()]);
        assert!(run(&root, &bad).unwrap_err().contains("outside input"));
        let scratch = crate::scratch::Scratch::new("probe-cart-test").unwrap();
        crate::convert::convert_stock(&model, &tok, scratch.path(), false, false).unwrap();
        let mut net = crate::ref_model::IntTransformer::load(scratch.path()).unwrap();
        let mut ids = Vec::new();
        let mut token = 1;
        for pos in 0..probe.positions().unwrap() {
            token = probe.reply.prompt_ids.get(pos).copied().unwrap_or(token);
            let logits = net.forward(token, pos);
            probe.check_logits(pos, &logits).unwrap();
            token = net.sample_next(&logits, 1, 16, 0, &[], false).0;
            ids.push(token);
        }
        probe
            .check_sequence(&ids, &net.pack_prefix_kv(ids.len()).unwrap())
            .unwrap();
    }
}
