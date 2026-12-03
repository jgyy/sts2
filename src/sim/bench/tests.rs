//! The live game's boss, card and relic names meet the model's, and a bench of two decks.

use super::*;

/// Each setup's wins on the same `seeds`.
fn wins(setups: &[Setup], seeds: &[i64], threads: usize) -> Vec<usize> {
    scores(setups, seeds, threads).iter().map(|v| v.iter().filter(|x| **x >= 1.0).count()).collect()
}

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
