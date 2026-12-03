//! Card rewards judged by fighting (the live bot only): the deck as it is and with each card offered, against this act's boss in
//! the model (sim/bench.rs), on the same seeds. A card's gain in the fights' score (bench::score: a deck far from winning still
//! shows the HP it takes off the boss) goes into its rating (achieve::lean), WEIGHT points a point. (2026-12-02: the boss bench told the decks that
//! beat an act 2 boss live from those that lost, 41.8% against 8.9%.)

use std::cell::RefCell;
use std::collections::HashMap;

use serde_json::Value;

use crate::base::JsonExt;
use crate::cards::key_of;
use crate::sim::bench;

pub const FIGHTS: i64 = 18; // seeds a deck (each arm fights the same ones; 40 cost 1-3 s a reward, 24 a quarter of the wall time at ~23 rollouts a run)
pub const THREADS: usize = 12; // (the game keeps a core or two of its own; 6 until 2026-12-03, when card and shop screens were seen to wait)
pub const WEIGHT: f64 = 12.0; // rating points for a whole point of the mean fight score (bench::score: a fight turned from a loss to a win is about 0.5)

thread_local! {
    static SHIFTS: RefCell<(String, HashMap<String, f64>)> = RefCell::new((String::new(), HashMap::new())); // (the screen, name -> shift)
}

/// The fights for a card reward screen (`g`: CommunicationMod's game state, `offered`: its cards), once per screen.
pub fn prepare(g: &Value, offered: &[Value]) {
    let names: Vec<String> = offered.iter().map(|c| c["name"].text()).collect();
    judge(g, offered, format!("{}:{}:{}", g["seed"], g["floor"], names.join(",")));
}

/// The fights for a Merchant's shelf, once per visit (`prepare`'s).
pub fn prepare_once(g: &Value, offered: &[Value]) {
    judge(g, offered, format!("{}:{}:shop", g["seed"], g["floor"]));
}

fn judge(g: &Value, offered: &[Value], screen: String) {
    if !super::achieve::following() || offered.is_empty() || SHIFTS.with(|s| s.borrow().0 == screen) {
        return;
    }
    let names: Vec<String> = offered.iter().map(|c| c["name"].text()).collect();
    let who = g["class"].text().to_uppercase();
    if who == "WATCHER" {
        // (the model's stances fall short of the game's: its Watcher wins 6% at A0, the live one the most of four)
        SHIFTS.with(|s| *s.borrow_mut() = (screen, HashMap::new()));
        return;
    }
    let act = g["act"].int().clamp(1, 3);
    let mut bosses: Vec<(i64, String)> = match bench::boss(&g["act_boss"].text()) {
        Some((act, enc)) => vec![(act, enc.to_string())],
        None => of_act(act),
    };
    let for_keys = g["final_act_available"].truthy() && super::achieve::keys_wanted(g);
    if act == 3 && for_keys {
        bosses.extend(of_act(4)); // (a run for the keys: the Heart's fight counts as much as the act 3 boss's)
    }
    let (mut shifts, won) = fights(g, &who, &names, &bosses);
    if won >= 0.9 && (act < 3 || for_keys) {
        // this boss is beaten as it is: what the card is for is the next act's (one of three; after act 3, in a run for the keys,
        // the Corrupt Heart)
        shifts = fights(g, &who, &names, &of_act(act + 1)).0;
    }
    SHIFTS.with(|s| *s.borrow_mut() = (screen, shifts));
}

fn of_act(act: i64) -> Vec<(i64, String)> {
    bench::BOSSES.iter().filter(|(_, a, _)| *a == act).map(|(_, a, enc)| (*a, enc.to_string())).collect()
}

/// The deck with and without each card against `bosses` (FIGHTS seeds in all): each card's shift, and the share the deck won.
fn fights(g: &Value, who: &str, names: &[String], bosses: &[(i64, String)]) -> (HashMap<String, f64>, f64) {
    let deck: Vec<String> = g["deck"].list().iter().map(|c| c["name"].text()).collect();
    let relics: Vec<String> = g["relics"].list().iter().map(|r| key_of(&r["id"].text())).collect();
    let max_hp = g["max_hp"].int();
    let mut setups: Vec<bench::Setup> = Vec::new();
    for (act, boss) in bosses {
        for extra in std::iter::once(None).chain(names.iter().map(Some)) {
            let mut cards = deck.clone();
            cards.extend(extra.cloned());
            setups.push(bench::Setup { who: who.to_string(), cards, relics: relics.clone(), hp: max_hp, max_hp, act: *act, boss: boss.clone() });
        }
    }
    let base = g["seed"].as_i64().unwrap_or(0).rem_euclid(1 << 30) + g["floor"].int() * 1000;
    let seeds: Vec<i64> = (0..FIGHTS / bosses.len() as i64).map(|i| base + i).collect();
    let started = std::time::Instant::now();
    let scores = bench::scores(&setups, &seeds, THREADS);
    let arms = names.len() + 1;
    let fought = (seeds.len() * bosses.len()) as f64;
    let total = |arm: usize| -> f64 { (0..bosses.len()).map(|b| scores[b * arms + arm].iter().sum::<f64>()).sum() };
    let shifts: HashMap<String, f64> = names.iter().enumerate().map(|(n, name)| (name.clone(), WEIGHT * (total(n + 1) - total(0)) / fought.max(1.0))).collect();
    let won = (0..bosses.len()).map(|b| scores[b * arms].iter().filter(|x| **x >= 1.0).count()).sum::<usize>() as f64 / fought.max(1.0);
    let shown: Vec<String> = names.iter().map(|n| format!("{n} {:+.1}", shifts[n])).collect();
    crate::log_debug!(crate::logging::Logger::new("sts2bot.sts1"), "rollout vs {} ({} ms): deck wins {:.0}%; {}", bosses.iter().map(|b| b.1.as_str()).collect::<Vec<_>>().join("/"),
                      started.elapsed().as_millis(), 100.0 * won, shown.join(", "));
    (shifts, won)
}

/// The card's rollout shift on the card reward screen last prepared (0 for any other card).
pub fn shift(name: &str) -> f64 {
    SHIFTS.with(|s| s.borrow().1.get(name).copied().unwrap_or(0.0))
}
