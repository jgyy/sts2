//! Card selections and shops.

use super::*;

#[test]
fn test_the_card_made_free_for_the_fight_is_the_dearest() {
    let cards_ = [
        with(card(0, "ASTRAL_PULSE", "Astral Pulse+", "Attack", 0, "Deal 18 damage to ALL enemies.", "None"), json!({"rarity": "Rare"})),
        card(1, "BULWARK", "Bulwark+", "Skill", 2, "Gain 15 Block.", "None"),
        with(card(2, "STRIKE_R", "Strike", "Attack", 1, "Deal 6 damage.", "None"), json!({"rarity": "Basic"})),
    ];
    let acts = strategy::hand_select(&base("hand_select", json!({"hand_select": {"prompt": "Choose a card to make free.", "cards": cards_}})), &mut Memory::new());
    assert_eq!(acts[0], act("combat_select_card", json!({"card_index": 1})));
}

#[test]
fn test_removal_picks_curse_then_basics() {
    let cards_ = [
        with(card(0, "UPPERCUT", "Uppercut", "Attack", 2, "Deal 13 damage.", "None"), json!({"rarity": "Uncommon"})),
        with(card(1, "STRIKE_R", "Strike", "Attack", 1, "Deal 6 damage.", "None"), json!({"rarity": "Basic"})),
        card(2, "REGRET", "Regret", "Curse", 0, "Unplayable.", "None"),
    ];
    let acts = strategy::card_select(&base("card_select", json!({"card_select": {"screen_type": "select", "prompt": "Choose a card to Remove.", "cards": cards_}})), &mut Memory::new());
    assert_eq!(acts[..3].iter().map(|a| a.1["index"].clone()).collect::<Vec<_>>(), [json!(2), json!(1), json!(0)]);
}

#[test]
fn test_choose_a_card_is_offered_again_after_an_ignored_click() {
    let cards = [card(0, "DISINTEGRATION", "Disintegration", "Status", 0, "At the end of your turn, take 7 damage.", "None"), card(1, "SLOTH", "Sloth", "Status", 0, "You cannot play more than 3 cards each turn.", "None")];
    let s = base("card_select", json!({"card_select": {"screen_type": "choose", "prompt": "Choose a card.", "cards": cards}}));
    let mut mem = Memory::new();
    let first = strategy::card_select(&s, &mut mem);
    assert_eq!(first.iter().map(|a| a.0.as_str()).collect::<BTreeSet<_>>(), BTreeSet::from(["select_card"])); // never confirm_selection here
    mem.selected.extend([0, 1]); // both were clicked on earlier, identical screens
    assert_eq!(strategy::card_select(&s, &mut mem), first);
}

#[test]
fn test_grid_selection_starts_over_when_clicks_did_not_register() {
    let s = base("card_select", json!({"card_select": {"screen_type": "select", "prompt": "Choose 2 cards.", "cards": [STRIKE(0), DEFEND(1)]}}));
    let mut mem = Memory::new();
    strategy::card_select(&s, &mut mem);
    mem.selected.extend([0, 1]);
    assert!(strategy::card_select(&s, &mut mem).contains(&act("select_card", json!({"index": 0}))));
}

#[test]
fn test_stops_ticking_cards_once_enough_are_chosen() {
    let s = base("card_select", json!({"card_select": {"screen_type": "enchant", "prompt": "Choose 3 cards to Enchant.", "cards": (0..5).map(STRIKE).collect::<Vec<_>>()}}));
    let mut mem = Memory::new();
    for _ in 0..3 {
        let (action, params) = strategy::card_select(&s, &mut mem).remove(0);
        assert_eq!(action, "select_card");
        mem.selected.insert(params["index"].as_i64().unwrap());
    }
    assert_eq!(strategy::card_select(&s, &mut mem)[0], act("confirm_selection", json!({})));
}

#[test]
fn test_shop_buys_removal_and_relic_but_not_weak_cards() {
    let strike = with(item(0, "card", 50), json!({"card_id": "STRIKE_R", "card_type": "Attack", "card_cost": "1", "card_rarity": "Basic", "card_description": "Deal 6 damage."}));
    let mut shelf = vec![strike, item(1, "relic", 150), item(2, "card_removal", 75), with(item(3, "relic", 300), json!({"can_afford": false}))];
    let mut mem = Memory::new();
    let (acts, seen) = logging::capture(|| {
        let acts = strategy::shop(&shop(250, &shelf), &mut mem, "shop");
        strategy::shop(&shop(250, &shelf), &mut mem, "shop"); // (looked at again: the shelf is written down once)
        acts
    });
    assert_eq!(acts, [act("shop_purchase", json!({"index": 2})), act("shop_purchase", json!({"index": 1})), act("proceed", json!({}))]);
    // The log has the whole shelf: what each thing cost, what we made of it, and what we could not pay for.
    let lines: Vec<String> = seen.iter().filter(|r| r.logger == "sts2bot.strategy").map(|r| r.output()).filter(|m| m.contains("shop (gold 250, potions 0 of 3)")).collect();
    assert_eq!(lines.len(), 1);
    let line = &lines[0];
    assert!(line.contains("card_removal 75 [9.0]"), "{line}");
    assert!(line.contains("relic 300! [6.5]"), "{line}");
    assert!(regex::Regex::new(r"card \S* ?50 \[-?\d").unwrap().is_match(line), "{line}");
    // Ascension 6: the second removal costs 150, and the relic at the same price comes first.
    shelf[2]["price"] = json!(150);
    assert_eq!(strategy::shop(&shop(250, &shelf), &mut Memory::new(), "shop")[0], act("shop_purchase", json!({"index": 1})));
}

#[test]
fn test_early_in_a_run_good_cards_come_before_the_removal_under_the_setting() {
    let good = with(
        item(0, "card", 24),
        json!({"card_id": "SHRUG_IT_OFF", "card_name": "Shrug It Off", "card_type": "Skill", "card_cost": "1", "card_rarity": "Common",
                                                "card_description": "Gain 8 Block. Draw 1 card."}),
    );
    let mut state = shop(113, &[good, item(1, "card_removal", 100)]);
    let buys = |state: &Value| strategy::shop(state, &mut Memory::new(), "shop").remove(0);
    {
        let _v = strategy::with_deck_value_hook(|_| 7.7); // (a card the ratings think well of, as on the shelf seen)
        assert_eq!(buys(&state), act("shop_purchase", json!({"index": 1}))); // as it was: the removal first
        let _k = learn::with_knobs(&[("cards_first", 1.0)]);
        assert_eq!(buys(&state), act("shop_purchase", json!({"index": 0})));
        state["run"]["act"] = json!(3); // by act 3 a deck is thinned before it is fed
        assert_eq!(buys(&state), act("shop_purchase", json!({"index": 1})));
    }
    let _k = learn::with_knobs(&[("cards_first", 1.0)]);
    state["run"]["act"] = json!(1);
    let _v = strategy::with_deck_value_hook(|_| 5.0); // a middling card still waits for the removal
    assert_eq!(buys(&state), act("shop_purchase", json!({"index": 1})));
}

#[test]
fn test_the_fake_merchants_snecko_eye_is_left_on_the_shelf() {
    let fake = |i: i64, rid: &str, price: i64| with(item(i, "relic", price), json!({"relic_id": rid, "relic_name": rid}));
    let shelf = json!({"items": [fake(0, "FAKE_STRIKE_DUMMY", 43), fake(1, "FAKE_SNECKO_EYE", 57), fake(2, "FAKE_ANCHOR", 57)], "can_proceed": true});
    let mut state = base("fake_merchant", json!({"gold": 319, "fake_merchant": {"shop": shelf}}));
    // "Start each combat Confused" with nothing for it is never bought; the others go by what they do, not by price.
    assert_eq!(strategy::shop(&state, &mut Memory::new(), "fake_merchant"), [act("shop_purchase", json!({"index": 2})), act("shop_purchase", json!({"index": 0})), act("proceed", json!({}))]);
    // The gold is the same gold a real Merchant takes: short of plenty, only the ones that do something are bought.
    state["player"]["gold"] = json!(180);
    assert_eq!(strategy::shop(&state, &mut Memory::new(), "fake_merchant"), [act("shop_purchase", json!({"index": 2})), act("proceed", json!({}))]);
}

#[test]
fn test_with_lords_parasol_the_shelf_empties_itself_and_nothing_is_bought() {
    // The relic buys everything in turn; a purchase of ours in the middle crashed the game three times.
    let mut state = shop(250, &[item(0, "relic", 150), with(item(1, "relic", 150), json!({"is_stocked": false}))]);
    state["player"]["relics"] = json!([{"id": "LORDS_PARASOL", "description": "When you encounter the Merchant, immediately obtain EVERYTHING he sells."}]);
    let mut mem = Memory::new();
    assert_eq!(strategy::shop(&state, &mut mem, "shop"), []); // it is still at it: wait
    state["shop"]["items"][0]["is_stocked"] = json!(false);
    assert_eq!(strategy::shop(&state, &mut mem, "shop"), [act("proceed", json!({}))]);
    // Something it cannot take (a potion with the belt full) does not keep us there for ever.
    state["shop"]["items"][0]["is_stocked"] = json!(true);
    let looks: Vec<Vec<Action>> = (0..9).map(|_| strategy::shop(&state, &mut mem, "shop")).collect();
    assert_eq!(looks[8], [act("proceed", json!({}))]);
    assert!(looks.iter().all(|a| a.is_empty() || *a == [act("proceed", json!({}))]));
}

#[test]
fn test_a_shop_before_the_boss_fills_the_potion_belt() {
    let mut state = shop(100, &[item(0, "potion", 60), item(1, "relic", 250)]);
    let buys = |state: &Value| strategy::shop(state, &mut Memory::new(), "shop").remove(0);
    state["player"]["max_potion_slots"] = json!(3);
    // Mid-act the last gold is kept; two rooms from the boss it is not, and the potion comes first.
    assert_eq!(buys(&state), act("shop_purchase", json!({"index": 1})));
    state["run"]["floor"] = json!(31);
    assert_eq!(buys(&state), act("shop_purchase", json!({"index": 0})));
    // ... before a card removal too, until the belt holds two.
    let removal = item(2, "card_removal", 100);
    state["shop"]["items"].as_array_mut().unwrap().push(removal);
    assert_eq!(buys(&state), act("shop_purchase", json!({"index": 0})));
    state["player"]["potions"] = json!([{}, {}]);
    assert_eq!(buys(&state), act("shop_purchase", json!({"index": 2})));
    state["shop"]["items"].as_array_mut().unwrap().pop();
    state["player"]["potions"] = json!([{}, {}, {}]);
    assert_eq!(buys(&state), act("shop_purchase", json!({"index": 1})));
}

#[test]
fn test_a_full_belt_gives_up_its_least_potion_for_a_better_one() {
    let belt = [json!({"slot": 0, "name": "Strength Potion", "description": "Gain 2 Strength."}), json!({"slot": 1, "name": "Swift Potion", "description": "Draw 3 cards."})];
    let offer = |name: &str, text: &str| json!({"index": 1, "type": "potion", "potion_name": name, "potion_description": text});
    let mut state = base("rewards", json!({"rewards": {"items": [{"index": 0, "type": "gold"}, offer("Fire Potion", "Deal 20 damage.")]}}));
    state["player"]["potions"] = json!(belt);
    state["player"]["max_potion_slots"] = json!(2);
    let mut mem = Memory::new();
    assert_eq!(strategy::rewards(&state, &mut mem), [act("discard_potion", json!({"slot": 1})), act("claim_reward", json!({"index": 0})), act("proceed", json!({}))]);
    mem.potion_swaps.insert((Some(1), Some(5)), 2); // (the game said yes twice and the belt is still full: no third time)
    assert_eq!(strategy::rewards(&state, &mut mem), [act("claim_reward", json!({"index": 0})), act("proceed", json!({}))]);
    // One no better than what is held is left lying, as before.
    state["rewards"]["items"][1] = offer("Gambler's Brew", "Discard any number of cards, then draw that many.");
    assert_eq!(strategy::rewards(&state, &mut Memory::new()), [act("claim_reward", json!({"index": 0})), act("proceed", json!({}))]);
    // ... and with Sozu nothing is poured away for a potion that cannot be taken.
    state["rewards"]["items"][1] = offer("Fire Potion", "Deal 20 damage.");
    state["player"]["potions"] = json!(belt[1..]);
    state["player"]["relics"] = json!([{"id": "SOZU", "description": "You can no longer obtain Potions."}]);
    assert_eq!(strategy::rewards(&state, &mut Memory::new()), [act("claim_reward", json!({"index": 0})), act("proceed", json!({}))]);
}

#[test]
fn test_no_potion_is_bought_with_a_relic_that_forbids_them() {
    let mut state = shop(100, &[item(0, "potion", 60)]);
    state["run"]["floor"] = json!(31);
    state["player"]["relics"] = json!([{"id": "SOZU", "description": "Gain energy at the start of each turn. You can no longer obtain Potions."}]);
    assert_eq!(strategy::shop(&state, &mut Memory::new(), "shop"), [act("proceed", json!({}))]);
}
