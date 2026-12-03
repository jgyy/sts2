//! The card reward bar, and the crowd's numbers as a second opinion on a card (crowd.rs).

use super::*;

// RewardBar

#[test]
fn test_acts_two_and_three_grow_the_bar_half_as_fast() {
    // Growth from a 12-card deck to a 26-card one: 3 in act 1, 1.5 in acts 2 and 3.
    approx(strategy::reward_bar(26, Some(1)) - strategy::reward_bar(12, Some(1)), 3.0);
    approx(strategy::reward_bar(26, Some(2)) - strategy::reward_bar(12, Some(2)), 1.5);
    approx(strategy::reward_bar(26, Some(3)) - strategy::reward_bar(12, Some(3)), 1.5);
    approx(strategy::reward_bar(22, Some(1)) - strategy::reward_bar(22, Some(2)), 1.0);
}

#[test]
fn test_small_decks_have_the_same_bar_in_every_act() {
    assert_eq!(strategy::reward_bar(10, Some(1)), strategy::reward_bar(10, Some(3)));
    assert_eq!(strategy::reward_bar(10, None), strategy::reward_bar(10, Some(1)));
}

// Crowd: other players' runs as a second opinion on a card (crowd.rs).

fn SOW() -> Value {
    card(0, "SOW", "Sow", "Attack", 1, "Retain. Deal 8 damage to ALL enemies.", "AllEnemies")
}
fn DEFY() -> Value {
    card(1, "DEFY", "Defy", "Skill", 1, "Gain 6 Block. Apply 1 Weak.", "AnyEnemy")
}

#[test]
fn test_every_card_in_the_tables_gets_a_rating() {
    assert_eq!(crowd::RATING.len(), 5 * 80 + 33);
    assert!(crowd::RATING.values().all(|v| (1.5..=8.0).contains(v)));
    assert!(crowd::rating("AFTERIMAGE").unwrap() > crowd::rating("DAGGER_SPRAY").unwrap() + 3.0);
    // A card known by its name only is spelt differently from its id.
    assert_eq!(crowd::rating("TIME_S_UP"), crowd::rating("TIMES_UP"));
    assert!(crowd::rating("STRIKE_NECROBINDER").is_none());
}

#[test]
fn test_the_crowd_moves_a_rating_only_as_far_as_the_setting_says() {
    let ours = {
        let _k = learn::with_knobs(&[("crowd", 0.0)]);
        let ours = deck_value(&SOW());
        assert!(ours > deck_value(&DEFY())); // our own table: the attack first
        assert_eq!(deck_value(&with(SOW(), json!({"is_upgraded": true}))), ours + 0.7);
        ours
    };
    let _k = learn::with_knobs(&[("crowd", 0.6)]);
    assert!(deck_value(&SOW()) < deck_value(&DEFY())); // a quarter of the runs with Sow were won
    assert!(deck_value(&SOW()) < ours);
    // A card our table does not list is read from its text, and that is mixed the same way.
    let demesne = with(card(2, "DEMESNE", "Demesne", "Power", 3, "Ethereal. At the start of your turn, gain [necrobinder_energy_icon.png] and draw 1 additional card.", "None"), json!({"rarity": "Rare"}));
    assert!(deck_value(&demesne) > 5.0);
    // ... but not for a card that is only good in hands that can do what the bot cannot.
    let stoke = with(card(3, "STOKE", "Stoke", "Skill", 1, "Exhaust your Hand. Add 1 random card into your Hand for each card Exhausted.", "None"), json!({"rarity": "Rare"}));
    assert_eq!(deck_value(&stoke), 2.0);
}

#[test]
fn test_a_relic_can_limit_the_cards_played_in_a_turn() {
    let mut state = combat_state!((0..3).map(STRIKE).collect::<Vec<_>>(), [enemy!("JAW_WORM_0", 40)]);
    assert!(combat::cards_left_this_turn(&state).is_none());
    state["player"]["relics"] = json!([{"id": "VELVET_CHOKER", "description": "Gain [ironclad_energy_icon.png] at the start of each turn. You cannot play more than 6 cards per turn."}]);
    assert_eq!(combat::cards_left_this_turn(&with(state.clone(), json!({"_plays_this_turn": 4}))), Some(2));
    assert!(combat::choose_card(&with(state.clone(), json!({"_plays_this_turn": 6})), None).is_none());
    assert!(combat::choose_card(&with(state, json!({"_plays_this_turn": 5})), None).is_some());
}

#[test]
fn test_snecko_eye_is_bought_like_any_relic() {
    let state = json!({"state_type": "shop", "run": {"act": 1, "floor": 5}, "player": {"hp": 80, "max_hp": 80, "gold": 250, "potions": []},
                       "shop": {"items": [with(item(0, "relic", 150), json!({"relic_id": "SNECKO_EYE"}))], "can_proceed": true}});
    assert_eq!(strategy::shop(&state, &mut Memory::new(), "shop")[0], act("shop_purchase", json!({"index": 0})));
}

#[test]
fn test_the_burning_elite_is_kept_in_reach_while_healthy() {
    // Five hallway fights lead to the key, a rest and two chests the other way: on paper the first road dies (the values said
    // so from full HP in live runs too).
    let mut nodes: Vec<Value> = (1..6).map(|row| node(0, row, "Monster", &[(0, row + 1)])).collect();
    nodes.extend([node(0, 6, "EmeraldElite", &[]), node(1, 1, "RestSite", &[(1, 2)]), node(1, 2, "Treasure", &[(1, 3)]), node(1, 3, "Treasure", &[])]);
    let opts = [opt(0, 0, 1, "Monster"), opt(1, 1, 1, "RestSite")];
    let way = |hp: i64| first(&strategy::map_screen(&base("map", json!({"hp": hp, "max_hp": 80, "act": 2, "map": {"next_options": opts, "nodes": nodes}})), &mut Memory::new())).clone();
    assert_eq!((way(80), way(36)), (json!({"index": 0}), json!({"index": 1}))); // (under EMERALD_HOLD the values decide)
                                                                                // The burning elite next and a rest site the other way: from EMERALD_GO it is the elite (a run on 68% rested, met no other,
                                                                                // and won the act 3 boss without the key).
    let mut near: Vec<Value> = (2..6).map(|row| node(0, row, "Monster", &[(0, row + 1)])).collect();
    near.extend([node(0, 1, "EmeraldElite", &[(0, 2)]), node(1, 1, "RestSite", &[(1, 2)]), node(1, 2, "Treasure", &[(1, 3)]), node(1, 3, "Treasure", &[])]);
    let offers = [opt(0, 0, 1, "EmeraldElite"), opt(1, 1, 1, "RestSite")];
    let next = |hp: i64| first(&strategy::map_screen(&base("map", json!({"hp": hp, "max_hp": 80, "act": 1, "map": {"next_options": offers, "nodes": near}})), &mut Memory::new())).clone();
    assert_eq!((next(54), next(44)), (json!({"index": 0}), json!({"index": 1})));
    assert_eq!(
        {
            let _was = strategy::EMERALD_GO.set(0.8);
            next(54)
        },
        json!({"index": 1})
    ); // (where the values had it)
    let _off = strategy::EMERALD_HOLD.set(0.0);
    assert_eq!(way(80), json!({"index": 1}));
}

#[test]
fn test_for_the_key_a_rest_comes_before_the_burning_elite_and_recall_before_a_needless_rest() {
    let rest = |hp: i64, child: &str| {
        let mut mem = Memory::new();
        mem.map_nodes = [((0, 1), node(0, 1, "RestSite", &[(0, 2)])), ((0, 2), node(0, 2, child, &[]))].into_iter().collect();
        mem.map_at = Some((0, 1));
        let state = base("rest_site", json!({"hp": hp, "max_hp": 80, "act": 2, "rest_site": {"options": [{"index": 0, "id": "rest"}, {"index": 1, "id": "smith"}, {"index": 2, "id": "recall"}]}}));
        first(&strategy::rest_site(&state, &mut mem)).clone()
    };
    assert_eq!(rest(68, "EmeraldElite"), json!({"index": 0})); // 85%: heal for the elite
    assert_eq!(rest(68, "Monster"), json!({"index": 2})); // else the Ruby Key
}
