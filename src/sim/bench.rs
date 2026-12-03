//! One of the first game's bosses fought in the model with a deck as the live bot holds it (card names as the game shows them,
//! relic ids as CommunicationMod gives them): what the boss bench (scripts bosses/deckbench) and the live card rollouts
//! (games/sts1/rollout.rs) are made of.

use std::rc::Rc;

use crate::sim::cards::Card;
use crate::sim::content::Content;
use crate::sim::run::Run;

/// The bosses: a word of the game's name for each (CommunicationMod's `act_boss`, its fight's enemy ids), the act, and the
/// model's encounter.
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
        let code = [include_str!("content/sts1.rs"), include_str!("effects.rs"), include_str!("engine.rs")].concat();
        crate::re!(r#""([A-Z][A-Z0-9_]+)""#).captures_iter(&code).map(|m| m[1].to_string()).collect()
    });
    let flat = live.replace('_', "");
    KNOWN.iter().find(|k| k.replace('_', "") == flat).cloned().unwrap_or_else(|| live.to_string())
}

/// What a fight is: who, the cards (shown names), the relics (live ids), HP, and the boss (act, encounter).
#[derive(Clone, Debug)]
pub struct Setup {
    pub who: String,
    pub cards: Vec<String>,
    pub relics: Vec<String>,
    pub hp: i64,
    pub max_hp: i64,
    pub act: i64,
    pub boss: String,
}

/// The boss fought once on `seed`: won or not.
pub fn fight(g: &Rc<Content>, s: &Setup, seed: i64) -> bool {
    score(g, s, seed) >= 1.0
}

/// The boss fought once on `seed`, as a number: a loss is the share of the boss's HP taken (0 to 1), a win 1 and half the share of
/// our HP left (1 to 1.5), so that a deck far from winning still shows what a card does for it.
pub fn score(g: &Rc<Content>, s: &Setup, seed: i64) -> f64 {
    let mut run = Run::new(g, &s.who, seed, None, 0);
    run.deck = s.cards.iter().filter_map(|c| card(g, &s.who, c)).collect();
    run.relics.clear();
    for r in &s.relics {
        run.gain_relic(&relic_id(r));
    }
    (run.act, run.floor, run.max_hp, run.hp) = (s.act, (17 * s.act - 1).min(55), s.max_hp, s.hp);
    run.bosses.insert(s.act, vec![s.boss.clone()]);
    if run.fight("boss") {
        return 1.0 + 0.5 * run.hp.max(0) as f64 / run.max_hp.max(1) as f64;
    }
    let left = run.log.get("fights").and_then(|f| f.as_array()).and_then(|f| f.last()).and_then(|e| e["foe_left"].as_f64()).unwrap_or(1.0);
    1.0 - left
}

/// Each setup fought on the same `seeds`, on `threads` threads (each with the model of its own): wins per setup.
pub fn wins(setups: &[Setup], seeds: &[i64], threads: usize) -> Vec<usize> {
    scores(setups, seeds, threads).iter().map(|v| v.iter().filter(|x| **x >= 1.0).count()).collect()
}

/// Each setup fought on the same `seeds` (as `wins`): the score of every fight, per setup in the seeds' order of each thread.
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
                    setups.iter().map(|s| mine.iter().map(|seed| score(&g, s, *seed)).collect()).collect::<Vec<Vec<f64>>>()
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| {
                j.join().unwrap_or_else(|e| {
                    let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                    crate::log_warning!(crate::logging::Logger::new("sts2bot.sim"), "a bench fight failed: {why}");
                    Vec::new()
                })
            })
            .collect()
    });
    (0..setups.len()).map(|i| parts.iter().flat_map(|p| p.get(i).cloned().unwrap_or_default()).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_names_meet_the_models() {
        assert_eq!(boss("Awakened One"), Some((3, "AWAKENED_ONE+CULTIST+CULTIST")));
        assert_eq!(boss("BRONZEAUTOMATON"), Some((2, "BRONZE_AUTOMATON")));
        assert_eq!(boss("Donu and Deca"), Some((3, "DONU+DECA")));
        assert_eq!(boss("nobody"), None);
        let g = crate::sim::cli::content("sts1");
        assert_eq!(card(&g, "IRONCLAD", "Strike").map(|c| c.key().to_string()), Some("STRIKE_R".to_string()));
        assert!(card(&g, "THE_SILENT", "All-Out Attack+").is_some() && card(&g, "WATCHER", "No Such Card").is_none());
        assert_eq!(relic_id("PUREWATER"), "PURE_WATER");
        let setup = Setup { who: "IRONCLAD".into(), cards: vec!["Strike".into(); 5], relics: vec![], hp: 80, max_hp: 80, act: 1, boss: "SLIME_BOSS".into() };
        let strong = Setup { cards: ["Demon Form", "Shrug It Off", "Inflame", "Pommel Strike", "Uppercut", "Bash", "Defend", "Defend", "Strike"].map(String::from).to_vec(), ..setup.clone() };
        let w = wins(&[setup, strong], &[1, 2, 3, 4, 5, 6, 7, 8], 2);
        assert_eq!(w.len(), 2);
        assert!(w[1] >= 4 && w[1] <= 8, "{w:?}"); // (the act 1 boss, with a fair deck: mostly won)
    }
}
