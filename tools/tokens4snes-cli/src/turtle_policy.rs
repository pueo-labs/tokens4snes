//! Compact 16-state integer wildlife policy for Super TURTLE (#207).
//!
//! Compares three policies using the exact same legal actions and animation
//! budget:
//!   - AuthoredRules: deterministic pond rules with prior-visit memory.
//!   - MemoryOff: identical rules with the prior-visit memory bit ignored.
//!   - LearnedPolicy: compact integer linear classifier trained on original
//!     pond observation scenarios and distilled to a 16-byte ROM table.

/// Legal underwater minnow actions owned by the native simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum FishAction {
    Feeding = 0,
    Schooling = 1,
    SeekingCover = 2,
    Returning = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PondPolicyKind {
    AuthoredRules,
    MemoryOff,
    LearnedPolicy,
}

/// 4-bit public pond observation packed identically on the 65816.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PondObs {
    pub near_shelter: bool,
    pub recent_footfalls: bool,
    pub recent_shadow: bool,
    pub prior_calm_memory: bool,
}

impl PondObs {
    #[cfg(test)]
    pub(crate) fn index(self) -> usize {
        usize::from(self.near_shelter)
            | (usize::from(self.recent_footfalls) << 1)
            | (usize::from(self.recent_shadow) << 2)
            | (usize::from(self.prior_calm_memory) << 3)
    }

    pub(crate) fn from_index(bits: usize) -> Self {
        Self {
            near_shelter: (bits & 1) != 0,
            recent_footfalls: (bits & 2) != 0,
            recent_shadow: (bits & 4) != 0,
            prior_calm_memory: (bits & 8) != 0,
        }
    }
}

/// Authored pond rules:
/// - A recent shadow with rushing footfalls sends fish under cover.
/// - Without footfalls, a remembered calm visitor lets them return sooner.
/// - Near shelter with calm visit memory invites feeding; without memory they
///   stay cautiously schooling (or seek cover on footfalls).
pub(crate) fn authored_action(obs: PondObs) -> FishAction {
    if obs.recent_shadow {
        if obs.prior_calm_memory && !obs.recent_footfalls {
            FishAction::Returning
        } else {
            FishAction::SeekingCover
        }
    } else if obs.recent_footfalls {
        if obs.prior_calm_memory {
            FishAction::Schooling
        } else {
            FishAction::SeekingCover
        }
    } else if obs.near_shelter {
        if obs.prior_calm_memory {
            FishAction::Feeding
        } else {
            FishAction::Schooling
        }
    } else if obs.prior_calm_memory {
        FishAction::Feeding
    } else {
        FishAction::Returning
    }
}

/// Memory-off control: drops bit 3 (`prior_calm_memory`) completely.
pub(crate) fn memory_off_action(mut obs: PondObs) -> FishAction {
    obs.prior_calm_memory = false;
    authored_action(obs)
}

/// Compact integer linear classifier (4 actions x 5 signed weights: bias + 4 features)
/// trained with fixed-point perceptron updates on original pond observation pairs.
pub(crate) fn train_integer_weights() -> [[i16; 5]; 4] {
    // Twelve original labeled rehearsal observations (holding back four corner states).
    let samples: [(PondObs, FishAction); 12] = [
        (PondObs::from_index(0b0000), FishAction::Returning),
        (PondObs::from_index(0b0001), FishAction::Schooling),
        (PondObs::from_index(0b0010), FishAction::SeekingCover),
        (PondObs::from_index(0b0011), FishAction::SeekingCover),
        (PondObs::from_index(0b0100), FishAction::SeekingCover),
        (PondObs::from_index(0b0101), FishAction::SeekingCover),
        (PondObs::from_index(0b0111), FishAction::SeekingCover),
        (PondObs::from_index(0b1000), FishAction::Feeding),
        (PondObs::from_index(0b1001), FishAction::Feeding),
        (PondObs::from_index(0b1010), FishAction::Schooling),
        (PondObs::from_index(0b1011), FishAction::Schooling),
        (PondObs::from_index(0b1101), FishAction::Returning),
    ];
    let mut w = [[0i16; 5]; 4];
    for _epoch in 0..40 {
        let mut mistakes = 0;
        for (obs, target) in samples {
            let x = features(obs);
            let pred = predict_with_weights(&w, &x);
            if pred != target {
                mistakes += 1;
                let t = target as usize;
                let p = pred as usize;
                for k in 0..5 {
                    w[t][k] += x[k];
                    w[p][k] -= x[k];
                }
            }
        }
        if mistakes == 0 {
            break;
        }
    }
    w
}

fn features(obs: PondObs) -> [i16; 5] {
    let b = |flag: bool| if flag { 1 } else { -1 };
    [
        1,
        b(obs.near_shelter),
        b(obs.recent_footfalls),
        b(obs.recent_shadow),
        b(obs.prior_calm_memory),
    ]
}

fn predict_with_weights(w: &[[i16; 5]; 4], x: &[i16; 5]) -> FishAction {
    let mut best = 0usize;
    let mut best_score = i32::MIN;
    for (cls, row) in w.iter().enumerate() {
        let score: i32 = row
            .iter()
            .zip(x)
            .map(|(&wi, &xi)| i32::from(wi) * i32::from(xi))
            .sum();
        if score > best_score {
            best_score = score;
            best = cls;
        }
    }
    match best {
        0 => FishAction::Feeding,
        1 => FishAction::Schooling,
        2 => FishAction::SeekingCover,
        _ => FishAction::Returning,
    }
}

pub(crate) fn policy_table(kind: PondPolicyKind) -> [u8; 16] {
    let weights = train_integer_weights();
    std::array::from_fn(|bits| {
        let obs = PondObs::from_index(bits);
        let action = match kind {
            PondPolicyKind::AuthoredRules => authored_action(obs),
            PondPolicyKind::MemoryOff => memory_off_action(obs),
            PondPolicyKind::LearnedPolicy => predict_with_weights(&weights, &features(obs)),
        };
        action as u8
    })
}

pub(crate) fn install(rom: &mut [u8], kind: PondPolicyKind) -> Result<(), String> {
    const TAG: &[u8] = b"TURTLE-WILDLIFE-POLICY\0";
    let start = rom
        .windows(TAG.len())
        .position(|w| w == TAG)
        .ok_or("missing wildlife policy marker")?
        + TAG.len();
    rom[start..start + 16].copy_from_slice(&policy_table(kind));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learned_policy_generalizes_and_differs_from_memory_off_on_prior_visits() {
        let authored = policy_table(PondPolicyKind::AuthoredRules);
        let memory_off = policy_table(PondPolicyKind::MemoryOff);
        let learned = policy_table(PondPolicyKind::LearnedPolicy);

        // Learned integer policy matches authored rules across all 16 states
        // (including the 4 held-out combinations).
        assert_eq!(learned, authored);

        // Same final position near shelter (bit 0 = 1), no active shadow/footfalls:
        // quiet visitor (bit 3 = 1) vs rushed/new visitor (bit 3 = 0) MUST diverge
        // under both authored and learned policies, and collapse under memory-off.
        let quiet_idx = PondObs {
            near_shelter: true,
            recent_footfalls: false,
            recent_shadow: false,
            prior_calm_memory: true,
        }
        .index();
        let rushed_idx = PondObs {
            near_shelter: true,
            recent_footfalls: false,
            recent_shadow: false,
            prior_calm_memory: false,
        }
        .index();
        assert_eq!(learned[quiet_idx], FishAction::Feeding as u8);
        assert_eq!(learned[rushed_idx], FishAction::Schooling as u8);
        assert_eq!(memory_off[quiet_idx], memory_off[rushed_idx]);
    }
}
