//! Trial fights: what a change to the deck does against the bosses ahead, found by playing those fights out with the
//! bot's own planner. A card reward is judged by them (`pick`): each card offered, and taking none, meets the same
//! bosses on the same draws, and the one that leaves the fights best off is taken.

use crate::sim::cards::Card;
use crate::sim::content::sts2;
use crate::sim::engine::Fight;
use crate::sim::run::Run;

/// The floor an act's boss stands on.
const BOSS_FLOOR: [i64; 3] = [17, 33, 48];

/// A boss to try a deck against: the encounter's name, its act, and what the fight counts for.
#[derive(Clone, Debug, PartialEq)]
pub struct Trial {
    /// The encounter: KNOWLEDGE_DEMON_BOSS.
    pub boss: String,
    /// The act it ends.
    pub act: i64,
    /// Its share of the verdict.
    pub weight: f64,
}

/// How one trial fight went, from 0 to 2: lost, the share of the enemies' HP taken off; won, 1 and the share of our HP left.
pub fn fight_score(base: &Run, extra: Option<&Card>, trial: &Trial, seed: i64) -> f64 {
    let mut t = base.trial(seed);
    if let Some(c) = extra {
        t.add_card(c.clone());
    }
    t.act = trial.act;
    t.floor = BOSS_FLOOR[(trial.act.clamp(1, 3) - 1) as usize];
    let foes = sts2::encounter_named(&mut t, &trial.boss);
    if foes.is_empty() {
        return 1.0;
    }
    t.note_deck();
    let mut f = Fight::new(t, foes, "boss");
    if f.run_fight() {
        return 1.0 + f.run.hp.max(0) as f64 / f.run.max_hp.max(1) as f64;
    }
    let standing: i64 = f.foes.iter().filter(|x| x.alive() && !x.minion).map(|x| x.hp).sum();
    let whole: i64 = f.foes.iter().filter(|x| !x.minion).map(|x| x.max_hp).sum();
    1.0 - standing as f64 / whole.max(1) as f64
}

/// The bosses a deck is tried against (`mix`: 0 this act's boss, 1 the last act's, 2 both, 3 this act's and the next's).
pub fn trials(run: &mut Run, mix: i64) -> Vec<Trial> {
    let own = sts2::boss_of(run);
    let mut out = Vec::new();
    let ahead = |act: i64, out: &mut Vec<Trial>| {
        let names = sts2::boss_names("", act);
        let share = 1.0 / names.len().max(1) as f64;
        out.extend(names.into_iter().map(|boss| Trial { boss, act, weight: share }));
    };
    if mix != 1 || run.act >= 3 {
        out.push(Trial { boss: own, act: run.act, weight: 1.0 });
    }
    if (mix == 1 || mix == 2) && run.act < 3 {
        ahead(3, &mut out);
    }
    if mix == 3 && run.act < 3 {
        ahead(run.act + 1, &mut out);
    }
    out
}

/// The card of `offered` to take (None: none of them): the one whose deck does best over `n` rounds of the trial fights,
/// each option on the same draws. `skip_edge` is what a card must beat taking none by.
pub fn pick(run: &mut Run, offered: &[Card], can_skip: bool, n: i64, mix: i64, skip_edge: f64) -> Option<usize> {
    let fights = trials(run, mix);
    let seed0 = run.seed.wrapping_mul(1_000_003).wrapping_add(run.floor * 7919);
    let total = |extra: Option<&Card>| -> f64 {
        let mut sum = 0.0;
        for s in 0..n {
            for (k, trial) in fights.iter().enumerate() {
                sum += trial.weight * fight_score(run, extra, trial, seed0.wrapping_add(s * 131 + k as i64 * 17));
            }
        }
        sum / n.max(1) as f64
    };
    let none = if can_skip { Some(total(None) + skip_edge) } else { None };
    let mut best: Option<(usize, f64)> = None;
    for (i, c) in offered.iter().enumerate() {
        let v = total(Some(c));
        if best.is_none_or(|(_, b)| v > b) {
            best = Some((i, v));
        }
    }
    match (best, none) {
        (Some((_, v)), Some(none)) if none >= v => None,
        (Some((i, _)), _) => Some(i),
        (None, _) => None,
    }
}
