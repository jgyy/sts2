//! One of the first game's bosses fought in the model with a deck as the live bot holds it (card names as the game shows them,
//! relic ids as CommunicationMod gives them): what the boss bench (scripts bosses/deckbench) and the live card rollouts
//! (games/sts1/rollout.rs) are made of.

use std::rc::Rc;

use crate::sim::cards::Card;
use crate::sim::content::Content;
use crate::sim::run::Run;

/// The bosses: a word of the game's name for each (CommunicationMod's `act_boss`, its fight's enemy ids), the act, and the
/// model's encounter.
#[rustfmt::skip]
pub const BOSSES: [(&str, i64, &str); 10] = [
    ("SLIME", 1, "SLIME_BOSS"), ("HEXAGHOST", 1, "HEXAGHOST"), ("GUARDIAN", 1, "THE_GUARDIAN"),
    ("AUTOMATON", 2, "BRONZE_AUTOMATON"), ("COLLECTOR", 2, "THE_COLLECTOR"), ("CHAMP", 2, "THE_CHAMP"),
    ("AWAKENED", 3, "AWAKENED_ONE+CULTIST+CULTIST"), ("TIME", 3, "TIME_EATER"), ("DONU", 3, "DONU+DECA"), ("HEART", 4, "CORRUPT_HEART"),
];

/// The act and the model's encounter for a boss the game names ("Awakened One", "AWAKENEDONE").
pub fn boss(name: &str) -> Option<(i64, &'static str)> {
    let name = name.to_uppercase().replace([' ', '_'], "");
    BOSSES.iter().find(|(word, _, _)| name.contains(word)).map(|(_, act, enc)| (*act, *enc))
}

/// A card by its shown name ("Backflip+": upgraded) as the model makes it for this character (its own Strike first).
pub fn card(g: &Content, who: &str, name: &str) -> Option<Card> {
    let (name, up) = match name.strip_suffix('+') {
        Some(n) => (n, true),
        None => (name, false),
    };
    let flat = |s: &str| s.to_uppercase().replace(['-', ' '], "");
    let colors = crate::sim::content::sts1::COLORS();
    let mut keys = g.CARDS.values().filter(|d| flat(&d.name) == flat(name)).map(|d| d.key.clone()).collect::<Vec<_>>();
    keys.sort_by_key(|k| colors.get(k.as_str()).is_none_or(|c| *c != who));
    keys.first().map(|k| (g.make)(k, up))
}

/// The model's id for a relic the live game names (CommunicationMod's ids lack the underscores: PUREWATER, PURE_WATER).
pub fn relic_id(live: &str) -> String {
    static KNOWN: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let code = [
            include_str!("content/sts1.rs"),
            include_str!("content/sts1/run.rs"),
            include_str!("effects.rs"),
            include_str!("effects/turns.rs"),
            include_str!("effects/foes.rs"),
            include_str!("effects/potions.rs"),
            include_str!("engine.rs"),
            include_str!("engine/view.rs"),
            include_str!("engine/turn.rs"),
        ]
        .concat();
        crate::re!(r#""([A-Z][A-Z0-9_]+)""#).captures_iter(&code).map(|m| m[1].to_string()).collect()
    });
    let flat = live.replace('_', "");
    KNOWN.iter().find(|k| k.replace('_', "") == flat).cloned().unwrap_or_else(|| live.to_string())
}

/// What a fight is: who, the cards, the relics, HP, and the boss.
#[derive(Clone, Debug)]
pub struct Setup {
    /// The character's id: IRONCLAD.
    pub who: String,
    /// The deck's cards by their shown names ("Backflip+": upgraded).
    pub cards: Vec<String>,
    /// The relics by their live ids.
    pub relics: Vec<String>,
    /// HP at the fight's start.
    pub hp: i64,
    /// Most HP.
    pub max_hp: i64,
    /// The boss's act.
    pub act: i64,
    /// The model's encounter (`BOSSES`).
    pub boss: String,
}

/// The boss fought once on `seed`: won or not (not, with a warning, when the model has no such character).
pub fn fight(g: &Rc<Content>, s: &Setup, seed: i64) -> bool {
    match score(g, s, seed) {
        Ok(score) => score >= 1.0,
        Err(e) => {
            crate::log_warning!(crate::logging::Logger::new("sts2bot.sim"), "a bench fight failed: {e}");
            false
        }
    }
}

/// The boss fought once on `seed`, as a number: a loss is the share of the boss's HP taken (0 to 1), a win 1 and half the share of
/// our HP left (1 to 1.5), so that a deck far from winning still shows what a card does for it. An error for a character the
/// model does not have.
pub fn score(g: &Rc<Content>, s: &Setup, seed: i64) -> anyhow::Result<f64> {
    let mut run = Run::new(g, &s.who, seed, None, 0)?;
    run.deck = s.cards.iter().filter_map(|c| card(g, &s.who, c)).collect();
    run.relics.clear();
    for r in &s.relics {
        run.gain_relic(&relic_id(r));
    }
    (run.act, run.floor, run.max_hp, run.hp) = (s.act, (17 * s.act - 1).min(55), s.max_hp, s.hp);
    run.bosses.insert(s.act, vec![s.boss.clone()]);
    if run.fight("boss") {
        return Ok(1.0 + 0.5 * run.hp.max(0) as f64 / run.max_hp.max(1) as f64);
    }
    let left = run.log.get("fights").and_then(|f| f.as_array()).and_then(|f| f.last()).and_then(|e| e["foe_left"].as_f64()).unwrap_or(1.0);
    Ok(1.0 - left)
}

/// Each setup fought on the same `seeds`, on `threads` threads (each with the model of its own): the score of every fight, per
/// setup in the seeds' order of each thread.
/// A thread whose fights fail (a model error, a character the model does not have) adds none, with a warning.
pub fn scores(setups: &[Setup], seeds: &[i64], threads: usize) -> Vec<Vec<f64>> {
    let threads = threads.max(1).min(seeds.len().max(1));
    let chunks: Vec<Vec<i64>> = (0..threads).map(|t| seeds.iter().copied().skip(t).step_by(threads).collect()).collect();
    let parts: Vec<Vec<Vec<f64>>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = chunks
            .iter()
            .map(|mine| {
                scope.spawn(move || {
                    crate::logging::disable(Some(crate::logging::Level::Critical));
                    let g = crate::sim::cli::content("sts1");
                    setups.iter().map(|s| mine.iter().map(|seed| score(&g, s, *seed)).collect()).collect::<anyhow::Result<Vec<Vec<f64>>>>()
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| {
                let why = match j.join() {
                    Ok(Ok(part)) => return part,
                    Ok(Err(e)) => e.to_string(),
                    Err(e) => e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default(),
                };
                crate::log_warning!(crate::logging::Logger::new("sts2bot.sim"), "a bench fight failed: {why}");
                Vec::new()
            })
            .collect()
    });
    (0..setups.len()).map(|i| parts.iter().flat_map(|p| p.get(i).cloned().unwrap_or_default()).collect()).collect()
}

#[cfg(test)]
mod tests;
