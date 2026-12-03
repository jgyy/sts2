//! Tests of the rules for particular bosses and elites.

mod test_bosses;
mod test_bossfight;
mod test_bowlbugs;
mod test_crabs;
mod test_giant;
mod test_kin;
mod test_knights;
mod test_sandpit;
mod test_small_reads;

use serde_json::Value;
use sts2bot::base::JsonExt;
use sts2bot::cards::CardInfo;
use sts2bot::fight::combat::{self, SimulateArgs};
use sts2bot::Action;

/// The planner's answer that plays this card.
fn play_card(params: Value) -> Option<Action> {
    Some(("play_card".to_string(), params))
}

/// The hand indexes of these cards.
fn indexes(cards: &[Value]) -> Vec<i64> {
    cards.iter().map(|c| c["index"].int()).collect()
}

/// `sorted(v)`.
fn sorted<T: Ord>(mut v: Vec<T>) -> Vec<T> {
    v.sort();
    v
}

/// `combat.simulate(line, foes, **kw).score`.
fn score(line: &[CardInfo], foes: &[combat::Enemy], kw: &SimulateArgs) -> f64 {
    combat::simulate(line, foes, kw).unwrap().score
}
