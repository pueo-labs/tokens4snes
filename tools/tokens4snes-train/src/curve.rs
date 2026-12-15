//! Scaling-law curve fitting (`fit-curve`, #128).
//!
//! Fits `L(D) = c + a * D^(-b)` to `(tokens, loss_or_bpb)` checkpoints via
//! Huber loss, optionally holding out the last `N` points for backtesting and
//! running a seeded bootstrap to produce a 95% confidence interval at
//! `--target-tokens D`.

use crate::flag;
use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub tokens: f64,
    pub loss: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct CurveFit {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub huber_loss: f64,
}

impl CurveFit {
    pub fn predict(&self, tokens: f64) -> f64 {
        self.c + self.a * tokens.powf(-self.b)
    }
}

fn huber(r: f64, delta: f64) -> f64 {
    let a = r.abs();
    if a <= delta {
        0.5 * a * a
    } else {
        delta * (a - 0.5 * delta)
    }
}

/// For a fixed exponent `b`, solves `min_{a >= 0, c >= 0} sum huber(c + a * x_i - y_i)`
/// using iteratively reweighted least squares (IRLS) with clamping to the
/// physically meaningful `a >= 0, c >= 0` cone.
fn fit_linear_huber(points: &[Point], b: f64, delta: f64) -> CurveFit {
    let xs: Vec<f64> = points.iter().map(|p| p.tokens.powf(-b)).collect();
    let ys: Vec<f64> = points.iter().map(|p| p.loss).collect();
    let mut w = vec![1.0f64; points.len()];
    let (mut a, mut c) = (1.0f64, 0.0f64);
    for _ in 0..25 {
        let (mut sw, mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for i in 0..points.len() {
            let wi = w[i];
            sw += wi;
            sx += wi * xs[i];
            sy += wi * ys[i];
            sxx += wi * xs[i] * xs[i];
            sxy += wi * xs[i] * ys[i];
        }
        let det = sw * sxx - sx * sx;
        if det.abs() > 1e-18 {
            a = (sw * sxy - sx * sy) / det;
            c = (sxx * sy - sx * sxy) / det;
        } else {
            a = 0.0;
            c = if sw > 0.0 { sy / sw } else { 0.0 };
        }
        if a < 0.0 {
            a = 0.0;
            c = if sw > 0.0 { (sy / sw).max(0.0) } else { 0.0 };
        }
        if c < 0.0 {
            c = 0.0;
            a = if sxx > 1e-18 { (sxy / sxx).max(0.0) } else { 0.0 };
        }
        for i in 0..points.len() {
            let r = (c + a * xs[i] - ys[i]).abs();
            w[i] = if r <= delta { 1.0 } else { delta / r };
        }
    }
    let loss: f64 = points
        .iter()
        .zip(&xs)
        .map(|(p, &x)| huber(c + a * x - p.loss, delta))
        .sum();
    CurveFit {
        a,
        b,
        c,
        huber_loss: loss,
    }
}

/// Fits `L(D) = c + a * D^(-b)` with coarse-to-fine grid search over `b` and
/// Huber-loss IRLS over `(a, c)`.
pub fn fit_power_law(points: &[Point], delta: f64) -> Result<CurveFit, String> {
    if points.len() < 3 {
        return Err("fit-curve requires at least 3 (tokens, bpb) points".into());
    }
    let mut best = fit_linear_huber(points, 0.1, delta);
    // Coarse grid over b in [0.02, 1.50].
    for step in 2..=150 {
        let b = step as f64 * 0.01;
        let cand = fit_linear_huber(points, b, delta);
        if cand.huber_loss < best.huber_loss {
            best = cand;
        }
    }
    // Fine refinement around best.b.
    let lo = (best.b - 0.02).max(0.005);
    let hi = (best.b + 0.02).min(2.0);
    for k in 0..=80 {
        let b = lo + (hi - lo) * (k as f64 / 80.0);
        let cand = fit_linear_huber(points, b, delta);
        if cand.huber_loss < best.huber_loss {
            best = cand;
        }
    }
    Ok(best)
}

fn load_points_tsv(path: &Path) -> Result<Vec<Point>, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let mut pts = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split('\t').collect();
        if idx == 0 && cols[0].eq_ignore_ascii_case("tokens") {
            continue;
        }
        if cols.len() < 2 {
            return Err(format!("{} line {}: expected tokens<TAB>bpb", path.display(), idx + 1));
        }
        let tokens: f64 = cols[0]
            .parse()
            .map_err(|_| format!("{} line {}: invalid tokens", path.display(), idx + 1))?;
        let loss: f64 = cols[1]
            .parse()
            .map_err(|_| format!("{} line {}: invalid bpb", path.display(), idx + 1))?;
        if !tokens.is_finite() || tokens <= 0.0 || !loss.is_finite() || loss < 0.0 {
            return Err(format!("{} line {}: non-positive tokens or invalid loss", path.display(), idx + 1));
        }
        pts.push(Point { tokens, loss });
    }
    pts.sort_by(|a, b| a.tokens.total_cmp(&b.tokens));
    Ok(pts)
}

fn load_points_from_run(dir: &Path) -> Result<Vec<Point>, String> {
    let raw = std::fs::read_to_string(dir.join("log.tsv"))
        .map_err(|e| format!("read {}/log.tsv: {e}", dir.display()))?;
    let mut pts = Vec::new();
    for line in raw.lines().skip(1) {
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() >= 6
            && let (Ok(bpb), Ok(tokens)) = (cols[4].parse::<f64>(), cols[5].parse::<f64>())
            && tokens > 0.0
            && bpb.is_finite()
        {
            pts.push(Point { tokens, loss: bpb });
        }
    }
    Ok(pts)
}

fn next_u64(state: &mut u64) -> u64 {
    *state ^= *state >> 12;
    *state ^= *state << 25;
    *state ^= *state >> 27;
    state.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

pub fn run(args: &[String]) -> Result<String, String> {
    let mut points = if let Some(path) = flag(args, "--points") {
        load_points_tsv(Path::new(&path))?
    } else if let Some(pos) = args.iter().position(|a| a == "--runs") {
        let dirs: Vec<&String> = args[pos + 1..]
            .iter()
            .take_while(|a| !a.starts_with("--"))
            .collect();
        if dirs.is_empty() {
            return Err("--runs requires at least one run directory".into());
        }
        let mut all = Vec::new();
        for d in dirs {
            all.extend(load_points_from_run(Path::new(d))?);
        }
        all.sort_by(|a, b| a.tokens.total_cmp(&b.tokens));
        all
    } else {
        return Err("usage: fit-curve (--points FILE | --runs DIR...) --target-tokens D [--holdout N] [--resamples 500] [--seed 1]".into());
    };
    let target: f64 = flag(args, "--target-tokens")
        .ok_or("--target-tokens D is required")?
        .parse()
        .map_err(|_| "invalid --target-tokens")?;
    if !target.is_finite() || target <= 0.0 {
        return Err("--target-tokens must be positive".into());
    }
    let holdout: usize = flag(args, "--holdout")
        .map_or(Ok(0), |v| v.parse())
        .map_err(|_| "invalid --holdout")?;
    let resamples: usize = flag(args, "--resamples")
        .map_or(Ok(500), |v| v.parse())
        .map_err(|_| "invalid --resamples")?;
    let seed: u64 = flag(args, "--seed")
        .map_or(Ok(1), |v| v.parse())
        .map_err(|_| "invalid --seed")?;
    let delta: f64 = flag(args, "--delta")
        .map_or(Ok(0.005), |v| v.parse())
        .map_err(|_| "invalid --delta")?;

    if points.len() <= holdout + 2 {
        return Err("need at least 3 fit points after excluding --holdout".into());
    }
    let split_at = points.len() - holdout;
    let holdout_pts = points.split_off(split_at);
    let fit = fit_power_law(&points, delta)?;
    let pred = fit.predict(target);

    let mut rng = seed | 1;
    let mut boot = Vec::with_capacity(resamples.max(1));
    for _ in 0..resamples.max(1) {
        let sample: Vec<Point> = (0..points.len())
            .map(|_| points[(next_u64(&mut rng) as usize) % points.len()])
            .collect();
        if let Ok(bf) = fit_power_law(&sample, delta) {
            boot.push(bf.predict(target));
        }
    }
    boot.sort_by(f64::total_cmp);
    let lo = boot[(boot.len() as f64 * 0.025) as usize];
    let hi = boot[((boot.len() as f64 * 0.975) as usize).min(boot.len() - 1)];

    let mut out = format!(
        "fit-curve (Huber delta={delta}): fit_points={} holdout={} resamples={}\n\
         L(D) = {:.6} + {:.6} * D^(-{:.5}) (huber={:.6})\n\
         target D={:.0}: predicted {:.5} [95% CI {:.5}, {:.5}]\n",
        points.len(),
        holdout_pts.len(),
        boot.len(),
        fit.c,
        fit.a,
        fit.b,
        fit.huber_loss,
        target,
        pred,
        lo,
        hi
    );
    if !holdout_pts.is_empty() {
        let mut mae = 0.0;
        let mut max_err = 0.0f64;
        out.push_str("backtest holdout:\n");
        for p in &holdout_pts {
            let p_hat = fit.predict(p.tokens);
            let err = (p_hat - p.loss).abs();
            mae += err;
            max_err = max_err.max(err);
            writeln!(
                out,
                "  D={:.0} actual={:.5} predicted={:.5} abs_err={:.5}",
                p.tokens, p.loss, p_hat, err
            )
            .unwrap();
        }
        mae /= holdout_pts.len() as f64;
        writeln!(out, "backtest summary: MAE={mae:.5} max_abs_err={max_err:.5}").unwrap();
    }
    Ok(out.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huber_power_law_recovers_scaling_and_resists_outlier() {
        // True law: L(D) = 1.10 + 18.0 * D^(-0.25)
        let true_fn = |d: f64| 1.10 + 18.0 * d.powf(-0.25);
        let budgets = [1e6, 2e6, 5e6, 1e7, 2e7, 5e7, 1e8, 2e8];
        let mut pts: Vec<Point> = budgets
            .iter()
            .enumerate()
            .map(|(i, &d)| Point {
                tokens: d,
                // Plant one outlier at index 2 to verify Huber robustness.
                loss: true_fn(d) + if i == 2 { 0.12 } else { 0.0 },
            })
            .collect();
        let holdout = pts.split_off(6);
        let fit = fit_power_law(&pts, 0.005).unwrap();
        for p in &holdout {
            let err = (fit.predict(p.tokens) - p.loss).abs();
            assert!(err < 0.008, "backtest error {err} too high at D={}", p.tokens);
        }
        let target = 2e9;
        let pred = fit.predict(target);
        let truth = true_fn(target);
        assert!((pred - truth).abs() < 0.015, "pred={pred} vs truth={truth}");
    }
}
