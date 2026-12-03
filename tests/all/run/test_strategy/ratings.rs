//! The card record (LearnedRatings), what a card is worth in this deck, the end-of-run screen, upgrades and the settings.

use super::*;

// LearnedRatings

#[test]
fn test_cards_that_went_far_rise_and_the_rest_fall() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("card_stats.json");
    let mut stats = learn::CardStats::new(Some(path.clone()));
    for floor in [10, 17, 17, 20, 25, 33] {
        // what is usual for this character
        stats.record("The Silent", floor, false, &[]);
    }
    assert_eq!(stats.shift("The Regent", "Footwork", None), 0.0); // nothing known: no opinion
    let fresh = stats.shift("The Silent", "Footwork", None);
    for _ in 0..40 {
        // (a card's own record counts slowly: learn.PRIOR_PICKS)
        stats.record("The Silent", 45, false, &[(3, "Footwork+".to_string()), (5, "Slice".to_string())]);
        stats.record("The Silent", 8, false, &[(3, "Slice".to_string())]);
    }
    assert!(stats.shift("The Silent", "Footwork", None) > fresh + 0.5);
    assert!(stats.shift("The Silent", "Slice", None) < stats.shift("The Silent", "Footwork", None));
    let mut again = learn::CardStats::new(Some(path)); // kept between sessions
    assert_eq!(again.shift("The Silent", "Footwork", None), stats.shift("The Silent", "Footwork", None));
    assert!(again.finals["The Silent"].len() as i64 <= learn::HISTORY);
}

#[test]
fn test_an_elite_met_hurt_costs_more_than_its_average() {
    let (healthy, sore, hurt, low) = {
        let _k = learn::with_knobs(&[("elite_worth", 2.5)]);
        // At 70% HP one of these fights was lost in 8; at 60%, a third of them.
        let v: Vec<f64> = [80.0, 56.0, 48.0, 38.0].iter().map(|hp| path_value(&[("Elite", 5), ("Monster", 6)], *hp, 80, 0, 2)).collect();
        (v[0], v[1], v[2], v[3])
    };
    assert!(sore < healthy - 2.0);
    assert!(hurt < healthy - 5.0);
    assert!(low < hurt - 5.0);
}

#[test]
fn test_a_fight_met_badly_hurt_is_priced_as_the_risk_it_is() {
    let fight_first = [("Monster", 10), ("RestSite", 11), ("RestSite", 12), ("Boss", 13)];
    let rest_first = [("RestSite", 10), ("Monster", 11), ("RestSite", 12), ("Boss", 13)];
    // On 23 of 80 HP in act 3 the fight that comes before any rest is the one that ends runs.
    assert!(path_value(&fight_first, 23.0, 80, 100, 3) < path_value(&rest_first, 23.0, 80, 100, 3) - 8.0);
    // Healthy, the order makes no difference; and act 1 fights are not priced this way at all.
    assert!((path_value(&fight_first, 70.0, 80, 100, 3) - path_value(&rest_first, 70.0, 80, 100, 3)).abs() <= 0.5);
    assert!(path_value(&[("Monster", 10)], 23.0, 80, 100, 1) > path_value(&[("Monster", 10)], 23.0, 80, 100, 3) + 7.0);
}

#[test]
fn test_an_act_3_elite_is_a_fifth_of_a_run_and_its_relic_has_one_boss_left() {
    // Sixteen met on Ascension 5-6: three ended the run there, two more left it to die in the next room.
    let on = [("RestSite", 10), ("Monster", 11), ("RestSite", 12), ("Boss", 13)];
    let (with_elite, without) = ([vec![("Elite", 9)], on.to_vec()].concat(), [vec![("Unknown", 9)], on.to_vec()].concat());
    let _k = learn::with_knobs(&[("elite_worth", 6.0), ("upgrade_worth", 2.5)]);
    assert!(path_value(&with_elite, 98.0, 100, 0, 3) < path_value(&without, 98.0, 100, 0, 3));
    // ... while in act 2 the same choice still goes to the elite (its relic has an act and a half to pay).
    assert!(path_value(&with_elite, 98.0, 100, 0, 2) > path_value(&without, 98.0, 100, 0, 2));
}

#[test]
fn test_hp_given_up_in_an_act_3_event_costs_more() {
    let mushroom = json!({"title": "Fragrant Mushroom", "description": "Lose 15 HP. Upgrade 2 random cards."});
    let value = |act: Option<i64>| events::_event_option_value(&mushroom, 60, 80, EventOptionValueArgs { act, ..Default::default() });
    let (early, late) = (value(Some(2)), value(Some(3)));
    approx(early - late, 12.0 * 15.0 / 60.0 * (events::ACT3_HP - 1.0));
    assert_eq!(value(None), early);
}

#[test]
fn test_star_makers_are_worth_less_once_nothing_spends_their_stars() {
    let venerate = |i: i64| card(i, "VENERATE", "Venerate", "Skill", 1, &format!("Gain {STAR}{STAR}."), "Self");
    let deck = [venerate(0), venerate(1), STRIKE(2), STRIKE(3)]; // makes 4 Stars a cycle, spends none
    let cache = card(9, "HIDDEN_CACHE", "Hidden Cache", "Skill", 1, &format!("Gain {STAR}. Next turn, gain {STAR}{STAR}{STAR}."), "Self");
    assert!(strategy::deck_fit(&cache, &deck, None, 3) < -0.4);
    assert_eq!(strategy::deck_fit(&cache, &[STRIKE(0)], None, 3), 0.0); // an empty star bank still wants makers
}

#[test]
fn test_a_deck_short_of_stars_wants_makers_not_one_more_card_that_spends_them() {
    let star = |i: i64, name: &str, need: i64, text: &str| with(card(i, &name.to_uppercase().replace(' ', "_"), name, "Attack", 0, text, "AnyEnemy"), json!({"star_cost": need}));
    let venerate = card(0, "VENERATE", "Venerate", "Skill", 1, &format!("Gain {STAR}{STAR}."), "Self");
    let blow = card(1, "KNOCKOUT_BLOW", "Knockout Blow", "Attack", 3, &format!("Deal 30 damage. If this kills an enemy, gain {}.", STAR.repeat(5)), "AnyEnemy");
    let deck = [venerate, blow, star(2, "Falling Star", 2, "Deal 8 damage."), star(3, "Astral Pulse", 3, "Deal 6 damage to ALL enemies twice."), STRIKE(4)];
    // Needs 5 Stars a cycle and makes 3 (the Blow's five come with a kill: one), plus the one the fight starts with.
    assert!(strategy::deck_fit(&star(9, "Seven Stars", 7, "Deal 7 damage to ALL enemies 7 times."), &deck, None, 3) < -3.5);
    let glow = card(8, "GLOW", "Glow", "Skill", 1, &format!("Gain {STAR}. Draw 1 card. Next turn, draw 1 card."), "Self");
    assert!(strategy::deck_fit(&glow, &deck, None, 3) > 0.4);
}

#[test]
fn test_a_strike_is_removed_before_a_defend() {
    let cards_ = [DEFEND(0), STRIKE(1), card(2, "POMMEL_STRIKE", "Pommel Strike", "Attack", 1, "Deal 9 damage. Draw 1 card.", "AnyEnemy")];
    let order: Vec<i64> = strategy::_pick_order(&cards_, "Choose a card to Remove.", "", None).iter().map(|x| x["index"].as_i64().unwrap()).collect();
    assert_eq!(order, [1, 0, 2]);
}

#[test]
fn test_an_attack_is_worth_more_to_a_deck_that_cannot_kill() {
    let attack = card(0, "DEFILE", "Defile", "Attack", 1, "Ethereal. Deal 13 damage.", "AnyEnemy");
    let block = card(1, "DEFY", "Defy", "Skill", 1, "Gain 6 Block. Apply 1 Weak.", "AnyEnemy");
    let starter: Vec<Value> = (0..4).map(STRIKE).chain((4..10).map(DEFEND)).collect();
    let first = deck_fit(&attack, &starter, 1);
    assert!(first > 1.0); // the starter deck does 2.4 for an energy
    assert_eq!(deck_fit(&block, &starter, 1), 0.0);
    assert_eq!(strategy::deck_fit(&attack, &starter, None, 3), 0.0); // (no act: no opinion)
                                                                     // Each attack taken makes the next one matter less, and a deck with enough of them gets no nudge.
    let second = deck_fit(&attack, &[starter.clone(), vec![with(attack.clone(), json!({"name": "Something Else", "id": "ELSE"}))]].concat(), 1);
    assert!(second < first);
    let armed: Vec<Value> = starter.iter().cloned().chain((10..18).map(|i| card(i, &format!("BIG_{i}"), &format!("Big {i}"), "Attack", 1, "Deal 14 damage.", "AnyEnemy"))).collect();
    assert_eq!(deck_fit(&attack, &armed, 2), 0.0);
    // A deck of Block and Powers late in a run is as short of damage as the starter was.
    let soft: Vec<Value> = starter.iter().cloned().chain((0..10).map(|i| with(block.clone(), json!({"id": format!("B{i}"), "name": format!("B{i}")})))).collect();
    assert!(deck_fit(&attack, &soft, 2) > 1.0);
}

#[test]
fn test_the_first_attack_of_a_run_comes_before_what_pays_off_later() {
    let defend = c("DEFEND_REGENT", "Defend", "Skill", 1, "Gain 5 Block.");
    let attack = c("KINGLY_PUNCH", "Kingly Punch", "Attack", 1, "Deal 8 damage.");
    let star = with(c("FALLING_STAR", "Falling Star", "Attack", 0, "Deal 8 damage. Apply 1 Weak. Apply 1 Vulnerable."), json!({"star_cost": 2}));
    let starter = [times(c("STRIKE_REGENT", "Strike", "Attack", 1, "Deal 6 damage."), 4), times(defend.clone(), 4), vec![star]].concat();
    let other = with(attack.clone(), json!({"id": "OTHER", "name": "Other"}));
    let first = deck_fit(&attack, &starter, 1);
    assert!(first >= 3.0); // (the Regent's own Falling Star is not one it has taken)
    let second = deck_fit(&attack, &[starter.clone(), vec![other.clone()]].concat(), 1);
    assert!(second <= 2.0);
    assert!(deck_fit(&attack, &starter, 2) <= 2.0); // act 1 only
                                                    // How hard a deck short of damage leans to attacks is a setting under test.
    let soft: Vec<Value> = starter.iter().cloned().chain((0..8).map(|i| with(defend.clone(), json!({"id": format!("B{i}"), "name": format!("B{i}")})))).chain([other]).collect();
    {
        let _k = learn::with_knobs(&[("punch", 1.8)]);
        assert!(deck_fit(&attack, &soft, 2) > 3.0);
    }
    {
        let _k = learn::with_knobs(&[("punch", 0.9)]);
        assert!(deck_fit(&attack, &soft, 2) <= 2.0);
    }
}

#[test]
fn test_the_first_two_sources_of_weak_are_wanted_under_the_setting() {
    let skill = |name: &str, text: &str| c(&name.to_uppercase(), name, "Skill", 1, text);
    let (weak, other, deck) = (skill("Sap", "Apply 2 Weak."), skill("Guard", "Gain 8 Block."), times(IRON_STRIKE(), 9));
    let (plain, plain_other) = (deck_fit(&weak, &deck, 2), deck_fit(&other, &deck, 2));
    let _k = learn::with_knobs(&[("weak_want", 1.0)]);
    approx(deck_fit(&weak, &deck, 2), plain + 1.0);
    approx(deck_fit(&other, &deck, 2), plain_other);
    let held = [deck, vec![skill("Hex", "Apply 1 Weak."), skill("Curse Word", "Apply 1 Weak.")]].concat();
    approx(deck_fit(&weak, &held, 2), deck_fit(&other, &held, 2)); // two held: no more than any card
}

#[test]
fn test_the_first_block_cards_beyond_the_defends_are_wanted_under_the_setting() {
    let guard = |i: i64| json!({"name": format!("Guard {i}"), "cost": 1, "description": "Gain 8 Block."}); // (as the draw pile lists a card)
    let guards = |n: i64| -> Vec<Value> { (0..n).map(guard).collect() };
    let offer = c("SHRUG_IT_OFF", "Shrug It Off", "Skill", 1, "Gain 8 Block. Draw 1 card.");
    let other = c("SAP", "Sap", "Skill", 1, "Draw 2 cards.");
    // The Defends are not Block cards the deck took, upgraded or not.
    let base = [times(IRON_STRIKE(), 5), times(IRON_DEFEND(), 4), vec![json!({"name": "Defend+", "cost": 1, "description": "Gain 8 Block."})]].concat();
    assert!(!base.iter().any(strategy::_blocks));
    let plain = deck_fit(&offer, &base, 1);
    let held: Vec<f64> = {
        let _k = learn::with_knobs(&[("block_want", 1.5)]);
        let held = [0, 1, 2, 3].iter().map(|n| deck_fit(&offer, &[base.clone(), guards(*n)].concat(), 1)).collect();
        approx(deck_fit(&other, &base, 1), deck_fit(&other, &[base.clone(), guards(1)].concat(), 1)); // (no other card moves)
                                                                                                      // A deck of 24 has room for one more.
        let big = [base.clone(), times(IRON_STRIKE(), 12), guards(2)].concat();
        approx(deck_fit(&offer, &big, 2) - deck_fit(&other, &big, 2), 1.5);
        // One that costs more than a turn's energy is not wanted for it.
        assert!(deck_fit(&c("BULWARK", "Bulwark", "Skill", 4, "Gain 30 Block."), &base, 1) < 0.0);
        held
    };
    approx(held[0], plain + 1.5);
    approx(held[1], held[0]); // the second as much as the first
    approx(held[2], plain + 0.75); // half for the third
    approx(held[3], plain); // and then a Block card is worth what it is rated
}

#[test]
fn test_the_lean_to_attacks_lets_go_once_the_deck_has_its_share_under_the_setting() {
    let hit = |i: i64| json!({"name": format!("Hit {i}"), "cost": 1, "description": "Deal 9 damage."}); // (as the draw pile lists a card: no id, no type)
    let with_hits = |base: &[Value], n: i64| -> Vec<Value> { base.iter().cloned().chain((0..n).map(hit)).collect() };
    let offer = c("NEW_HIT", "New Hit", "Attack", 1, "Deal 10 damage.");
    // Upgraded Strikes are not cards the deck took: they leave the room as it was.
    let base = [times(IRON_STRIKE(), 3), times(json!({"name": "Strike+", "cost": 1, "description": "Deal 9 damage."}), 2), times(IRON_DEFEND(), 9)].concat();
    assert_eq!(strategy::_hitters(&with_hits(&base, 2)), 2);
    let (always, capped): (Vec<f64>, Vec<f64>) = {
        let _k = learn::with_knobs(&[("punch", 1.8)]);
        let always = [3, 6].iter().map(|n| deck_fit(&offer, &with_hits(&base, *n), 2)).collect();
        let _k2 = learn::with_knobs(&[("attack_room", 3.0)]);
        (always, [3, 4, 5, 6].iter().map(|n| deck_fit(&offer, &with_hits(&base, *n), 2)).collect())
    };
    assert!(always[1] > 1.5); // (without the setting a deck of six such attacks still leans to a seventh)
    approx(capped[0], always[0]); // three held: the lean in full
    for (more, fewer) in capped.iter().zip(&capped[1..]) {
        assert!(more > fewer);
    }
    approx(capped[3], 0.0); // six held: an attack is worth what it is rated, no more
}

#[test]
fn test_a_card_is_worth_more_beside_the_cards_other_players_win_with_it() {
    let power = |name: &str| c(&name.to_uppercase().replace(' ', "_"), name, "Power", 1, "Whenever a card is Exhausted, draw 1 card.");
    let deck = [times(IRON_STRIKE(), 9), times(c("TRUE_GRIT", "True Grit", "Skill", 1, "Gain 7 Block. Exhaust a random card in your Hand."), 2)].concat();
    let beside_feel = [deck.clone(), vec![power("Feel No Pain")]].concat();
    let alone = deck_fit(&power("Dark Embrace"), &deck, 2);
    let beside = deck_fit(&power("Dark Embrace"), &beside_feel, 2);
    assert!(beside > alone + 1.0);
    // A card of no such group gains nothing from it.
    assert_eq!(deck_fit(&power("Barricade"), &beside_feel, 2), deck_fit(&power("Barricade"), &deck, 2));
}

#[test]
fn test_a_card_dearer_than_a_turns_energy_is_not_the_damage_a_deck_is_short_of() {
    let strike = c("STRIKE_NECROBINDER", "Strike", "Attack", 1, "Deal 6 damage.");
    let bury = c("BURY", "Bury", "Attack", 4, "Deal 52 damage.");
    let kick = c("KINGLY_KICK", "Kingly Kick", "Attack", 4, "Deal 27 damage. Whenever you draw this card, reduce its cost by 1.");
    let wisp = c("WISP", "Wisp", "Skill", 0, "Gain [necrobinder_energy_icon.png]. Exhaust.");
    let reave = with(strike.clone(), json!({"id": "REAVE", "name": "Reave", "description": "Deal 10 damage."}));
    let deck = [times(strike, 4), times(c("DEFEND_NECROBINDER", "Defend", "Skill", 1, "Gain 5 Block."), 4), vec![reave]].concat();
    assert!(deck_fit(&bury, &deck, 2) <= -3.0); // 13 damage an energy on paper, and never played
    assert!(strategy::deck_fit(&bury, &deck, Some(2), 4) > 0.0); // with a fourth energy it is what the deck wants
    assert!(deck_fit(&bury, &[deck.clone(), vec![wisp.clone(), wisp]].concat(), 2) > deck_fit(&bury, &deck, 2));
    assert!(deck_fit(&kick, &deck, 2) >= 0.0); // one that gets cheaper is not held against
}

#[test]
fn test_a_card_is_judged_against_the_characters_other_picks() {
    let mut stats = learn::CardStats::new(None);
    // Every pick "beat the usual" (the bot got better meanwhile); Slice only by a little.
    stats.cards.insert("The Silent".into(), IndexMap::from([("FOOTWORK".to_string(), [120.0, 1200.0]), ("SLICE".to_string(), [120.0, 240.0])]));
    stats.finals.insert("The Silent".into(), vec![20; 10]);
    assert!(stats.shift("The Silent", "Footwork", None) > 0.5);
    assert!(stats.shift("The Silent", "Slice", None) < -0.5);
}

// EndOfRun

#[test]
fn test_goes_through_the_summary_so_the_score_is_banked() {
    let mut mem = Memory::new();
    let over = |options: &[&str]| json!({"state_type": "game_over", "game_over": {"options": options}});
    assert_eq!(strategy::game_over(&over(&["continue", "force_main_menu"]), &mut mem), [act("menu_select", json!({"option": "continue"}))]);
    assert_eq!(strategy::game_over(&over(&["force_main_menu"]), &mut mem), []); // the score is still counting up
    assert_eq!(strategy::game_over(&over(&["main_menu", "force_main_menu"]), &mut mem), [act("menu_select", json!({"option": "main_menu"}))]);
    for _ in 0..strategy::OVER_PATIENCE {
        strategy::game_over(&over(&["force_main_menu"]), &mut mem);
    }
    assert_eq!(strategy::game_over(&over(&["force_main_menu"]), &mut mem), [act("menu_select", json!({"option": "force_main_menu"}))]);
    // An older mod only knows the one option.
    assert_eq!(strategy::game_over(&json!({"state_type": "game_over"}), &mut Memory::new()), [act("menu_select", json!({"option": "main_menu"}))]);
}

// Upgrades

#[test]
fn test_the_upgrade_that_adds_most_is_taken() {
    let strike = (card(0, "STRIKE_R", "Strike", "Attack", 1, "Deal 6 damage.", "AnyEnemy"), json!({"type": "Attack", "cost": 1, "description": "Deal 9 damage."}));
    let big = (card(1, "DEVASTATE", "Devastate", "Attack", 1, "Deal 35 damage.", "AnyEnemy"), json!({"type": "Attack", "cost": 1, "description": "Deal 47 damage."}));
    let cheap = (card(2, "X", "Body Slam", "Attack", 1, "Deal damage equal to your Block.", "AnyEnemy"), json!({"type": "Attack", "cost": 0, "description": "Deal damage equal to your Block."}));
    assert_eq!(upgrade_gain(&strike.0, &strike.1), 3.0);
    assert_eq!(upgrade_gain(&big.0, &big.1), 12.0);
    assert_eq!(upgrade_gain(&cheap.0, &cheap.1), 6.0); // a point of energy saved on every play
    let table = |x: &Value| -> Option<f64> {
        match x["id"].as_str() {
            Some("STRIKE_R") => Some(3.0),
            Some("DEVASTATE") => Some(12.0),
            Some("SHRUG_IT_OFF") => Some(3.0),
            _ => None,
        }
    };
    let shrug = card(3, "SHRUG_IT_OFF", "Shrug It Off", "Skill", 1, "Gain 8 Block. Draw 1 card.", "Self");
    let mut mem = Memory { upgrade_gain: Some(Rc::new(table)), ..Memory::new() };
    let state = json!({"state_type": "card_select", "run": {"act": 1, "floor": 6},
                       "card_select": {"screen_type": "upgrade", "prompt": "Choose a card to Upgrade.", "cards": [strike.0, shrug, big.0]}});
    let acts = strategy::card_select(&state, &mut mem);
    let first = acts.iter().find(|a| a.0 == "select_card").unwrap();
    assert_eq!(first.1["index"], 1); // Devastate, though Shrug It Off is the better-rated card
}

// Tuning

#[test]
fn test_settings_that_do_well_get_used_more() {
    // (Whatever is on trial just now: the sampler is what is tested, on a setting with two values.)
    {
        let d = tempfile::tempdir().unwrap();
        let _k = learn::with_knobs(&[]);
        let _c = learn::with_choices(&[("caution", &[0.75, 1.0])]);
        let path = d.path().join("tuning.json");
        let mut knobs = learn::Knobs::new(Some(path.clone()), Some(Random::new(1)));
        for _ in 0..300 {
            knobs.draw();
            knobs.record(Some(if learn::knob("caution") == 0.75 { 8.0 } else { -4.0 }));
            // bold runs get further
        }
        let used: Vec<f64> = (0..40).map(|n| learn::Knobs::new(Some(path.clone()), Some(Random::new(n))).draw()["caution"]).collect();
        assert!(used.iter().filter(|x| **x == 0.75).count() > 30);
    }
    assert_eq!(learn::knob("caution"), 1.0); // the defaults are back
}
