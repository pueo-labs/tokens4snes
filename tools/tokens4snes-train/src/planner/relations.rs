//! Development-only scoring and an exact search over predicted relation conflicts.

use super::{
    Example, Plan, Planners, Style, canonical, decode_relations, keyword_parse, legal,
    pair_rel::IntPairRel,
};
use std::collections::HashSet;
use std::fmt::Write as _;

type Edge = (u8, u8, u8);

/// Keep each source's existing preferred edge. In any legal subset, the
/// concepts used as targets cannot also emit edges. For a fixed target set,
/// keep all positive-margin edges from outside the set into it.
pub(super) fn select(
    plan: &Plan,
    edges: impl Iterator<Item = (i128, usize, u8)>,
    baseline: u8,
) -> u8 {
    let edges: Vec<_> = edges
        .map(|(margin, source, target)| {
            let destination = plan.ents.iter().position(|e| e.concept == target).unwrap();
            (margin, 1u8 << source, 1u8 << destination)
        })
        .collect();
    let mut best = baseline;
    let mut best_score: i128 = edges
        .iter()
        .filter(|&&(_, from, _)| baseline & from != 0)
        .map(|&(margin, _, _)| margin)
        .sum();
    for targets in 0..(1u8 << plan.ents.len()) {
        let mut chosen = 0;
        let mut score = 0;
        for &(margin, from, to) in &edges {
            if targets & from == 0 && targets & to != 0 {
                chosen |= from;
                score += margin;
            }
        }
        if score > best_score {
            best = chosen;
            best_score = score;
        }
    }
    best
}

pub(super) fn ensure_caption_isolation(
    train_text: &HashSet<&str>,
    sets: &[(&str, &[Example])],
) -> Result<(), String> {
    let mut overlap = Vec::new();
    for (name, examples) in sets {
        let count = examples
            .iter()
            .filter(|example| train_text.contains(example.text.as_str()))
            .count();
        if count != 0 {
            overlap.push(format!("{name}: {count}"));
        }
    }
    if overlap.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "relation study found captions also in training ({})",
            overlap.join(", ")
        ))
    }
}

fn edges(plan: &Plan) -> Vec<Edge> {
    plan.ents
        .iter()
        .filter(|e| e.rel != 0)
        .map(|e| (e.concept, e.rel, e.target))
        .collect()
}

#[derive(Default)]
struct Binding {
    matching: usize,
    misses: usize,
    extras: usize,
    missing_source: usize,
    missing_target: usize,
    reversed: usize,
    wrong_target: usize,
    wrong_kind: usize,
    exact_sets: usize,
    with_edges: usize,
    exact_with_edges: usize,
    exact_plans: usize,
    legal: usize,
}

impl Binding {
    fn add(&mut self, truth: &Plan, pred: &Plan, want: &[Edge], got: &[Edge]) -> bool {
        let matching = want.iter().filter(|e| got.contains(e)).count();
        let exact = matching == want.len() && matching == got.len();
        self.matching += matching;
        self.misses += want.len() - matching;
        self.extras += got.len() - matching;
        self.exact_sets += usize::from(exact);
        self.with_edges += usize::from(!want.is_empty());
        self.exact_with_edges += usize::from(exact && !want.is_empty());
        self.exact_plans += usize::from(truth == pred);
        self.legal += usize::from(legal(pred).is_ok());
        for &(source, kind, target) in want.iter().filter(|e| !got.contains(e)) {
            self.missing_source += usize::from(!pred.has(source));
            self.missing_target += usize::from(!pred.has(target));
            self.reversed += usize::from(got.contains(&(target, kind, source)));
            if let Some(&(_, got_kind, got_target)) = got.iter().find(|e| e.0 == source) {
                self.wrong_kind += usize::from(got_kind != kind);
                self.wrong_target += usize::from(got_target != target);
            }
        }
        exact
    }

    fn row(&self, out: &mut String, set: &str, arm: &str, n: usize) {
        writeln!(
            out,
            "| {set} | {arm} | {n} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {}/{} | {} | {} |",
            self.matching,
            self.misses,
            self.extras,
            self.missing_source,
            self.missing_target,
            self.reversed,
            self.wrong_kind,
            self.wrong_target,
            self.exact_sets,
            self.exact_with_edges,
            self.with_edges,
            self.exact_plans,
            self.legal
        )
        .unwrap();
    }
}

pub(super) fn study(
    pl: &Planners<'_>,
    sets: &[(&str, &[Example])],
    pair_rel: Option<&IntPairRel>,
) -> String {
    let mut out = String::from(concat!(
        "\nDevelopment relation binding (counts, directed triples, near-water excluded):\n",
        "| set | planner | captions | matched | missed | extra | missing source | missing target | reversed | wrong kind | wrong target | exact relation sets | exact with required edges | exact plans | legal |\n",
        "| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n",
    ));
    let mut pairs = String::from(concat!(
        "\n| set | int8 pairs | changed relation sets | constrained wins | constrained losses |\n",
        "| --- | ---: | ---: | ---: | ---: |\n",
    ));
    let mut pair_vs = String::from(concat!(
        "\n| set | int8 pairs | pairwise changed | pairwise wins vs greedy | pairwise losses vs greedy |\n",
        "| --- | ---: | ---: | ---: | ---: |\n",
    ));
    for (set, examples) in sets {
        for (name, style) in [
            ("canonical", Style::Canonical),
            ("paraphrase", Style::Paraphrase),
            ("novel word", Style::Novel),
        ] {
            let mut score = [
                Binding::default(),
                Binding::default(),
                Binding::default(),
                Binding::default(),
                Binding::default(),
            ];
            let (mut seen, mut changed, mut wins, mut losses) = (0, 0, 0, 0);
            let (mut p_changed, mut p_wins, mut p_losses) = (0, 0, 0);
            for ex in examples.iter().filter(|e| e.style == style) {
                let feats: Vec<_> = pl.feat.feats(&ex.text).into_iter().map(|f| f.0).collect();
                let logits = pl.int8.logits(&feats);
                let (greedy, constrained) = decode_relations(&logits, pl.layout, true);
                let constrained = constrained.unwrap();
                let literal = canonical(&keyword_parse(&ex.text));
                let want = edges(&ex.plan);
                let ordinary = edges(&greedy);
                let adjusted = edges(&constrained);
                score[0].add(&ex.plan, &literal, &want, &edges(&literal));
                let before = score[1].add(&ex.plan, &greedy, &want, &ordinary);
                let after = score[2].add(&ex.plan, &constrained, &want, &adjusted);
                seen += 1;
                changed += usize::from(ordinary != adjusted);
                wins += usize::from(after && !before);
                losses += usize::from(before && !after);
                if let Some(pr) = pair_rel {
                    let (pg, pc) = pr.decode_plan(&ex.text, pl.feat, pl.int8, &logits, pl.layout);
                    let pg_edges = edges(&pg);
                    let pc_edges = edges(&pc);
                    let pg_ok = score[3].add(&ex.plan, &pg, &want, &pg_edges);
                    let pc_ok = score[4].add(&ex.plan, &pc, &want, &pc_edges);
                    let _ = pg_ok;
                    p_changed += usize::from(ordinary != pc_edges);
                    p_wins += usize::from(pc_ok && !before);
                    p_losses += usize::from(before && !pc_ok);
                }
            }
            if seen == 0 {
                continue;
            }
            let name = format!("{set} {name}");
            let arms: &[(&str, usize)] = if pair_rel.is_some() {
                &[
                    ("keyword", 0),
                    ("int8 greedy", 1),
                    ("int8 constrained", 2),
                    ("int8 pairwise", 3),
                    ("int8 pairwise+constrained", 4),
                ]
            } else {
                &[
                    ("keyword", 0),
                    ("int8 greedy", 1),
                    ("int8 constrained", 2),
                ]
            };
            for &(arm, idx) in arms {
                score[idx].row(&mut out, &name, arm, seen);
            }
            writeln!(pairs, "| {name} | {seen} | {changed} | {wins} | {losses} |").unwrap();
            if pair_rel.is_some() {
                writeln!(
                    pair_vs,
                    "| {name} | {seen} | {p_changed} | {p_wins} | {p_losses} |"
                )
                .unwrap();
            }
        }
    }
    out.push_str(&pairs);
    if let Some(pr) = pair_rel {
        writeln!(
            out,
            "\nPairwise relation scorer payload: {} B (sparse {} B, dense {} B, bias+mult {} B)",
            pr.payload_bytes(),
            pr.w_sparse.len(),
            pr.w_dense.len(),
            pr.payload_bytes() - pr.w_sparse.len() - pr.w_dense.len()
        )
        .unwrap();
        out.push_str(&pair_vs);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::{Ent, K_BIRD, K_LOG, K_TURTLE, K_WILLOW, NO_TARGET, R_BY, R_ON, R_UNDER};

    fn plan(triples: &[(u8, u8, u8)]) -> Plan {
        let ents = triples
            .iter()
            .map(|&(concept, rel, target)| Ent {
                concept,
                count: 1,
                rel,
                target,
                near: false,
            })
            .collect();
        Plan {
            kit: 1,
            gallery: false,
            time: 0,
            ents,
        }
    }

    #[test]
    fn missing_and_reversed_edges_still_hurt_exact_binding() {
        let truth = plan(&[
            (K_TURTLE, R_BY, K_LOG),
            (K_LOG, 0, NO_TARGET),
            (K_BIRD, R_ON, K_LOG),
            (K_WILLOW, 0, NO_TARGET),
        ]);
        let reversed = plan(&[(K_TURTLE, 0, NO_TARGET), (K_LOG, R_BY, K_TURTLE)]);
        let mut score = Binding::default();
        assert!(!score.add(&truth, &reversed, &edges(&truth), &edges(&reversed)));
        assert_eq!((score.matching, score.misses, score.extras), (0, 2, 1));
        assert_eq!(
            (score.missing_source, score.missing_target, score.reversed),
            (1, 0, 1)
        );

        let wrong = plan(&[(K_TURTLE, R_UNDER, K_WILLOW), (K_WILLOW, 0, NO_TARGET)]);
        assert!(!score.add(&truth, &wrong, &edges(&truth), &edges(&wrong)));
        assert_eq!((score.wrong_target, score.wrong_kind), (1, 1));
        assert_eq!((score.missing_source, score.missing_target), (2, 2));
        assert!(score.add(&truth, &truth, &edges(&truth), &edges(&truth)));
    }

    #[test]
    fn selecting_target_roles_can_keep_two_edges_and_preserves_greedy_on_ties() {
        let p = plan(&[
            (K_TURTLE, 0, NO_TARGET),
            (K_LOG, R_BY, K_WILLOW),
            (K_BIRD, 0, NO_TARGET),
            (K_WILLOW, 0, NO_TARGET),
        ]);
        let mut edges = [(5, 1, K_WILLOW), (3, 0, K_LOG), (3, 2, K_LOG)];
        assert_eq!(select(&p, edges.into_iter(), 0b010), 0b101);
        edges[2].0 = 2;
        assert_eq!(select(&p, edges.into_iter(), 0b010), 0b010);
    }

    #[test]
    fn duplicate_captions_in_either_development_split_block_the_study() {
        let train = HashSet::from(["A TURTLE ON A LOG", "A BIRD IN THE DAY"]);
        let make = |text: &str| Example {
            text: text.into(),
            plan: plan(&[(K_LOG, 0, NO_TARGET)]),
            style: Style::Canonical,
        };
        let dev = [make("A LOG IN THE DAY")];
        let dev_combo = [make("A TURTLE ON A LOG")];
        assert!(ensure_caption_isolation(&train, &[("dev", &dev), ("dev-combo", &[])]).is_ok());
        let blocked = ensure_caption_isolation(&train, &[("dev", &dev), ("dev-combo", &dev_combo)])
            .unwrap_err();
        assert!(blocked.contains("dev-combo: 1"), "{blocked}");
        let blocked = ensure_caption_isolation(&train, &[("dev", &dev_combo), ("dev-combo", &[])])
            .unwrap_err();
        assert!(blocked.contains("dev: 1"), "{blocked}");
    }

    #[test]
    fn paired_decode_resolves_margins_that_round_to_the_same_float() {
        use crate::planner::{Layout, O_KIT};
        let layout = Layout::Concepts;
        let a = layout.attr();
        let mut logits = vec![0.0; layout.outputs()];
        logits[O_KIT + 1] = 1.0;
        for (concept, rel, target, none) in [
            (K_TURTLE, R_ON, K_LOG, -1.0),
            (K_LOG, R_BY, K_WILLOW, -2.0),
            (K_WILLOW, 0, NO_TARGET, 0.0),
        ] {
            let base = layout.base(0, concept);
            logits[base + 1] = 1.0;
            logits[base + a.rel] = none;
            if rel != 0 {
                logits[base + a.rel + usize::from(rel)] = ((1u64 << 53) - 1) as f64;
                logits[base + a.tgt + usize::from(target)] = 1.0;
            }
        }
        let (greedy, constrained) = decode_relations(&logits, layout, true);
        assert_eq!(edges(&greedy), [(K_TURTLE, R_ON, K_LOG)]);
        assert_eq!(edges(&constrained.unwrap()), [(K_LOG, R_BY, K_WILLOW)]);
    }

    #[test]
    fn paired_decode_keeps_subjects_and_rechecks_near_eligibility() {
        use crate::planner::{Layout, O_KIT, decode};
        let layout = Layout::Concepts;
        let a = layout.attr();
        let mut logits = vec![0.0; layout.outputs()];
        logits[O_KIT + 1] = 1.0;
        for (concept, rel, target, margin) in [
            (K_TURTLE, R_ON, K_LOG, 3.0),
            (K_LOG, R_BY, K_WILLOW, 5.0),
            (K_BIRD, R_ON, K_LOG, 3.0),
            (K_WILLOW, 0, NO_TARGET, 0.0),
        ] {
            let base = layout.base(0, concept);
            logits[base + 1] = 1.0;
            logits[base + a.rel + usize::from(rel)] = margin;
            logits[base + a.near + 1] = 1.0;
            if rel != 0 {
                logits[base + a.tgt + usize::from(target)] = 1.0;
            }
        }
        let (baseline, alternative) = decode_relations(&logits, layout, true);
        let alternative = alternative.unwrap();
        assert_eq!(baseline, decode(&logits, layout));
        assert_eq!(edges(&baseline), [(K_LOG, R_BY, K_WILLOW)]);
        assert_eq!(
            edges(&alternative),
            [(K_TURTLE, R_ON, K_LOG), (K_BIRD, R_ON, K_LOG)]
        );
        assert!(
            alternative
                .ents
                .iter()
                .find(|e| e.concept == K_WILLOW)
                .unwrap()
                .near
        );
        assert!(legal(&baseline).is_ok());
        assert!(legal(&alternative).is_ok());
    }
}
