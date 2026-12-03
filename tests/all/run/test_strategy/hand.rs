//! The Knowledge Demon's offers (Afflictions) and selections from the hand mid-fight.

use super::*;

// Afflictions

/// as the game sends it: no enemies on this screen (the original's defaults: turns None, status ().)
fn offer(hp: i64, turns: Value, status: Value) -> i64 {
    let waste = card(0, "WASTE_AWAY", "Waste Away", "Status", 0, "Gain 1 less [energy_icon.png] per turn.", "None");
    let burn = card(1, "DISINTEGRATION", "Disintegration", "Status", 0, "At the end of your turn, take 8 damage.", "None");
    let state = json!({"state_type": "card_select", "run": {"act": 2, "floor": 33}, "player": {"hp": hp, "max_hp": 80, "status": status},
                       "card_select": {"screen_type": "choose", "prompt": "Choose a card.", "cards": [waste, burn]}, "_turns": turns});
    first_index(&strategy::card_select(&state, &mut Memory::new()))
}

#[test]
fn test_damage_is_taken_over_lost_energy() {
    assert_eq!(offer(60, json!(null), json!([])), 1);
    assert_eq!(offer(30, json!(null), json!([])), 1); // an energy a turn costs as much, and for longer
    assert_eq!(offer(16, json!(null), json!([])), 0); // two burns from dead: keep the HP
}

#[test]
fn test_an_energy_that_was_not_being_spent_is_the_one_given_up() {
    // A Necrobinder on 5 to 7 energy under Sloth, three cards a turn and 1 to 5 energy over every turn, took 8 damage a turn on
    // 21 HP rather than lose an energy it had no card for.
    let spent: Vec<Value> = [vec![json!([4, 0])], vec![json!([3, 0]); 8]].concat();
    let then = |more: Value| json!([&spent[..5], &more.as_array().unwrap()[..]].concat());
    assert_eq!(offer(60, json!(spent), json!([])), 1);
    assert_eq!(offer(60, then(json!([[3, 4], [3, 1], [3, 5], [3, 4]])), json!([])), 0);
    assert_eq!(offer(60, then(json!([[3, 0], [3, 1], [3, 0], [3, 2]])), json!([])), 0); // (two turns in four is enough)
    assert_eq!(offer(60, then(json!([[3, 0], [3, 0], [3, 0], [3, 2]])), json!([])), 1);
    // ... and a second burn on top of the first is 15 a turn: the energy goes instead.
    assert_eq!(offer(60, json!(spent), json!([{"id": "DISINTEGRATION_POWER", "amount": 7}])), 0);
}

fn sloth(hp: i64, turns: Value) -> i64 {
    let burn = card(0, "DISINTEGRATION", "Disintegration", "Status", 0, "At the end of your turn, take 7 damage.", "None");
    let sloth = card(1, "SLOTH", "Sloth", "Status", 0, "You cannot play more than 3 cards each turn.", "None");
    let state = json!({"state_type": "card_select", "run": {"act": 2, "floor": 33}, "player": {"hp": hp, "max_hp": 90}, "_turns": turns,
                       "card_select": {"screen_type": "choose", "prompt": "Choose a card.", "cards": [burn, sloth]}});
    first_index(&strategy::card_select(&state, &mut Memory::new()))
}

#[test]
fn test_three_cards_a_turn_is_dear_for_a_deck_that_plays_six() {
    // The same Necrobinder had played 4, 6, 6 and 8 cards a turn; under Sloth it dealt 19 a round for 40.
    assert_eq!(sloth(48, json!([[2, 2], [4, 0], [6, 0], [6, 0], [8, 0]])), 0);
    assert_eq!(sloth(80, json!([[4, 0], [3, 0], [4, 0], [3, 0], [2, 1]])), 1); // three energy, four cards: Sloth costs little
    assert_eq!(sloth(80, json!([[4, 0], [3, 0], [9, 0], [3, 0], [2, 1]])), 1); // (one long turn is not a deck)
    assert_eq!(sloth(30, json!([[2, 2], [4, 0], [6, 0], [6, 0], [8, 0]])), 1); // no HP for six turns of 7
    assert_eq!(sloth(80, json!([])), 1); // (a bot started in the middle of the fight knows nothing: as before)
}

/// (see afflictions.SLOTH_MARGIN; turn one is left out)
#[test]
fn test_the_burn_is_the_cheaper_price_only_past_two_cards_a_turn_lost() {
    assert_eq!(sloth(80, json!([[2, 2], [6, 0], [4, 0], [5, 0], [3, 0]])), 1); // 3, 1, 2, 0: 1.5 a turn
    assert_eq!(sloth(80, json!([[2, 2], [6, 0], [7, 0], [3, 0], [4, 0]])), 1); // 3, 3, 0, 1: 1.75 a turn
    assert_eq!(sloth(80, json!([[2, 2], [6, 0], [5, 0], [5, 0], [5, 0]])), 0); // 3, 2, 2, 2: 2.25 a turn
}

// HandSelections

#[test]
fn test_a_sly_card_is_the_one_discarded() {
    let flick = with(
        card(1, "FLICK_FLACK", "Flick-Flack", "Attack", 1, "Deal 7 damage to ALL enemies.", "AllEnemies"),
        json!({"keywords": [{"name": "Sly", "description": "If this card is discarded from your Hand before the end of your turn, play it for free."}]}),
    );
    let mut state = json!({"state_type": "hand_select", "hand_select": {"prompt": "Choose a card to Discard.", "can_confirm": false, "cards": [STRIKE(0), flick, DEFEND(2)]},
                           "player": {"energy": 1}});
    assert_eq!(picks(&state)[0], 1);
    state["hand_select"]["prompt"] = json!("Choose a card to Exhaust.");
    assert_ne!(picks(&state)[0], 1);
}

/// the selection screen leaves these two out
fn bare(mut hand: Vec<Value>) -> Vec<Value> {
    for x in &mut hand {
        x.as_object_mut().unwrap().shift_remove("target_type");
        x.as_object_mut().unwrap().shift_remove("can_play");
    }
    hand
}

/// A Silent on 9 HP, the Insatiable on 59 with 36 Poison and Serpent Form up: two Strikes and any third card kill it.
fn insatiable(prompt: &str) -> Value {
    let hand = bare(vec![card(0, "FRANTIC_ESCAPE", "Frantic Escape", "Status", 3, "Move 1 space away from the Sandpit.", "Self"), STRIKE(1), STRIKE(2), card(3, "SNAKEBITE", "Snakebite", "Skill", 2, "Retain. Apply 7 Poison.", "AnyEnemy"), DEFEND(4)]);
    let boss = json!({"entity_id": "THE_INSATIABLE_0", "hp": 59, "max_hp": 321, "block": 0, "intents": [{"type": "Attack", "label": "12x2"}],
                      "status": [{"id": "POISON_POWER", "amount": 36}, {"id": "SANDPIT_POWER", "amount": 3}]});
    json!({"state_type": "hand_select", "_fight": "boss", "hand_select": {"prompt": prompt, "can_confirm": false, "cards": hand},
           "battle": {"round": 9, "turn": "player", "is_play_phase": true, "enemies": [boss]},
           "player": {"hp": 9, "max_hp": 79, "block": 0, "energy": 3, "hand": [], "status": [{"id": "SERPENT_FORM_POWER", "amount": 4}]},
           "run": {"act": 2, "floor": 33}})
}

#[test]
fn test_the_discard_is_a_card_the_turn_does_not_need() {
    // By rating alone a Strike went: without it the 24 damage that leaves the boss to its Poison is not there.
    let discards = picks(&insatiable("Choose a card to Discard."));
    assert!(![1, 2].contains(&discards[0]));
    assert_eq!(*discards.last().unwrap(), 0); // and never the way out of the Sandpit
}

#[test]
fn test_a_card_is_not_exhausted_when_that_loses_the_kill() {
    assert!(![1, 2].contains(&picks(&insatiable("Choose a card to Exhaust."))[0]));
}

/// The Insatiable on 59 HP, the bot on 7 before 12x2: three attacks and the Bone Shards make 60 once the Mittens' Strength is in.
#[test]
fn test_an_escape_is_exhausted_when_every_other_card_is_the_kill() {
    let hand = bare(vec![
        card(0, "FRANTIC_ESCAPE", "Frantic Escape", "Status", 2, "Get farther away. Increase Sandpit by 1. Increase the cost of this card by 1.", "Self"),
        card(1, "DEBILITATE", "Debilitate", "Attack", 1, "Deal 19 damage. Vulnerable and Weak are twice as effective against the enemy for the next 2 turns.", "AnyEnemy"),
        card(2, "VEILPIERCER", "Veilpiercer", "Attack", 1, "Deal 19 damage.", "AnyEnemy"),
        card(3, "BONE_SHARDS", "Bone Shards", "Attack", 1, "If Osty is alive, he deals 9 damage to ALL enemies and you gain 9 Block. Osty dies.", "AllEnemies"),
        card(4, "STRIKE_NECROBINDER", "Strike", "Attack", 1, "Deal 10 damage.", "AnyEnemy"),
    ]);
    let boss = json!({"entity_id": "THE_INSATIABLE_0", "hp": 59, "max_hp": 321, "block": 0, "intents": [{"type": "Attack", "label": "12x2"}], "status": [{"id": "SANDPIT_POWER", "amount": 2}]});
    let mittens = json!({"id": "TOASTY_MITTENS", "description": "At the start of your turn, Exhaust 1 card from your Hand and gain 1 Strength."});
    let mut state = json!({"state_type": "hand_select", "_fight": "boss", "hand_select": {"prompt": "Choose a card to Exhaust.", "can_confirm": false, "cards": hand},
                           "battle": {"round": 10, "turn": "player", "is_play_phase": true, "enemies": [boss]}, "run": {"act": 2, "floor": 33},
                           "player": {"hp": 7, "max_hp": 66, "block": 0, "energy": 5, "hand": [], "pets": [{"name": "Osty", "hp": 2, "alive": true}], "relics": [mittens]}});
    assert_eq!(picks(&state)[0], 0); // 20 + 20 + 9 + 11 = 60: the Escape is the card nothing is lost with
                                     // With the boss out of reach the Escape is kept as before, and the lowest-rated card goes.
    state["battle"]["enemies"][0]["hp"] = json!(200);
    assert_ne!(picks(&state)[0], 0);
}

/// An "any number" or "up to" selection, Confirm lit from the start: the actions the bot sends, in order.
/// (the original's defaults: fight "monster", energy 1, selected 0, relics ().)
fn optional(prompt: &str, hand: Vec<Value>, fight: &str, energy: i64, selected: i64, relics: &[&str]) -> Vec<Action> {
    let mut state = combat_state!(hand.clone(), [enemy!("A_0", 60, attack = 12)], energy = energy, hp = 60, max_hp = 80, kind = "hand_select");
    state["_fight"] = json!(fight);
    state["player"]["relics"] = json!(relics.iter().map(|r| json!({"id": r, "name": r})).collect::<Vec<_>>());
    state["hand_select"] = json!({"prompt": prompt, "can_confirm": true, "cards": hand});
    if selected != 0 {
        state["hand_select"]["selected_cards"] = json!((0..selected).map(|i| json!({"index": i})).collect::<Vec<_>>());
    }
    handpick::_answers_clear();
    strategy::hand_select(&state, &mut Memory::new())
}

/// `self.optional(prompt, hand)` with the defaults.
fn optional_(prompt: &str, hand: Vec<Value>) -> Vec<Action> {
    optional(prompt, hand, "monster", 1, 0, &[])
}

fn BANE(i: i64) -> Value {
    with(card(i, "ASCENDERS_BANE", "Ascender's Bane", "Curse", 0, "Unplayable. Ethereal.", "None"), json!({"can_play": false}))
}
fn WOUND(i: i64) -> Value {
    with(card(i, "WOUND", "Wound", "Status", 0, "Unplayable.", "None"), json!({"can_play": false}))
}
fn BURN(i: i64) -> Value {
    with(card(i, "BURN", "Burn", "Status", 0, "Unplayable. At the end of your turn, if this is in your Hand, take 2 damage.", "None"), json!({"can_play": false}))
}
fn BASH(i: i64) -> Value {
    card(i, "BASH", "Bash", "Attack", 2, "Deal 8 damage. Apply 2 Vulnerable.", "AnyEnemy")
}

fn select(i: i64) -> Action {
    act("combat_select_card", json!({"card_index": i}))
}

fn confirm() -> Action {
    act("combat_confirm_selection", json!({}))
}

#[test]
fn test_an_optional_exhaust_takes_the_junk_before_it_confirms() {
    // 2026-11-26: Purity, Ashwater, Gambler's Brew and the Gambling Chip were all confirmed with nothing chosen.
    let ash = "Choose any number of cards to Exhaust.";
    let acts = optional_(ash, vec![STRIKE(0), BANE(1), WOUND(2), DEFEND(3)]);
    assert_eq!(acts[0], select(2)); // the Wound first: the Bane goes by itself at the end of the turn
    assert_eq!(optional_(ash, vec![STRIKE(0), BANE(1), DEFEND(2)])[0], select(1));
    // No junk left in a hallway fight: confirmed, the Strike kept.
    assert_eq!(optional_(ash, vec![STRIKE(0), DEFEND(1)])[0], confirm());
    // Purity's "up to 3" once three are chosen.
    assert_eq!(optional("Choose up to 3 cards to Exhaust.", vec![WOUND(0), STRIKE(1)], "monster", 1, 3, &[])[0], confirm());
}

#[test]
fn test_in_a_boss_fight_a_strike_the_turn_does_not_play_is_exhausted() {
    let purity = "Choose up to 3 cards to Exhaust.";
    let acts = optional(purity, vec![STRIKE(0), DEFEND(1), STRIKE(2), BASH(3)], "boss", 1, 0, &[]);
    assert_eq!(acts[0].0, "combat_select_card");
    assert!([0, 2].contains(&acts[0].1["card_index"].as_i64().unwrap())); // one energy plays one card: the other Strike is spare
                                                                          // A lone Strike that the turn's one energy goes to is kept.
    assert_eq!(optional(purity, vec![STRIKE(0), BASH(1)], "boss", 1, 0, &[])[0], confirm());
}

#[test]
fn test_a_replace_trades_what_the_turn_will_not_play_for_new_cards() {
    let brew = "Choose any number of cards to replace.";
    let hand = vec![BANE(0), STRIKE(1), BURN(2), BASH(3), DEFEND(4)];
    assert_eq!(optional_(brew, hand)[0], select(2)); // the Burn
    let rest = vec![BANE(0), STRIKE(1), BASH(2), DEFEND(3)];
    let acts = optional_(brew, rest.clone());
    assert_eq!(acts[0], select(1)); // one energy goes to the Defend: the Strike is a free draw instead
    assert!(!acts.contains(&select(0))); // (never the Bane: replaced, it would come back)
    let acts = optional_(brew, vec![BANE(0), BASH(1), DEFEND(2)]);
    assert_eq!(acts[0], select(1)); // ... and then Bash, which needs 2
    assert_eq!(optional_(brew, vec![BANE(0), DEFEND(1)])[0], confirm()); // the Defend is the turn
                                                                         // Under Runic Pyramid an unplayed card is next turn's: only junk goes.
    assert_eq!(optional(brew, rest, "monster", 1, 0, &["RUNIC_PYRAMID"])[0], confirm());
}

#[test]
fn test_out_of_a_fight_the_rating_decides_as_before() {
    let mut state = insatiable("Choose a card to Discard.");
    state["battle"]["enemies"] = json!([]);
    assert!(handpick::turn_costs(&state, state["hand_select"]["cards"].as_array().unwrap(), 1e-9).is_none());
}

#[test]
fn test_the_card_put_back_on_the_deck_is_one_it_would_not_play() {
    let comet = with(card(0, "COMET", "Comet", "Attack", 3, "Deal 33 damage.", "AnyEnemy"), json!({"rarity": "Rare"}));
    let pulse = card(1, "ASTRAL_PULSE", "Astral Pulse", "Attack", 0, "Deal 8 damage to ALL enemies twice.", "AllEnemies");
    let wound = card(3, "WOUND", "Wound", "Status", 0, "Unplayable.", "None");
    let mut state = json!({"state_type": "hand_select", "player": {"energy": 1},
                           "hand_select": {"prompt": "Choose a card to put on top of your Draw Pile.", "can_confirm": false, "cards": [comet, pulse, DEFEND(2), wound]}});
    assert_eq!(picks(&state)[0], 0); // 3 energy it does not have: Comet waits a turn, at no cost
                                     // With energy for everything, the dead card goes back before a card it would play.
    state["player"]["energy"] = json!(4);
    assert_eq!(picks(&state)[0], 3);
    // Energy for one card of two: the weaker one is the one left over.
    state["player"]["energy"] = json!(1);
    state["hand_select"]["cards"] = json!([STRIKE(0), card(1, "POMMEL_STRIKE", "Pommel Strike", "Attack", 1, "Deal 9 damage. Draw 1 card.", "AnyEnemy")]);
    assert_eq!(picks(&state)[0], 0);
}

/// Ten cards in hand, six of them copies, in a fight the plan can be made for, and nothing planned yet.
fn big_hand() -> Value {
    let hand = vec![
        STRIKE(0),
        STRIKE(1),
        STRIKE(2),
        DEFEND(3),
        DEFEND(4),
        DEFEND(5),
        DEFEND(6),
        DEFEND(7),
        card(8, "BASH", "Bash", "Attack", 2, "Deal 8 damage. Apply 2 Vulnerable.", "AnyEnemy"),
        card(9, "SHRUG", "Shrug It Off", "Skill", 1, "Gain 8 Block. Draw 1 card.", "Self"),
    ];
    let mut state = combat_state!(hand.clone(), [enemy!("A_0", 60, attack = 12), enemy!("B_1", 40, attack = 9)], energy = 3, hp = 60, max_hp = 80, kind = "hand_select");
    state["hand_select"] = json!({"prompt": "Choose a card to Discard.", "can_confirm": false, "cards": hand});
    handpick::_answers_clear();
    state
}

fn cards_of(state: &Value) -> &[Value] {
    state["hand_select"]["cards"].as_array().unwrap()
}

/// `mock.patch.object(combat, "choose_card", wraps=combat.choose_card)`: the guard and the call count.
fn spy() -> (combat::ChooseCardGuard, Rc<Cell<usize>>) {
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    let guard = combat::with_choose_card_hook(move |state, plan| {
        seen.set(seen.get() + 1);
        combat::_choose_card(state, plan)
    });
    (guard, count)
}

#[test]
fn test_a_confirmation_does_not_wait_for_the_plan() {
    // The plan per card took about two seconds with ten in hand, and the confirmation is first to go out anyway.
    let mut state = big_hand();
    state["hand_select"]["can_confirm"] = json!(true);
    let acts = {
        let _planned = combat::with_choose_card_hook(|_, _| panic!("planned"));
        strategy::hand_select(&state, &mut Memory::new())
    };
    assert_eq!(acts[0], confirm());
    assert!(acts.iter().any(|a| a.0 == "combat_select_card")); // (the fall-back stays, by rating)
}

#[test]
fn test_each_kind_of_card_is_planned_once() {
    let state = big_hand();
    let (costs, calls) = {
        let (_guard, count) = spy();
        (handpick::turn_costs(&state, cards_of(&state), -1e9).unwrap(), count.get())
        // (never stopping early)
    };
    assert_eq!(calls, 5); // the whole hand, then Strike, Defend, Bash, Shrug It Off: not ten
    assert!([0, 1, 2].iter().all(|i| costs[i] == costs[&0])); // (copies cost the same)
    assert!([3, 4, 5, 6, 7].iter().all(|i| costs[i] == costs[&3]));
}

#[test]
fn test_planning_stops_at_a_card_the_turn_does_not_miss() {
    let state = big_hand();
    let (costs, calls) = {
        let (_guard, count) = spy();
        (handpick::turn_costs(&state, cards_of(&state), 1e-9).unwrap(), count.get())
    };
    assert_eq!(calls, 2); // the whole hand and the hand without the first card: nothing lost
    assert_eq!(costs[&0], 0.0);
    assert_eq!(costs[&9], handpick::UNPLANNED); // (the rest keep their order, after it)
}

#[test]
fn test_a_card_that_weighs_on_the_hand_is_always_planned_for() {
    let mut state = big_hand();
    state["hand_select"]["cards"].as_array_mut().unwrap().push(card(10, "BURN", "Burn", "Status", 0, "Unplayable. At the end of your turn, take 2 damage.", "None"));
    let costs = handpick::turn_costs(&state, cards_of(&state), 1e-9).unwrap();
    assert_ne!(costs[&10], handpick::UNPLANNED); // (a Status card may be a burn: it is never skipped over)
}

#[test]
fn test_the_same_selection_is_not_planned_again() {
    let mut state = big_hand();
    let first = handpick::turn_costs(&state, cards_of(&state), 1e-9);
    let (again, after_click) = {
        let _planned = combat::with_choose_card_hook(|_, _| panic!("planned again"));
        let again = handpick::turn_costs(&state, cards_of(&state), 1e-9);
        state["hand_select"]["selected"] = json!([{"index": 3}]); // (a click made on the screen changes nothing the plan reads)
        (again, handpick::turn_costs(&state, cards_of(&state), 1e-9))
    };
    assert_eq!(first, again);
    assert_eq!(first, after_click);
    state["battle"]["enemies"][0]["hp"] = json!(5); // (another fight is another question)
    let (_guard, count) = spy();
    handpick::turn_costs(&state, cards_of(&state), 1e-9);
    assert!(count.get() > 0);
}
