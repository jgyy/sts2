//! The model-run simulator (sim/): a fight runs to its end, the ascensions change the run, and the card table is learnt from run files.

use std::rc::Rc;

use serde_json::{json, Value};
use sts2bot::base::{self, JsonExt};
use sts2bot::learn;
use sts2bot::logging;
use sts2bot::sim::cards::Card;
use sts2bot::sim::content::{self, sts2, Content};
use sts2bot::sim::engine::Fight;
use sts2bot::sim::run::Run;

/// Puts the log back when dropped (the original's setUp and tearDown).
struct Scene;

impl Drop for Scene {
    fn drop(&mut self) {
        logging::disable(None);
    }
}

fn _content() -> (Scene, Rc<Content>) {
    logging::disable(Some(logging::Level::Critical));
    learn::update_knobs(&learn::DEFAULTS.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    (Scene, content::content())
}

#[test]
fn test_a_fight_ends() {
    let (_scene, g) = _content();
    let mut run = Run::new(&g, "REGENT", 3, None, 0).unwrap();
    run.act_id = "OVERGROWTH".to_string();
    run.note_deck();
    let foes = ["NIBBIT"].iter().enumerate().map(|(n, k)| sts2::_new(k, n as i64, &mut run, 0, false, None)).collect();
    let mut f = Fight::new(run, foes, "monster");
    f.run_fight();
    assert!(f.won || f.lost);
    assert!(f.round > 0);
}

fn assert_almost_equal(a: f64, b: f64) {
    assert!((a - b).abs() < 5e-8, "{a} != {b}");
}

#[test]
fn test_the_ascensions_change_the_run() {
    let (_scene, g) = _content();
    let run = Run::new(&g, "IRONCLAD", 1, None, 7).unwrap();
    assert_eq!(run.hp, run.max_hp); // (no damaged start)
    assert_eq!((g.boss_heal)(&run), 0.0); // (the next act's Ancient heals: act_start)
    let rare = |odds: &sts2bot::sim::content::Odds| odds["monster"].iter().find(|(r, _)| r == "Rare").unwrap().1;
    assert_almost_equal(rare(&sts2::SCARCE_ODDS()), rare(&sts2::CARD_ODDS()) / 2.0); // A7: half the rares ...
    assert_almost_equal(base::fsum(sts2::SCARCE_ODDS()["elite"].iter().map(|(_r, p)| *p)), 1.0);
    // ... the rest commons
}

#[test]
fn test_a_blitz_run_is_eight_fixed_floors_an_act() {
    let (_scene, g) = _content();
    let blitz = [("blitz".to_string(), 1.0)].into_iter().collect();
    for seed in 1..=8 {
        let mut run = Run::new(&g, "REGENT", seed, Some(&blitz), 4).unwrap();
        assert_eq!((run.hp, run.potion_slots()), (60, 2)); // (A1: 80% of 75 HP; A2: two slots)
        let out = run.play();
        let fights: Vec<(i64, String)> = out["fights"].list().iter().map(|f| (f["floor"].int(), f["kind"].text())).collect();
        let usual = |(floor, kind): &(i64, String)| kind == ["monster", "monster", "", "elite", "", "", "boss", ""][(*floor as usize - 2) % 8];
        assert!(fights.iter().all(usual) && out["floor"].int() <= 24, "{fights:?}");
    }
}

/// A run's line as the card-table tests write it.
fn table_run(floor: i64, picks: Value, lean: f64) -> Value {
    json!({"game": "sts2", "character": "SILENT", "floor": floor, "won": false, "picks": picks, "knobs": {}, "model_lean": lean})
}

fn lines(runs: &[Value]) -> String {
    runs.iter().map(|r| base::json_dumps(r) + "\n").collect()
}

fn sim_main(args: &[&str]) -> i32 {
    sts2bot::sim::cli::main(args.iter().map(|a| a.to_string()).collect())
}

#[test]
fn test_the_card_table_learns_only_from_runs_that_did_not_use_it() {
    let mut runs: Vec<Value> = (0..5).map(|_| table_run(30, json!([[2, "FOOTWORK"]]), 0.0)).collect();
    runs.extend((0..5).map(|_| table_run(20, json!([[2, "DEFLECT"]]), 0.0)));
    runs.extend((0..50).map(|_| table_run(48, json!([[2, "DEFLECT"]]), 1.0))); // (played with the table: left out)
    let d = tempfile::tempdir().unwrap();
    let (src, out) = (d.path().join("runs.jsonl"), d.path().join("cards.json"));
    std::fs::write(&src, lines(&runs)).unwrap();
    assert_eq!(sim_main(&["prior", src.to_str().unwrap(), "--out", out.to_str().unwrap(), "--prior", "10"]), 0);
    let table: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    let table = &table["SILENT"];
    // Par is 25: Footwork's five picks 5 floors over it, Deflect's 5 under, each shrunk to 5/15 of that.
    assert_almost_equal(table["FOOTWORK"].as_f64().unwrap(), base::round_to(25.0 / 15.0, 2));
    assert_almost_equal(table["DEFLECT"].as_f64().unwrap(), base::round_to(-25.0 / 15.0, 2));
}

#[test]
fn test_the_card_table_can_learn_on_top_of_itself() {
    let lean = learn::GAME_DEFAULTS["model_lean"];
    let mut runs: Vec<Value> = (0..5).map(|_| table_run(30, json!([[2, "FOOTWORK"]]), lean)).collect();
    runs.extend((0..5).map(|_| table_run(20, json!([[2, "DEFLECT"]]), lean)));
    runs.extend((0..50).map(|_| table_run(48, json!([[2, "DEFLECT"]]), 0.0))); // (not played with the table at its lean: left out)
    let d = tempfile::tempdir().unwrap();
    let (src, base, out) = (d.path().join("runs.jsonl"), d.path().join("base.json"), d.path().join("cards.json"));
    std::fs::write(&src, lines(&runs)).unwrap();
    std::fs::write(&base, base::json_dumps(&json!({"SILENT": {"FOOTWORK": 1.0, "DEFLECT": -2.5, "NOXIOUS_FUMES": 0.5}, "IRONCLAD": {"BASH": 1.0}}))).unwrap();
    assert_eq!(sim_main(&["prior", src.to_str().unwrap(), "--out", out.to_str().unwrap(), "--prior", "10", "--onto", base.to_str().unwrap()]), 0);
    let table: Value = serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    // What the runs still say (as above, +-25/15) is added to the base, within --most; cards and characters without runs keep theirs.
    assert_eq!(table["SILENT"], json!({"FOOTWORK": base::round_to(1.0 + 25.0 / 15.0, 2), "DEFLECT": -3.0, "NOXIOUS_FUMES": 0.5}));
    assert_eq!(table["IRONCLAD"], json!({"BASH": 1.0}));
}

#[test]
fn test_the_owl_magistrate_lands() {
    let (_scene, g) = _content();
    let mut run = Run::new(&g, "IRONCLAD", 1, None, 0).unwrap();
    run.act_id = "GLORY".to_string();
    run.note_deck();
    let owl = sts2::_new("OWL_MAGISTRATE", 0, &mut run, 1, false, None); // (the original passes "monster" for the slot: not the first)
    let mut f = Fight::new(run, vec![owl], "monster");
    f.start();
    let mut seen = Vec::new();
    for _ in 0..4 {
        f.player_turn_start();
        f.player_turn_end();
        f.enemies_turn();
        let owl = &f.foes[0];
        seen.push((owl.history.last().unwrap().clone(), owl.powers.get("SOAR").is_some_and(|n| *n != 0)));
    }
    // Half damage from attacks while it flies, the round after Judicial Flight; Verdict brings it down.
    let want = [("MAGISTRATE_SCRUTINY", false), ("PECK_ASSAULT", false), ("JUDICIAL_FLIGHT", true), ("VERDICT", false)];
    assert_eq!(seen, want.iter().map(|(m, s)| (m.to_string(), *s)).collect::<Vec<_>>());
}

#[test]
fn test_a_new_axebot_starts_afresh() {
    let (_scene, g) = _content();
    let mut run = Run::new(&g, "IRONCLAD", 1, None, 0).unwrap();
    run.act_id = "GLORY".to_string();
    run.note_deck();
    let bot = sts2::_new("AXEBOT", 0, &mut run, 1, false, None);
    let mut f = Fight::new(run, vec![bot], "monster");
    f.start();
    f.foes[0].powers.insert("STRENGTH".to_string(), 6);
    f.foes[0].powers.insert("VULNERABLE".to_string(), 2);
    let hp = f.foes[0].max_hp;
    f.kill(0);
    let bot = &f.foes[0];
    assert!(bot.alive());
    assert_eq!(bot.powers, indexmap::IndexMap::from([("STOCK".to_string(), 1)])); // (Stock 2 at the start: one replacement used)
    assert_eq!(bot.max_hp, hp + 10);
}

#[test]
fn test_grand_finale_waits_for_an_empty_draw_pile() {
    // (Until 2026-11-26 no "Can only be played if" held in Slay the Spire 2's model: 60 damage to ALL enemies whenever drawn.)
    let (_scene, g) = _content();
    let mut run = Run::new(&g, "SILENT", 1, None, 0).unwrap();
    run.act_id = "OVERGROWTH".to_string();
    run.note_deck();
    let foe = sts2::_new("NIBBIT", 0, &mut run, 0, false, None);
    let mut f = Fight::new(run, vec![foe], "monster");
    f.start();
    f.player_turn_start();
    f.hand.push(Card::new(&g.CARDS["GRAND_FINALE"], false));
    assert!(!f.draw.is_empty());
    assert!(!f.playable(f.hand.last().unwrap()));
    f.draw.clear();
    assert!(f.playable(f.hand.last().unwrap()));
}

#[test]
fn test_what_a_card_text_says_beyond_the_parse_happens() {
    // (2026-11-26: Bone Shards left Osty alive, Fight Me gave the enemy nothing, statuses and copies were never added, Hyperbeam
    // cost no Focus; Reprogram gave its Strength and Dexterity twice.)
    fn played(character: &str, key: &str, setup: impl Fn(&mut Fight)) -> Fight {
        let (_scene, g) = _content();
        let mut run = Run::new(&g, character, 1, None, 0).unwrap();
        run.act_id = "OVERGROWTH".to_string();
        run.note_deck();
        let foe = sts2::_new("NIBBIT", 0, &mut run, 0, false, None);
        let mut f = Fight::new(run, vec![foe], "monster");
        f.start();
        f.player_turn_start();
        f.energy = 6;
        setup(&mut f);
        f.hand.push(Card::new(&g.CARDS[key], false));
        let target = f.foes[0].eid.clone();
        f.play(f.hand.len() as i64 - 1, Some(&target));
        f
    }

    assert_eq!(played("NECROBINDER", "BONE_SHARDS", |f| f.osty = 5).osty, 0);
    assert_eq!(played("NECROBINDER", "BONE_SHARDS", |f| f.osty = 0).block, 0); // ("If Osty is alive")
    assert_eq!(played("IRONCLAD", "FIGHT_ME", |_| {}).foes[0].powers.get("STRENGTH"), Some(&1));
    assert_eq!(played("DEFECT", "FIGHT_THROUGH", |_| {}).discard.iter().filter(|c| c.key() == "WOUND").count(), 2);
    let mut twins: Vec<i64> = played("DEFECT", "ADAPTIVE_STRIKE", |_| {}).discard.iter().filter(|c| c.key() == "ADAPTIVE_STRIKE").map(|c| c.cost()).collect();
    twins.sort();
    assert_eq!(twins, [0, 2]); // (the card itself, and its copy for nothing)
    let mut beam = played("DEFECT", "HYPERBEAM", |f| f.channel("LIGHTNING"));
    assert_eq!((beam.focus(), beam.orb_passive(&beam.orbs[0])), (-3, 0));
    beam.player_turn_end();
    assert_eq!(beam.focus(), 0); // ("this turn")
    let stocked = |f: &mut Fight| {
        for k in ["STRIKE_NECROBINDER", "DEFEND_NECROBINDER", "UNLEASH"] {
            let c = Card::new(&f.game.CARDS[k], false);
            f.discard.push(c);
        }
    };
    let dredged = played("NECROBINDER", "DREDGE", stocked);
    assert_eq!((dredged.hand.len(), dredged.discard.len()), (8, 0)); // (Dredge itself is Exhausted)
    let thrash = played("IRONCLAD", "THRASH", |_| {});
    assert_eq!((thrash.hand.len(), thrash.exhausted.len()), (4, 1)); // (a Strike of the five Exhausted)
    let mut foregone = played("REGENT", "FOREGONE_CONCLUSION", |_| {});
    foregone.player_turn_end();
    foregone.enemies_turn();
    foregone.player_turn_start();
    assert_eq!(foregone.hand.len(), 7);
}
