//! The first game's act 2 and 3 bosses as a bench: the decks the live bot brought to them (sts1/fights.jsonl), each fought
//! again in the model with the bot's own planner, and what a card more or less does to the share of fights won. (2026-12-02:
//! the model won 41.8% with the decks that won live, 8.9% with those that lost: it tells them apart.)
//!
//! ```text
//! scripts bosses/deckbench [TRIALS] [WHO] [act3|act4] [pool|+CARD|-CARD|NAME=VALUE ...]
//!     TRIALS   fights a deck and arm (default 30); WHO a character id (default all four); act3: the act 3 bosses
//!     +Name    the card added to every deck ("+Footwork", "+Catalyst+" upgraded); -Name: one copy taken out
//! ```
//!
//! Each arm plays the same seeds, so the differences are paired. The decks are the last DECKS of their kind at Ascension 0,
//! with the relics the model knows, at the HP they came in with; potions are left out.

use std::collections::HashMap;
use std::rc::Rc;

use serde_json::Value;

use crate::base::JsonExt;
use crate::sim::bench;
use crate::sim::content::Content;

/// The decks a character brings to the bench: its newest.
const DECKS: usize = 40;
/// The characters, by the model's ids.
const CHARACTERS: [&str; 4] = ["IRONCLAD", "THE_SILENT", "DEFECT", "WATCHER"];
/// The live boss names (CommunicationMod's ids) and the model's encounter for each.
const BOSSES: [(&str, &str); 7] =
    [("BRONZEAUTOMATON", "BRONZE_AUTOMATON"), ("THECOLLECTOR", "THE_COLLECTOR"), ("CHAMP", "THE_CHAMP"), ("AWAKENEDONE", "AWAKENED_ONE+CULTIST+CULTIST"), ("TIMEEATER", "TIME_EATER"), ("DONU", "DONU+DECA"), ("CORRUPTHEART", "CORRUPT_HEART")];

/// One deck as the live bot fought with it.
struct Deck {
    who: String,
    boss: String,
    cards: Vec<String>,
    relics: Vec<String>,
    hp: i64,
    max_hp: i64,
    won: bool,
    act: i64,
}

/// The model's id of a character the live log names ("The Silent": THE_SILENT).
fn who_of(name: &str) -> Option<&'static str> {
    [("The Ironclad", "IRONCLAD"), ("The Silent", "THE_SILENT"), ("The Defect", "DEFECT"), ("The Watcher", "WATCHER")].iter().find(|(n, _)| *n == name).map(|(_, k)| *k)
}

/// The live boss fights of this act at Ascension 0, the newest DECKS of each character (or of `who` alone).
fn decks(path: &std::path::Path, act: i64, who: Option<&str>) -> Vec<Deck> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut out: Vec<Deck> = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|r| r["act"].int() == act && r["kind"].text() == "boss" && r["ascension"].int() == 0)
        .filter_map(|r| {
            let boss = BOSSES.iter().find(|(live, _)| r["enemies"].list().iter().any(|e| e.text() == *live))?.1;
            Some(Deck {
                who: who_of(&r["character"].text())?.to_string(),
                boss: boss.to_string(),
                cards: r["deck"].list().iter().map(|c| c.text()).collect(),
                relics: r["relics"].list().iter().map(|c| c.text()).collect(),
                hp: r["hp_in"].int(),
                max_hp: r["max_hp"].int(),
                won: !r["died"].truthy(),
                act,
            })
        })
        .collect();
    out.retain(|d| who.is_none_or(|w| w == d.who));
    let mut kept: Vec<Deck> = Vec::new();
    for c in CHARACTERS {
        let mine: Vec<Deck> = out.extract_if(.., |d| d.who == c).collect();
        let skip = mine.len().saturating_sub(DECKS);
        kept.extend(mine.into_iter().skip(skip));
    }
    kept
}

/// Fight `deck`'s boss with `cards` once on `seed`: won or not.
fn fight(g: &Rc<Content>, deck: &Deck, cards: &[String], seed: i64) -> bool {
    let setup = bench::Setup { who: deck.who.clone(), cards: cards.to_vec(), relics: deck.relics.clone(), hp: deck.hp, max_hp: deck.max_hp, act: deck.act, boss: deck.boss.clone() };
    bench::fight(g, &setup, seed)
}

/// The arms: none, then each +CARD / -CARD.
fn arm(cards: &[String], change: &str) -> Vec<String> {
    let mut out = cards.to_vec();
    if let Some(add) = change.strip_prefix('+') {
        out.push(add.to_string());
    } else if let Some(cut) = change.strip_prefix('-') {
        if let Some(i) = out.iter().position(|c| c.trim_end_matches('+').eq_ignore_ascii_case(cut.trim_end_matches('+'))) {
            out.remove(i);
        }
    }
    out
}

/// `scripts bosses/deckbench ARGS...`: 0, or 1 with the error on stderr.
pub(crate) fn main(args: Vec<String>) -> i32 {
    let mut trials = 30;
    let mut who: Option<String> = None;
    let act = if args.iter().any(|a| a == "act4") {
        4
    } else if args.iter().any(|a| a == "act3") {
        3
    } else {
        2
    };
    let mut changes: Vec<String> = vec![String::new()];
    for a in &args {
        if let Ok(n) = a.parse::<usize>() {
            trials = n;
        } else if CHARACTERS.contains(&a.to_uppercase().as_str()) {
            who = Some(a.to_uppercase());
        } else if a.starts_with('+') || a.starts_with('-') {
            changes.push(a.clone());
        } else if let Some((name, value)) = a.split_once('=') {
            // a planner constant (combat.rs, battle.rs) or a setting (learn.rs) for every fight of this run
            let Ok(value) = value.parse::<f64>() else {
                eprintln!("not a number: {a}");
                return 1;
            };
            if !crate::fight::combat::set_tunable(name, value) {
                crate::learn::set_knob(name, value);
            }
            println!("{name} = {value}");
        }
    }
    if args.iter().any(|a| a == "pool") {
        // every card of the character's own pool but its starter cards, one arm each
        let colors = crate::sim::content::sts1::COLORS();
        let g = crate::sim::cli::content("sts1");
        let w = who.clone().unwrap_or_default();
        let mut names: Vec<String> = g.CARDS.values().filter(|d| colors.get(d.key.as_str()) == Some(&w.as_str()) && d.rarity != "Basic").map(|d| format!("+{}", d.name)).collect();
        names.sort();
        changes.extend(names);
    }
    super::super::modelfight::quiet();
    let g = crate::sim::cli::content("sts1");
    let path = crate::supervisor::home().join(".local/state/sts2bot/sts1/fights.jsonl");
    let all: Vec<Deck> = decks(&path, act, who.as_deref());
    if all.is_empty() {
        println!("no act {act} boss decks in {}", path.display());
        return 1;
    }
    let live = all.iter().filter(|d| d.won).count();
    println!("{} decks ({} won live), {} fights a deck and arm", all.len(), live, trials);
    let mut by: HashMap<(String, String), (usize, usize)> = HashMap::new();
    let mut base: Vec<Vec<bool>> = Vec::new();
    for (n, change) in changes.iter().enumerate() {
        let mut won = 0;
        let mut results = Vec::new();
        for (d, deck) in all.iter().enumerate() {
            let cards = arm(&deck.cards, change);
            let w: Vec<bool> = (0..trials).map(|t| fight(&g, deck, &cards, 1000 * d as i64 + t as i64)).collect();
            won += w.iter().filter(|x| **x).count();
            if n == 0 {
                let e = by.entry((deck.who.clone(), deck.boss.clone())).or_default();
                (e.0, e.1) = (e.0 + w.iter().filter(|x| **x).count(), e.1 + trials);
            }
            results.push(w);
        }
        let share = won as f64 / (all.len() * trials) as f64;
        if n == 0 && changes.len() == 1 {
            // does the model tell the decks that won live from those that lost?
            let rate = |w: &Vec<bool>| w.iter().filter(|x| **x).count() as f64 / trials as f64;
            let mean = |won: bool| {
                let xs: Vec<f64> = all.iter().zip(&results).filter(|(d, _)| d.won == won).map(|(_, w)| rate(w)).collect();
                100.0 * xs.iter().sum::<f64>() / xs.len().max(1) as f64
            };
            println!("the model's share for decks that won live {:.1}%, that lost {:.1}%", mean(true), mean(false));
        }
        if n == 0 {
            println!("as they were: {:.1}% won", 100.0 * share);
            let mut rows: Vec<_> = by.iter().collect();
            rows.sort();
            for ((w, b), (k, t)) in rows {
                println!("  {w:11} {b:17} {:5.1}% of {t}", 100.0 * *k as f64 / *t as f64);
            }
            base = results;
        } else {
            // paired: the same deck and seed with and without the change
            let (mut gain, mut loss) = (0, 0);
            for (a, b) in base.iter().zip(&results) {
                for (x, y) in a.iter().zip(b) {
                    gain += (!x && *y) as i64;
                    loss += (*x && !y) as i64;
                }
            }
            let n = (all.len() * trials) as f64;
            let diff = (gain - loss) as f64 / n;
            let se = (((gain + loss) as f64).sqrt() / n).max(1e-9);
            println!("{change:24} {:5.1}%  ({:+.1} points, +-{:.1})", 100.0 * share, 100.0 * diff, 196.0 * se);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn names_the_model_knows() {
        let g = crate::sim::cli::content("sts1");
        let path = crate::supervisor::home().join(".local/state/sts2bot/sts1/fights.jsonl");
        let mut missing = std::collections::BTreeMap::new();
        for d in super::decks(&path, 2, None) {
            for c in &d.cards {
                if crate::sim::bench::card(&g, &d.who, c).is_none() {
                    *missing.entry(c.clone()).or_insert(0) += 1;
                }
            }
        }
        println!("missing: {missing:?}");
    }
}
