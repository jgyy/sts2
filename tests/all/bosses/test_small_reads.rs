//! Smaller rules the planner reads: sleepers, potions, Debris, Powers and relics, Void Form, stuns and shells, cards played
//! again, and Doom together with the attacks.

use serde_json::{json, Value};
use sts2bot::base::JsonExt;
use sts2bot::cards::parse;
use sts2bot::fight::combat::{self, Plan, SimulateArgs};

use super::{indexes, play_card, score, sorted};
use crate::fight::{aimed, combat_state, ctx, gain, pick, pick_plan, play_turn, potion, power, read_foes, worth};
use crate::support::fake_game::{card, with};
use crate::support::helpers::{enemy, DEFEND, STRIKE};

// SmallReads

#[test]
fn test_debilitate_doubles_vulnerable_for_the_cards_after_it() {
    let debilitate = card(0, "DEBILITATE", "Debilitate", "Attack", 1, "Deal 10 damage. Vulnerable and Weak are twice as effective against the enemy for the next 2 turns.", "AnyEnemy");
    let slam = card(1, "SLAM", "Slam", "Attack", 1, "Deal 13 damage.", "AnyEnemy");
    // 15 for the Debilitate (Vulnerable), then 26 and not 19 for the Slam: 41 on 40 HP.
    let mut plan = Plan::default();
    let state = combat_state!([debilitate, slam], [enemy!("A", 40, attack = 30, status = [power("VULNERABLE", 2)])], energy = 2, hp = 50);
    assert_eq!(combat::choose_card(&state, Some(&mut plan)), play_card(json!({"card_index": 0, "target": "A"})));
    assert_eq!(plan.lost, Some(0));
}

#[test]
fn test_energy_for_next_turn_is_worth_a_small_attack_now() {
    let invoke = card(0, "INVOKE", "Invoke+", "Skill", 1, "Next turn, Summon 3 and gain [necrobinder_energy_icon.png][necrobinder_energy_icon.png][necrobinder_energy_icon.png].", "Self");
    let drain = card(1, "DRAIN_POWER", "Drain Power", "Attack", 1, "Deal 7 damage.", "AnyEnemy");
    let queen = enemy!("QUEEN_0", 150, status = [power("VULNERABLE", 4)]); // she only buffs this turn
    assert_eq!(combat::choose_card(&combat_state!([invoke, drain], [queen], energy = 1, hp = 35, max_hp = 97, kind = "boss", round_no = 9), None), play_card(json!({"card_index": 0})));
}

#[test]
fn test_a_bolt_at_random_is_not_let_loose_next_to_a_crab_it_could_kill() {
    let rage = || json!([power("CRAB_RAGE", 1)]);
    let cool = card(0, "COOLHEADED", "Coolheaded", "Skill", 1, "Channel 1 Frost. Draw 1 card.", "Self");
    let strike = card(1, "ULTIMATE_STRIKE", "Ultimate Strike", "Attack", 1, "Deal 12 damage.", "AnyEnemy");
    let ball = card(2, "BALL_LIGHTNING", "Ball Lightning+", "Attack", 1, "Deal 9 damage. Channel 1 Lightning.", "AnyEnemy");
    let bolt = json!({"id": "LIGHTNING_ORB", "name": "Lightning", "passive_val": 3, "evoke_val": 8});
    let state = combat_state!(
        [cool, strike, ball],
        [enemy!("CRUSHER_0", 3, status = rage()), enemy!("ROCKET_0", 20, attack = 52, status = rage())],
        energy = 4,
        hp = 3,
        max_hp = 85,
        block = 7,
        kind = "boss",
        orbs = [bolt.clone(), bolt.clone(), bolt],
        orb_slots = 3
    );
    // Coolheaded first pushes a Lightning out at one of the two: on the Crusher it kills, and the Rocket takes 99 Block with its 52 still coming. The two attacks kill the Rocket first.
    let first = combat::choose_card(&state, None).unwrap();
    assert_eq!((first.1["card_index"].int(), first.1["target"].as_str()), (1, Some("ROCKET_0")));
}

#[test]
fn test_hits_on_all_enemies_stop_counting_once_one_crab_dies_of_them() {
    let rage = || json!([power("CRAB_RAGE", 1)]);
    let hand = [
        card(0, "EXTERMINATE", "Exterminate+", "Attack", 1, "Deal 10 damage to ALL enemies 4 times.", "AllEnemies"),
        card(1, "BEAT_INTO_SHAPE", "Beat into Shape", "Attack", 1, "Deal 11 damage.", "AnyEnemy"),
        card(2, "SOLAR_STRIKE", "Solar Strike", "Attack", 1, "Deal 15 damage.", "AnyEnemy"),
        card(3, "CRUSH_UNDER", "Crush Under", "Attack", 1, "Deal 14 damage.", "AnyEnemy"),
    ];
    // 15 on the Rocket and four rounds of 10 looks like both dead; the Rocket dies of the first round and the Crusher keeps 29 HP behind 99 Block. 15 + 14 + 11 on the Crusher kills what is about to hit us.
    let mut plan = Plan::default();
    let first = combat::choose_card(&combat_state!(hand, [enemy!("CRUSHER_0", 39, attack = 24, status = rage()), enemy!("ROCKET_0", 22, status = rage())], energy = 3, hp = 4, max_hp = 91, kind = "boss"), Some(&mut plan)).unwrap();
    assert_eq!(first.1["target"].as_str(), Some("CRUSHER_0"));
    assert_ne!(first.1["card_index"], 0);
    assert_eq!(plan.lost, Some(0));
}

// Asleep: The Lagavulin Matriarch sleeps for three turns unless she loses HP: those turns are for setting up.

/// `Asleep.state(turns, round_no=1)`.
fn asleep(turns: i64, round_no: i64) -> Value {
    let sleeper = json!({"entity_id": "LAGAVULIN_MATRIARCH_0", "hp": 222, "max_hp": 222, "block": 12, "status": [power("PLATING", 12), power("ASLEEP", turns)], "intents": [{"type": "Sleep", "label": ""}]});
    let inflame = card(1, "INFLAME", "Inflame", "Power", 1, "Gain 2 Strength.", "Self");
    combat_state!([STRIKE(0), inflame, DEFEND(2), STRIKE(3)], [sleeper], energy = 3, kind = "boss", round_no = round_no)
}

#[test]
fn test_she_is_left_asleep_while_the_powers_go_down() {
    let mut state = asleep(3, 1);
    assert_eq!(combat::choose_card(&state, None), play_card(json!({"card_index": 1})));
    state["player"]["hand"] = json!([STRIKE(0), DEFEND(1), STRIKE(2)]);
    assert_eq!(combat::choose_card(&state, None), None); // nothing that lasts: the turn ends with the energy unspent
}

#[test]
fn test_the_last_turn_of_her_sleep_is_for_hitting() {
    let mut state = asleep(1, 3);
    state["player"]["hand"] = json!([STRIKE(0), DEFEND(1), STRIKE(2)]);
    assert_eq!(pick(&state), 0);
    assert!(combat::choose_card(&asleep(3, 3), None).is_some()); // ... and so is round 3 if the count does not come down by itself
}

#[test]
fn test_nothing_is_thrown_at_a_sleeper() {
    let mut state = asleep(3, 1);
    state["player"]["potions"] = json!([potion(0, "Fire Potion", "Deal 20 damage to an enemy.", "AnyEnemy"), potion(1, "Flex Potion", "Gain 5 Strength this turn.", "Self")]);
    // (Nor drunk ourselves: Strength for this turn, with nothing to hit until she wakes, is poured out.)
    assert_eq!(combat::potion_actions(&state, Some(0), None), vec![]);
    let awake = with(asleep(1, 3), json!({"player": state["player"]}));
    assert_eq!(sorted(combat::potion_actions(&awake, Some(0), None).iter().map(|a| a.1["slot"].int()).collect()), [0, 1]);
}

// SlipperyPotions

#[test]
fn test_strength_is_not_drunk_while_every_hit_takes_one_hp() {
    let vantom = enemy!("VANTOM_0", 172, attack = 7, status = [power("SLIPPERY", 7)]);
    let mut state = combat_state!([STRIKE(0)], [vantom], kind = "boss", potions = [potion(0, "Flex Potion", "Gain 5 Strength this turn.", "Self"), potion(1, "Swift Potion", "Draw 3 cards.", "Self")]);
    assert_eq!(combat::potion_actions(&state, Some(0), None).iter().map(|a| a.1["slot"].int()).collect::<Vec<_>>(), [1]);
    state["battle"]["enemies"][0]["status"] = json!([]);
    assert_eq!(combat::potion_actions(&state, Some(0), None).iter().map(|a| a.1["slot"].int()).collect::<Vec<_>>(), [0, 1]);
}

// Debris: Crash Landing fills the hand with Debris (1 energy: Exhaust), which stays in the deck for the fight.

fn CRASH(i: i64) -> Value {
    card(i, "CRASH_LANDING", "Crash Landing", "Attack", 1, "Deal 21 damage to ALL enemies. Fill your Hand with Debris.", "AllEnemies")
}

/// `Debris.line(enemies, kind="boss", round_no=2)`.
fn line(enemies: Vec<Value>, kind: &str, round_no: i64) -> Vec<i64> {
    let mut s = combat_state!([STRIKE(0), CRASH(1), DEFEND(2), DEFEND(3), STRIKE(4)], enemies, energy = 3, hp = 70, max_hp = 75, kind = kind, round_no = round_no, draw_pile_count = 9, discard_pile_count = 5);
    indexes(&play_turn(&mut s, 3, false, None, None))
}

#[test]
fn test_it_is_read_as_filling_the_hand() {
    assert_eq!(parse(&CRASH(0)).debris, -1);
    assert_eq!(parse(&card(0, "COLLISION_COURSE", "Collision Course", "Attack", 0, "Deal 10 damage. Add a Debris into your Hand.", "AnyEnemy")).debris, 1);
}

#[test]
fn test_early_in_a_boss_fight_it_stays_in_the_hand() {
    // Six dead cards in a deck of nineteen, for eight more rounds: Regent bosses with Crash Landing in the deck were won 1 time in 6 (22 in 34 without).
    assert!(!line(vec![enemy!("LAGAVULIN_MATRIARCH_0", 200, attack = 14)], "boss", 2).contains(&1));
}

#[test]
fn test_it_finishes_a_fight_and_clears_a_room() {
    assert_eq!(line(vec![enemy!("LAGAVULIN_MATRIARCH_0", 20, attack = 14)], "boss", 2)[0], 1); // the kill: no later to pay for
    assert!(line(vec![enemy!("LAGAVULIN_MATRIARCH_0", 60, attack = 14)], "boss", 9).contains(&1)); // the fight is nearly done
    assert_eq!(line(vec![enemy!("A_0", 30, attack = 8), enemy!("B_0", 28, attack = 7), enemy!("C_0", 25, attack = 6)], "monster", 1)[0], 1);
}

#[test]
fn test_debris_is_cleared_with_energy_left_over() {
    let mut s = combat_state!([STRIKE(0), card(1, "DEBRIS", "Debris", "Status", 1, "Exhaust.", "None")], [enemy!("LAGAVULIN_MATRIARCH_0", 200)], energy = 2, kind = "boss");
    assert_eq!(indexes(&play_turn(&mut s, 3, false, None, None)), [0, 1]);
}

// PowersAndRelics

#[test]
fn test_the_rocks_attack_is_blocked_whole() {
    // Bowlbug (Rock): "If its attacks are fully blocked, it becomes Stunned." Three Defends stop its 15 and take its next turn away; two of them and an attack only save 10 HP.
    let big = card(0, "BLUDGEON", "Bludgeon", "Attack", 1, "Deal 16 damage.", "AnyEnemy");
    let rock = |status: Value| combat_state!([big.clone(), DEFEND(1), DEFEND(2), DEFEND(3)], [enemy!("BOWLBUG_ROCK_0", 60, attack = 15, status = status)], energy = 3, hp = 70, max_hp = 75);
    assert_eq!(sorted(indexes(&play_turn(&mut rock(json!([power("IMBALANCED", 1)])), 3, true, None, None))), [1, 2, 3]);
    assert_eq!(sorted(indexes(&play_turn(&mut rock(json!([])), 3, true, None, None))), [0, 1, 2]);
}

#[test]
fn test_each_gardener_is_hit_once_a_turn() {
    // "The first time it is hit each turn, it gains 6 Block": a second Strike on the same one does nothing.
    let foes = [enemy!("PHANTASMAL_GARDENER_0", 29, status = [power("SKITTISH", 6)]), enemy!("PHANTASMAL_GARDENER_1", 30, status = [power("SKITTISH", 6)])];
    let mut state = combat_state!([STRIKE(0), STRIKE(1)], foes, energy = 2);
    let first = combat::choose_card(&state, None).unwrap().1;
    let target = first["target"].s().to_string();
    let hit: usize = target[target.len() - 1..].parse().unwrap();
    state["battle"]["enemies"][hit]["hp"] = json!(23); // hit once: 6 HP gone, 6 Block up
    state["battle"]["enemies"][hit]["block"] = json!(6);
    state["player"]["hand"] = json!([STRIKE(1)]);
    state["player"]["energy"] = json!(1);
    assert_ne!(aimed(&state), Some(target));
}

fn segments(front: i64, middle: i64, back: i64) -> Value {
    let names = ["DECIMILLIPEDE_SEGMENT_FRONT_0", "DECIMILLIPEDE_SEGMENT_MIDDLE_0", "DECIMILLIPEDE_SEGMENT_BACK_0"];
    let foes: Vec<Value> = names.iter().zip([front, middle, back]).filter(|(_, hp)| *hp != 0).map(|(n, hp)| enemy!(n, hp, attack = 6, status = [power("REATTACH", 25)])).collect();
    combat_state!([STRIKE(0)], foes, energy = 1, kind = "elite")
}

#[test]
fn test_a_segment_is_not_killed_while_the_others_are_far_from_dead() {
    // "If other segments are still alive, revives in 2 turns with 25 HP": the Strike that would kill the middle one (7 HP) goes into the healthiest instead, until all three can die within two turns.
    assert_eq!(aimed(&segments(46, 7, 44)).as_deref(), Some("DECIMILLIPEDE_SEGMENT_FRONT_0"));
}

#[test]
fn test_the_segments_are_finished_once_the_rest_is_within_reach() {
    assert_eq!(aimed(&segments(20, 5, 18)).as_deref(), Some("DECIMILLIPEDE_SEGMENT_MIDDLE_0"));
    assert_eq!(aimed(&segments(0, 5, 0)).as_deref(), Some("DECIMILLIPEDE_SEGMENT_MIDDLE_0"));
    // the last one standing: the fight
}

#[test]
fn test_a_turn_costs_no_more_than_the_relic_allows() {
    // "You cannot lose more than 20 HP in a single turn": 5 Block in front of 40 saves nothing, the Strike counts.
    let mut state = combat_state!([STRIKE(0), DEFEND(1)], [enemy!("A", 60, attack = 40)], energy = 1, hp = 70);
    assert_eq!(pick(&state), 1);
    state["player"]["relics"] = json!([{"id": "BEATING_REMNANT", "description": "You cannot lose more than 20 HP in a single turn."}]);
    let mut plan = Plan::default();
    assert_eq!(pick_plan(&state, &mut plan), 0);
    assert_eq!(plan.lost, Some(20));
}

// VoidForm

fn FORM(i: i64) -> Value {
    card(i, "VOID_FORM", "Void Form", "Power", 3, "Ethereal. End your turn. The first 2 cards you play each turn are free to play.", "None")
}

#[test]
fn test_the_card_that_ends_the_turn_is_played_last() {
    // Played first, as Powers are, it ended round 1 of the Queen with two potions drunk and 62 damage in hand.
    let mut state = combat_state!([FORM(0), STRIKE(1), DEFEND(2)], [enemy!("QUEEN_0", 400, attack = 10)], energy = 5, kind = "boss");
    assert_ne!(pick(&state), 0);
    state["player"]["hand"] = json!([FORM(0)]);
    state["player"]["energy"] = json!(3);
    assert_eq!(pick(&state), 0);
}

#[test]
fn test_its_free_plays_go_to_the_dearest_cards() {
    // With free plays left the hand shows every cost as 0: the two free ones are the 3 and the 2, not two Strikes.
    let free = |c: Value| with(c, json!({"cost": "0"}));
    let blow = card(2, "KNOCKOUT_BLOW", "Knockout Blow", "Attack", 3, "Deal 30 damage.", "AnyEnemy");
    let blade = card(3, "SOVEREIGN_BLADE", "Sovereign Blade", "Attack", 2, "Deal 18 damage.", "AnyEnemy");
    let mut state =
        combat_state!([free(STRIKE(0)), free(STRIKE(1)), free(blow.clone()), free(blade)], [enemy!("A", 300)], energy = 2, kind = "boss", status = [power("VOID_FORM", 2)], _costs = json!({"Strike": 1, "Knockout Blow": 3, "Sovereign Blade": 2}));
    assert_eq!(combat::free_plays(&state), 2);
    assert!([2, 3].contains(&pick(&state)));
    // Once they are used up the costs show again, and nothing is free.
    state["_plays_this_turn"] = json!(2);
    state["player"]["hand"] = json!([STRIKE(0), STRIKE(1), blow]);
    assert_eq!(combat::free_plays(&state), 0);
    assert!([0, 1].contains(&pick(&state)));
    assert_eq!(combat::free_plays(&with(state, json!({"_plays_this_turn": 0}))), 0);
    // (a hand that shows a cost says so, whatever the bot has counted)
}

// StunsAndShells

/// (the original's default: attack 21.)
fn hopper(flutter: i64) -> Value {
    enemy!("THIEVING_HOPPER_0", 40, attack = 21, status = [power("ESCAPE_ARTIST", 3), power("SWIPE", 1), power("FLUTTER", flutter)])
}

#[test]
fn test_the_last_flutter_hit_stuns_it() {
    // "Deal attack damage 5 times to Stun it": two hits from that, the Strikes are this turn's Block and more.
    let turn = |flutter: i64| combat_state!([DEFEND(0), DEFEND(1), DEFEND(2), STRIKE(3), STRIKE(4)], [hopper(flutter)], energy = 3, hp = 50);
    let mut plan = Plan::default();
    assert!([3, 4].contains(&pick_plan(&turn(2), &mut plan)));
    assert_eq!(plan.lost, Some(0));
    combat::choose_card(&turn(5), Some(&mut plan)); // five hits away with two attacks in hand, the 21 has to be blocked as before
    assert!(plan.lost.unwrap() > 0);
}

#[test]
fn test_attacks_do_half_until_then_and_what_is_not_an_attack_does_not() {
    let mut foe = read_foes(&[hopper(2)]).remove(0);
    assert_eq!(combat::_hit(&mut foe, 10, 1, false, false), 5);
    assert_eq!(combat::_hit(&mut foe, 10, 1, false, true), 10); // (an orb, a Power's damage: not an Attack, and it does not count)
    assert_eq!((foe.flutter, foe.incoming), (1, 21));
    assert_eq!(combat::_hit(&mut foe, 10, 2, false, false), 5 + 10); // the hit that Stuns it is the last one halved
    assert_eq!((foe.flutter, foe.incoming, foe.damage_mult), (0, 0, 1.0));
}

#[test]
fn test_the_one_holding_our_card_is_worth_killing() {
    let foe = read_foes(&[hopper(5)]).remove(0);
    assert!(foe.thief);
    assert!(foe.worth() > 1.0);
}

#[test]
fn test_curl_up_is_block_after_the_first_hit() {
    let mut foe = read_foes(&[enemy!("LOUSE_PROGENITOR_0", 60, status = [power("CURL_UP", 14)])]).remove(0);
    assert_eq!(combat::_hit(&mut foe, 6, 2, false, false), 6); // the second Strike of the turn meets the 14 Block
    assert_eq!(foe.block, 8);
}

#[test]
fn test_the_terror_eel_is_stunned_as_its_hp_crosses_the_shriek() {
    // "The first time Terror Eel's HP reaches 70 or below, it becomes Stunned": the Strike is this turn's Block.
    let mut plan = Plan::default();
    let state = combat_state!([DEFEND(0), STRIKE(1)], [enemy!("TERROR_EEL_0", 75, attack = 22, status = [power("SHRIEK", 70)])], energy = 1, hp = 40, kind = "elite");
    assert_eq!(pick_plan(&state, &mut plan), 1);
    assert_eq!(plan.lost, Some(0));
}

#[test]
fn test_a_hardened_shell_lets_through_what_it_has_left_this_turn() {
    let colony = |left: i64| enemy!("SKULKING_COLONY_0", 60, attack = 14, status = [power("HARDENED_SHELL", left)]);
    let mut foe = read_foes(&[colony(8)]).remove(0);
    assert_eq!(combat::_hit(&mut foe, 6, 2, false, false), 8);
    assert_eq!(combat::_hit(&mut foe, 6, 1, false, false), 0);
    // With nothing left to take off it this turn, the energy goes to Block.
    assert_eq!(pick(&combat_state!([STRIKE(0), DEFEND(1)], [colony(0)], energy = 1, hp = 40, kind = "elite")), 1);
    assert_eq!(read_foes(&[enemy!("A", 60)])[0].shell, -1);
}

// PlayedAgain

fn BLADE(i: i64) -> Value {
    card(i, "SOVEREIGN_BLADE", "Sovereign Blade", "Attack", 1, "Retain. Deal 30 damage. Replay 1.", "AnyEnemy")
}

#[test]
fn test_replay_is_read_from_the_card_and_not_from_one_that_hands_it_out() {
    assert_eq!(parse(&BLADE(0)).replay, 1);
    let sage = card(0, "SWORD_SAGE", "Sword Sage", "Power", 2, "Sovereign Blade gains Replay 1.", "None");
    assert_eq!(parse(&with(sage, json!({"keywords": [{"name": "Replay", "description": "Plays this card an additional time."}]}))).replay, 0);
    assert_eq!(parse(&with(STRIKE(0), json!({"keywords": [{"name": "Replay", "description": "Plays this card an additional 2 times."}]}))).replay, 2);
}

#[test]
fn test_a_card_played_twice_is_two_of_the_three_sloth_allows() {
    // Against the Knowledge Demon the Blade took Sloth from 0 to 2, the plan's third card could not be played, and 41 HP went on 42.
    let foes = read_foes(&[enemy!("KNOWLEDGE_DEMON_0", 160, attack = 36)]);
    let (blade, strike, guard) = (parse(&BLADE(0)), parse(&STRIKE(1)), parse(&DEFEND(2)));
    let kw = ctx!(energy = 4, hp = 42, max_hp = 108, fight = "boss", card_limit = 3);
    assert!(combat::simulate(&[blade.clone(), strike.clone(), guard.clone()], &foes, &kw).is_none());
    assert!(combat::simulate(&[blade.clone(), guard.clone()], &foes, &kw).is_some());
    assert!(combat::simulate(&[strike, guard, blade.clone()], &foes, &kw).is_some()); // (as the third it still goes)
    assert!(gain(&[blade], &foes, &kw) > 60.0 * 1.5 - 1.0);
    // The count is the game's own, the number on the power.
    let state = combat_state!([BLADE(0), STRIKE(1), DEFEND(2)], [enemy!("KNOWLEDGE_DEMON_0", 160, attack = 36)], energy = 4, hp = 42, kind = "boss", status = [power("SLOTH", 2)]);
    assert_eq!(combat::cards_left_this_turn(&state), Some(1));
    assert_eq!(combat::cards_left_this_turn(&with(state, json!({"_plays_this_turn": 1}))), Some(1));
}

#[test]
fn test_the_last_card_sloth_allows_is_not_one_that_only_draws() {
    // Sweeping Gaze, Soul and Soul+ were played with five energy in hand, 10 damage dealt and 13 coming.
    let soul = |i: i64| card(i, "SOUL", "Soul", "Skill", 0, "Draw 2 cards. Exhaust.", "Self");
    let mut state = combat_state!([soul(0), soul(1), STRIKE(2)], [enemy!("KNOWLEDGE_DEMON_0", 190, attack = 13)], energy = 5, hp = 32, kind = "boss", status = [power("SLOTH", 2)]);
    assert_eq!(pick(&state), 2); // one play left: the Strike
    state["player"]["status"] = json!([power("SLOTH", 3)]);
    assert_eq!(combat::choose_card(&state, None), None);
    let (foes, kw, one, two) = (combat::read_enemies(&state), ctx!(energy = 5, hp = 32, fight = "boss"), parse(&soul(0)), parse(&soul(1)));
    let free = score(&[one.clone(), two.clone()], &foes, &kw) - score(std::slice::from_ref(&one), &foes, &kw);
    let limited = SimulateArgs { card_limit: Some(2), ..kw.clone() };
    let last = score(&[one.clone(), two], &foes, &limited) - score(&[one], &foes, &limited);
    assert!(free > last + 1.5); // the second Soul's cards can no longer be played
}

#[test]
fn test_under_echo_form_the_first_card_of_a_turn_is_the_one_worth_two() {
    let heavy = card(1, "BLUDGEON", "Bludgeon", "Attack", 2, "Deal 14 damage.", "AnyEnemy");
    let state = combat_state!([STRIKE(0), heavy], [enemy!("A", 300)], energy = 3, kind = "boss", status = [power("ECHO_FORM", 1)]);
    let mut plan = Plan::default();
    assert_eq!(pick_plan(&state, &mut plan), 1);
    let twice = plan.score.unwrap();
    combat::choose_card(&with(state, json!({"_plays_this_turn": 1})), Some(&mut plan));
    assert!(twice > plan.score.unwrap() + 14.0); // (the second card of the turn is played once)
}

// DoomAndAttacksTogether: Doom is health already gone: it and the attacks go on the same enemy, and not on one it has finished.

fn SCOURGE(i: i64) -> Value {
    card(i, "SCOURGE", "Scourge", "Skill", 1, "Apply 13 Doom. Draw 1 card.", "AnyEnemy")
}

/// (card name, target) of every card of the turn, the enemies taking what each card did (near enough for the next choice).
/// (the original's default: energy 3.)
fn plays(hand: Vec<Value>, foes: Vec<Value>, energy: i64) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut did = |state: &mut Value, c: &Value, params: &Value| -> bool {
        out.push((c["name"].s().to_string(), params["target"].as_str().map(str::to_string)));
        for e in state["battle"]["enemies"].as_array_mut().unwrap() {
            if e["entity_id"] == params["target"] && c["name"] == "Scourge" {
                e["status"] = json!([power("DOOM", 13 + e["status"].list().iter().map(|p| p["amount"].int()).sum::<i64>())]);
            } else if e["entity_id"] == params["target"] {
                e["hp"] = json!(e["hp"].int() - 6);
            }
        }
        false
    };
    play_turn(&mut combat_state!(hand, foes, energy = energy, hp = 49, max_hp = 66), 99, false, Some(&mut did), None);
    out
}

#[test]
fn test_scourge_and_the_strikes_go_on_one_nibbit() {
    // The Doom went on the Nibbit with 43 HP, the attacks on the one with 42.
    let foes = vec![enemy!("NIBBIT_0", 42, attack = 6), enemy!("NIBBIT_1", 43)];
    let targets: std::collections::BTreeSet<Option<String>> = plays(vec![SCOURGE(0), STRIKE(1), STRIKE(2)], foes, 3).into_iter().map(|(_name, t)| t).collect();
    assert_eq!(targets.len(), 1);
}

#[test]
fn test_an_enemy_doom_has_finished_is_left_alone() {
    // 21 HP under 26 Doom dies when its turn ends; two Strikes do not kill it sooner, and the other one is still to do.
    let foes = vec![enemy!("NIBBIT_0", 21, attack = 10, status = [power("DOOM", 26)]), enemy!("NIBBIT_1", 28, attack = 10)];
    let targets: std::collections::BTreeSet<Option<String>> = plays(vec![STRIKE(0), STRIKE(1)], foes, 2).into_iter().map(|(_name, t)| t).collect();
    assert_eq!(targets, std::collections::BTreeSet::from([Some("NIBBIT_1".to_string())]));
    // ... but an attack that kills it now stops its hit.
    let foes = vec![enemy!("NIBBIT_0", 6, attack = 10, status = [power("DOOM", 26)]), enemy!("NIBBIT_1", 28, attack = 10)];
    assert_eq!(plays(vec![STRIKE(0)], foes, 1), [("Strike".to_string(), Some("NIBBIT_0".to_string()))]);
}

#[test]
fn test_more_doom_goes_on_the_one_that_still_needs_it() {
    let foes = vec![enemy!("NIBBIT_0", 21, attack = 10, status = [power("DOOM", 26)]), enemy!("NIBBIT_1", 40, attack = 10)];
    assert_eq!(plays(vec![SCOURGE(0)], foes, 1), [("Scourge".to_string(), Some("NIBBIT_1".to_string()))]);
}
