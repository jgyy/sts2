//! Things the first sessions against the real game got wrong.

use super::*;

// LiveGameLessons
// Things the first sessions against the real game got wrong.

#[test]
fn test_card_text_is_read_as_the_game_means_it() {
    // Energy is written as icons; what a card does later is not done now; Weak and Vulnerable can come together.
    for (c, fields, expected) in [
        (card(0, "OFFERING", "Offering", "Skill", 0, &format!("Lose 6 HP. Gain {ICON}{ICON}. Draw 3 cards. Exhaust."), "None"), vec!["energy_gain", "draw", "hp_loss"], json!([2, 3, 6])),
        (card(0, "JUGGERNAUT", "Juggernaut", "Power", 2, "Whenever you gain Block, deal 6 damage to a random enemy.", "None"), vec!["damage"], json!([0])),
        (card(0, "FLAME_BARRIER", "Flame Barrier", "Skill", 2, "Gain 12 Block. Whenever you are attacked this turn, deal 4 damage back.", "None"), vec!["block", "damage"], json!([12, 0])),
        (card(0, "THE_BOMB", "The Bomb", "Skill", 2, "At the end of 3 turns, deal 40 damage to ALL enemies.", "None"), vec!["damage"], json!([0])),
        (card(0, "SHOCKWAVE", "Shockwave", "Skill", 2, "Apply 3 Weak and Vulnerable to ALL enemies. Exhaust.", "None"), vec!["weak", "vulnerable", "aoe"], json!([3, 3, true])),
    ] {
        let info = serde_json::to_value(parse(&c)).unwrap();
        assert_eq!(Value::Array(fields.iter().map(|f| info[*f].clone()).collect()), expected, "{}", c["name"]);
    }
}

#[test]
fn test_strength_this_turn_adds_to_later_attacks() {
    let setup = card(0, "SETUP_STRIKE", "Setup Strike", "Attack", 1, "Deal 7 damage. Gain 3 Strength this turn.", "AnyEnemy");
    let foes = combat::read_enemies(&combat_state!([], [enemy!("A", 100)]));
    let ctx = || SimulateArgs { energy: 3, stars: 0, hp: 80, max_hp: 80, block: 0, ..Default::default() };
    let with_setup = combat::simulate(&[parse(&setup), parse(&STRIKE(1)), parse(&STRIKE(2))], &foes, ctx()).unwrap().score;
    let plain = combat::simulate(&[parse(&STRIKE(0)), parse(&STRIKE(1)), parse(&STRIKE(2))], &foes, ctx()).unwrap().score;
    assert!(((with_setup - plain) - (1 + 3 + 3) as f64).abs() < 5e-8);
}

#[test]
fn test_demon_form_is_played_early_in_a_boss_fight() {
    let demon = card(0, "DEMON_FORM", "Demon Form", "Power", 3, "At the start of your turn, gain 3 Strength.", "None");
    let state = combat_state!([demon, STRIKE(1), STRIKE(2), STRIKE(3)], [enemy!("BOSS", 250)], kind = "boss");
    assert_eq!(combat::choose_card(&state, None), Some(act("play_card", json!({"card_index": 0}))));
}

#[test]
fn test_sapping_strength_counts_as_defence() {
    let shackles = card(0, "DARK_SHACKLES", "Dark Shackles", "Skill", 0, "Enemy loses 9 Strength this turn. Exhaust.", "AnyEnemy");
    let mut foe = enemy!("A", 100);
    foe["intents"] = json!([{"type": "Attack", "label": "10x3"}]);
    assert_eq!(combat::choose_card(&combat_state!([shackles], [foe], energy = 0, hp = 20), None), Some(act("play_card", json!({"card_index": 0, "target": "A"}))));
}

#[test]
fn test_never_trades_max_hp_away() {
    let best = |options: &[(&str, &str)]| -> Value {
        let opts: Vec<Value> = options.iter().enumerate().map(|(i, (t, d))| json!({"index": i, "title": t, "description": d})).collect();
        let state = json!({"state_type": "event", "event": {"options": opts}, "player": {"hp": 70, "max_hp": 80}});
        strategy::event(&state, &mut Memory::new())[0].1["index"].clone()
    };
    assert_eq!(best(&[("Lose Everything", "???"), ("Give Up", "Stop reading the text and leave.")]), 1);
    assert_eq!(best(&[("Continue", "Lose 24 Max HP. Upgrade 2 random cards."), ("Give Up", "Leave.")]), 1);
    assert_eq!(best(&[("Decipher", "Lose 3 Max HP. Upgrade a random card."), ("Give Up", "Leave.")]), 0);
}

#[test]
fn test_an_event_that_keeps_costing_hp_is_left_after_a_few_bites() {
    // Slippery Bridge: "Hold On" costs 3, 4, 5, ... HP each time. Priced one bite at a time it always looked cheaper than
    // losing a card, and one run lost 42 HP there.
    let (mut mem, mut hp, mut picks) = (Memory::new(), 71, Vec::new());
    for loss in [3, 4, 5] {
        let opts = json!([{"index": 0, "title": "Overcome", "description": "Shining Strike is removed from your Deck."},
                          {"index": 1, "title": "Hold On", "description": format!("Lose {loss} HP. The card in the above option is randomized.")}]);
        let state = json!({"state_type": "event", "event": {"event_id": "SLIPPERY_BRIDGE", "options": opts}, "player": {"hp": hp, "max_hp": 75}});
        picks.push(strategy::event(&state, &mut mem)[0].1["index"].int());
        if *picks.last().unwrap() == 1 {
            hp -= loss;
        }
    }
    assert_eq!(picks, vec![1, 1, 0]);
}

#[test]
fn test_bridge_event_gives_up_a_starter_card_not_a_good_one() {
    let hold = event_value("Hold On", "Lose 5 HP. The card in the above option is randomized.");
    assert!(event_value("Overcome", "Defend is removed from your Deck.") > hold);
    assert!(event_value("Overcome", "Demon Form+ is removed from your Deck.") < hold);
}

#[test]
fn test_one_good_potion_beats_three_foul_ones() {
    assert!(event_value("Ransack", "Procure 1 random Uncommon Potion.") > event_value("Grab Potions", "Procure 3 Foul Potions."));
}

#[test]
fn test_the_lantern_key_is_given_back_for_gold() {
    assert!(event_value("Return the Key", "Gain 100 Gold.") > event_value("Keep the Key", "Fight to obtain the Key."));
}

#[test]
fn test_an_event_never_doubles_the_deck_or_hands_out_a_curse_as_a_relic() {
    // Reflections: "Receive Bad Luck" was scored as a relic and "Duplicate your Deck" went unpenalised; one run doubled its deck to 71.
    let shatter = event_value_at("Shatter", "Duplicate your Deck. Receive Bad Luck.", 69, 105);
    let mirror = event_value_at("Touch a Mirror", "Downgrade 2 random cards. Upgrade 4 random cards.", 69, 105);
    assert!(shatter < 0.0);
    assert!(mirror > shatter);
    assert!(event_value_at("Obtain the Spoils Map", "A relic.", 69, 105) > 3.0);
    // a real relic by name still counts
}

#[test]
fn test_a_curse_costs_what_it_does_and_a_relic_is_worth_what_it_gives() {
    // Clumsy is one dead draw a fight: a relic is worth it (refused 45 times in 45 for 6 HP and 52 Gold).
    assert!(event_value("That", "Add Clumsy to your Deck. Obtain a random Relic.") > event_value("This", "Lose 6 HP. Gain 52 Gold."));
    assert!(event_value("Resist", "Remove 2 cards from your Deck. Add Normality to your Deck.") < 0.0);
    // Royal Poison takes 4 HP at the start of every combat: not for a heal we hardly need, only for our life.
    let tea = |hp: i64| event_value_at("Enjoy Your Tea", "Obtain Royal Poison. Heal to full HP.", hp, 80);
    let fight = |hp: i64| event_value_at("Pick a Fight", "Lose 11 HP. Obtain a random Relic.", hp, 80);
    assert!(tea(70) < fight(70));
    assert!(tea(12) > fight(12));
    // The Sword of Stone needs five elites killed, and the bot meets about one a run.
    assert!(event_value_at("Grab the Sword", "Obtain the Sword of Stone.", 80, 80) < event_value_at("Dive into the Water", "Gain 115 Gold. Lose 7 HP.", 80, 80));
    // The Punch Off fight (two constructs that took 16, 37 and 44 HP, one a death) costs its HP: a relic with an Injury (Nab)
    // is taken instead, even at 60 of 80.
    assert!(event_value("I Can Take Them", "Fight them for Greater Rewards.") < event_value("Nab", "Add Injury to your Deck. Obtain a random Relic."));
}

#[test]
fn test_a_heal_gold_and_max_hp_are_worth_their_amounts() {
    let value = |text: &str, hp: i64| event_value_at("", text, hp, 80);
    assert!(value("Heal 21 HP.", 50) > value("Heal 21 HP.", 75));
    assert!((value("Heal to full HP.", 80) - value("Leave.", 60)).abs() < 5e-8);
    assert!(value("Gain 311 Gold.", 60) > value("Gain 62 Gold.", 60) + 2.0);
    assert!(value("Heal 10 HP.", 53) > value("Gain 2 Max HP. Take 3 damage.", 53));
    assert!(value("Gain 10 Max HP.", 60) > value("Gain 2 Max HP.", 60));
}

#[test]
fn test_picks_the_mildest_boss_affliction() {
    let cards_ = json!([
        card(0, "DISINTEGRATION", "Disintegration", "Status", 0, "At the end of your turn, take 6 damage.", "None"),
        card(1, "SLOTH", "Sloth", "Status", 0, "You cannot play more than 3 cards each turn.", "None"),
        card(2, "WASTE_AWAY", "Waste Away", "Status", 0, "Gain 1 less energy per turn.", "None")
    ]);
    let state = json!({"state_type": "card_select", "card_select": {"screen_type": "choose", "prompt": "Choose a card.", "cards": cards_}});
    assert_eq!(strategy::card_select(&state, &mut Memory::new())[0], act("select_card", json!({"index": 1})));
}

fn odd_card() -> Value {
    with(card(0, "NEW_THING", "New Thing", "Skill", 1, "Do something the bot has never seen.", "None"), json!({"rarity": "Rare"}))
}

#[test]
fn test_unreadable_cards_are_not_taken_for_their_rarity() {
    let state = json!({"state_type": "card_reward", "run": {"act": 2}, "card_reward": {"cards": [odd_card()], "can_skip": true}});
    assert_eq!(strategy::card_reward(&state, &mut Memory::new())[0].0, "skip_card_reward");
}

#[test]
fn test_a_card_offered_in_a_fight_is_always_taken_and_is_no_pick() {
    // (2026-11-25: an Attack Potion on round 1 of Donu and Deca, its three cards skipped as a reward below the bar.)
    let odd = odd_card();
    let state = json!({"state_type": "card_reward", "run": {"act": 2}, "card_reward": {"cards": [odd], "can_skip": true, "in_combat": true}});
    assert_eq!(strategy::card_reward(&state, &mut Memory::new())[0], act("select_card_reward", json!({"card_index": 0})));
    let mut bot = make_bot(FakeGame::default().shared());
    let mut shown = state.clone();
    shown["card_reward"]["cards"] = json!([with(odd, json!({"index": 0}))]);
    bot._after_success(&shown, "select_card_reward", &json!({"card_index": 0}));
    assert_eq!((bot.mem.deck.clone(), bot.mem.picks.clone()), (vec![], vec![]));
}

#[test]
fn test_a_burrowed_enemy_is_dug_out_instead_of_blocked_forever() {
    let burrowed = json!([{"id": "BURROWED_POWER", "amount": 1}]);
    let hand = [DEFEND(0), DEFEND(1), DEFEND(2), card(3, "BASH", "Bash", "Attack", 2, "Deal 11 damage. Apply 2 Vulnerable.", "AnyEnemy")];
    let mut state = combat_state!(hand.clone(), [enemy!("T", 62, attack = 24, block = 20, status = burrowed.clone())], hp = 57);
    state["battle"]["round"] = json!(25);
    assert_eq!(combat::choose_card(&state, None), Some(act("play_card", json!({"card_index": 3, "target": "T"}))));
    // Breaking the last of its Block stuns it, so that comes before blocking.
    let state = combat_state!(hand, [enemy!("T", 62, attack = 24, block = 9, status = burrowed)], hp = 57);
    assert_eq!(combat::choose_card(&state, None), Some(act("play_card", json!({"card_index": 3, "target": "T"}))));
}

#[test]
fn test_escapes_the_sandpit_before_it_closes() {
    let escape = card(0, "FRANTIC_ESCAPE", "Frantic Escape", "Status", 1, "Get farther away. Increase Sandpit by 1. Increase the cost of this card by 1.", "None");
    let boss = enemy!("INS", 200, attack = 20, status = json!([{"id": "SANDPIT_POWER", "amount": 1}]));
    assert_eq!(combat::choose_card(&combat_state!([escape, DEFEND(1), DEFEND(2), DEFEND(3)], [boss], kind = "boss"), None), Some(act("play_card", json!({"card_index": 0}))));
}

#[test]
fn test_kills_the_minion_that_does_all_the_damage() {
    let minion = enemy!("TORCH", 199, attack = 28, status = json!([{"id": "MINION_POWER", "amount": 1}]));
    let state = combat_state!([STRIKE(0)], [minion, enemy!("QUEEN", 400)], kind = "boss", energy = 1);
    assert_eq!(combat::choose_card(&state, None), Some(act("play_card", json!({"card_index": 0, "target": "TORCH"}))));
    // Small fry beside a leader that fights for itself are still ignored.
    let weak = enemy!("FOLLOWER", 59, attack = 5, status = json!([{"id": "MINION_POWER", "amount": 1}]));
    let state = combat_state!([STRIKE(0)], [weak, enemy!("PRIEST", 190, attack = 8)], kind = "boss", energy = 1);
    assert_eq!(combat::choose_card(&state, None).unwrap().1["target"], "PRIEST");
}

/// Surrounded: the enemy behind us hits 50% harder; aiming a card at it turns us round.
#[test]
fn test_turns_to_face_the_enemy_about_to_hit_hard() {
    let crusher = enemy!("CRUSHER", 200, attack = 6, status = json!([{"id": "BACK_ATTACK_LEFT_POWER", "amount": 1}]));
    let rocket = enemy!("ROCKET", 150, attack = 27, status = json!([{"id": "BACK_ATTACK_RIGHT_POWER", "amount": 1}]));
    let mut state = combat_state!([STRIKE(0)], [crusher, rocket], kind = "boss", energy = 1, hp = 40);
    state["player"]["status"] = json!([{"id": "SURROUNDED_POWER", "amount": 1}]);
    state["_facing"] = json!("CRUSHER"); // so Rocket's 27 is its attack from behind
    assert_eq!(combat::choose_card(&state, None), Some(act("play_card", json!({"card_index": 0, "target": "ROCKET"}))));
    assert_eq!(combat::read_enemies(&state).iter().map(|e| (e.entity_id.to_string(), e.behind)).collect::<Vec<_>>(), vec![("CRUSHER".to_string(), false), ("ROCKET".to_string(), true)]);
}

#[test]
fn test_hard_to_kill_caps_each_hit() {
    let big = card(0, "BLUDGEON", "Bludgeon", "Attack", 3, "Deal 32 damage.", "AnyEnemy");
    let twin = card(1, "TWIN_STRIKE", "Twin Strike", "Attack", 1, "Deal 5 damage twice.", "AnyEnemy");
    let state = combat_state!([big, twin, STRIKE(2), STRIKE(3)], [enemy!("EXO", 28, status = json!([{"id": "HARD_TO_KILL_POWER", "amount": 9}]))]);
    assert_ne!(combat::choose_card(&state, None).unwrap().1["card_index"], 0);
}

#[test]
fn test_block_potion_waits_for_a_big_hit() {
    let potion = json!({"slot": 0, "id": "BLOCK_POTION", "name": "Block Potion", "description": "Gain 12 Block.", "target_type": "Self"});
    let calm = combat_state!([STRIKE(0)], [enemy!("BOSS", 300)], kind = "boss", potions = [&potion]);
    assert!(!combat::actions(&calm).iter().any(|(a, _)| a == "use_potion"));
    let storm = combat_state!([STRIKE(0)], [enemy!("BOSS", 300, attack = 30)], kind = "boss", potions = [potion]);
    assert_eq!(combat::actions(&storm)[0], act("use_potion", json!({"slot": 0})));
}

#[test]
fn test_only_one_bound_card_is_planned_per_turn() {
    let bound = json!({"keywords": [{"name": "Bound", "description": "Only 1 Bound card can be played each turn."}]});
    let hand = [
        with(card(0, "DEFEND_R", "Defend", "Skill", 1, "Gain 5 Block.", "Self"), bound.clone()),
        with(card(1, "DEFEND_R", "Defend", "Skill", 1, "Gain 5 Block.", "Self"), bound.clone()),
        with(card(2, "IMPERVIOUS", "Impervious", "Skill", 2, "Gain 30 Block. Exhaust.", "Self"), bound),
    ];
    // Without the rule the plan would be Defend + Impervious; the first Defend played would then lock Impervious out and the hit would land.
    assert_eq!(combat::choose_card(&combat_state!(hand, [enemy!("A", 200, attack = 30)], hp = 40), None), Some(act("play_card", json!({"card_index": 2}))));
}

#[test]
fn test_two_cards_together_kill_the_reviving_attacker() {
    let ghost = enemy!("PARAFRIGHT", 21, attack = 16, status = json!([{"id": "ILLUSION_POWER", "amount": 1}, {"id": "MINION_POWER", "amount": 1}]));
    let bash = card(0, "BASH", "Bash", "Attack", 2, "Deal 8 damage. Apply 2 Vulnerable.", "AnyEnemy");
    let twin = card(1, "TWIN_STRIKE", "Twin Strike+", "Attack", 1, "Deal 7 damage twice.", "AnyEnemy");
    let (action, params) = combat::choose_card(&combat_state!([bash, twin, DEFEND(2)], [ghost, enemy!("OBSCURA", 101, attack = 10)], hp = 18), None).unwrap();
    assert_eq!((action.as_str(), &params["target"]), ("play_card", &json!("PARAFRIGHT")));
}

#[test]
fn test_a_win_is_read_from_the_games_own_counter() {
    let game = Wins::new(4, 0);
    let mut bot = quiet_bot(game.clone(), None);
    bot._refresh_ascensions(); // run start: remembers the counter
    let over = json!({"state_type": "game_over", "run": {"act": 3, "floor": 48}, "player": {"hp": 0, "max_hp": 80}});
    game.borrow_mut().wins = 5;
    let ((), logs) = assert_logs("sts2bot", Level::Info, || bot._record_run(&over, false));
    assert!(logs[0].contains("win"));
    assert_eq!(bot.wins, 1);
    let ((), logs) = assert_logs("sts2bot", Level::Info, || bot._record_run(&with(over.clone(), json!({"player": {"hp": 12, "max_hp": 80}})), false)); // counter unchanged: a loss
    assert!(logs[0].contains("loss"));
}

#[test]
fn test_a_win_the_game_has_not_written_down_yet_is_waited_for() {
    let mut bot = quiet_bot(Wins::new(2, 5), None);
    bot._refresh_ascensions();
    let ((), logs) = assert_logs("sts2bot", Level::Info, || bot._record_run(&json!({"state_type": "game_over", "run": {"act": 3, "floor": 48}, "player": {"hp": 3, "max_hp": 83}}), false));
    assert!(logs.last().unwrap().contains("win"));
    assert_eq!(bot.wins, 1);
}

#[test]
fn test_a_death_straight_out_of_a_fight_is_not_waited_on() {
    // Every act 3 death waited 4 s for a win that could not come (4.1 s from the last play; wins take 1-2 s).
    let (game, slept) = (Wins::new(2, 0), Rc::new(RefCell::new(Vec::<f64>::new())));
    let noting = || -> Option<Box<dyn Fn(f64)>> {
        let slept = slept.clone();
        Some(Box::new(move |s| slept.borrow_mut().push(s)))
    };
    let mut bot = quiet_bot(game.clone(), noting());
    bot._refresh_ascensions();
    let over = json!({"state_type": "game_over", "run": {"act": 3, "floor": 48}, "player": {"hp": 0, "max_hp": 80}});
    bot._note_state(&json!({"state_type": "boss", "run": {"act": 3, "floor": 48}, "player": {"hp": 4, "max_hp": 80}, "battle": {"round": 9, "enemies": []}}));
    let ((), logs) = assert_logs("sts2bot", Level::Info, || bot._note_state(&over));
    assert!(logs.iter().any(|line| line.contains("run 1 over: loss")), "{logs:?}");
    assert_eq!(*slept.borrow(), Vec::<f64>::new()); // no waiting on the counter
                                                    // ... while one that leaves its fight first (a won last boss) is still waited for.
    let mut bot = quiet_bot(game, noting());
    bot._refresh_ascensions();
    bot._note_state(&json!({"state_type": "rewards", "run": {"act": 3, "floor": 48}, "player": {"hp": 30, "max_hp": 80}}));
    assert_logs("sts2bot", Level::Info, || bot._note_state(&over));
    assert_eq!(slept.borrow().len(), 8);
}

#[test]
fn test_with_the_timeline_complete_a_death_skips_the_summary() {
    let over = json!({"state_type": "game_over", "game_over": {"options": ["continue", "force_main_menu"]}});
    let epochs: IndexMap<String, String> = [("NEOW_EPOCH", "Revealed"), ("FOOL1_EPOCH", "Revealed")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let mut mem = Memory { epochs, last_result: "loss".to_string(), ..Memory::new() };
    assert_eq!(strategy::game_over(&over, &mut mem), vec![act("menu_select", json!({"option": "force_main_menu"}))]);
    mem.last_result = "win".to_string();
    assert_eq!(strategy::game_over(&over, &mut mem), vec![act("menu_select", json!({"option": "continue"}))]); // (a win: the summary)
    mem.last_result = "loss".to_string();
    mem.epochs.insert("FOOL2_EPOCH".to_string(), "NotObtained".to_string());
    assert_eq!(strategy::game_over(&over, &mut mem), vec![act("menu_select", json!({"option": "continue"}))]);
    // (score still buys epochs)
}

#[test]
fn test_a_bot_started_mid_run_still_sees_that_run_won() {
    let game = Wins::new(3, 0);
    let mut bot = quiet_bot(game.clone(), None);
    bot._note_state(&json!({"state_type": "map", "run": {"act": 3, "floor": 40}, "player": {"hp": 50, "max_hp": 80}}));
    game.borrow_mut().wins = 4;
    let ((), logs) = assert_logs("sts2bot", Level::Info, || bot._note_state(&json!({"state_type": "game_over", "run": {"act": 3, "floor": 48}, "player": {"hp": 0, "max_hp": 80}})));
    assert!(logs.iter().any(|line| line.contains("run 1 over: win")), "{logs:?}");
}

#[test]
fn test_reveals_unlocks_on_the_timeline_before_starting_a_run() {
    let mut mem = Memory::new();
    let main = json!({"state_type": "menu", "menu_screen": "main", "options": ["timeline", "settings", "quit"], "pending_epoch_ids": ["NEOW_EPOCH"]});
    assert_eq!(strategy::menu(&main, &mut mem, "auto")[0], act("menu_select", json!({"option": "timeline"})));
    let timeline = json!({"state_type": "menu", "menu_screen": "timeline", "options": [{"name": "advance", "enabled": true}, {"name": "back", "enabled": true}]});
    assert_eq!(strategy::menu(&timeline, &mut mem, "auto")[0], act("menu_select", json!({"option": "advance"})));

    struct TimelineGame(Value);
    impl TimelineGame {
        fn state(&mut self) -> Value {
            self.0.clone()
        }
        fn act(&mut self, _action: &str, _params: &Value) -> Value {
            json!({"status": "ok", "message": "No more epochs to advance", "done": true})
        }
    }
    game_impl!(TimelineGame);

    let mut bot = make_bot(shared(TimelineGame(timeline.clone())));
    for _ in 0..3 {
        bot.step().unwrap(); // the mod says nothing is left, three times running ...
    }
    assert_eq!(strategy::menu(&timeline, &mut bot.mem, "auto")[0], act("menu_select", json!({"option": "back"})));
    // ... so back at the menu the bot plays instead of going round again.
    let main = json!({"state_type": "menu", "menu_screen": "main", "options": ["singleplayer", "timeline", "quit"]});
    assert_eq!(strategy::menu(&main, &mut bot.mem, "auto")[0], act("menu_select", json!({"option": "singleplayer"})));
    // A run in progress comes first; the Timeline can wait until it is over.
    let busy = json!({"state_type": "menu", "menu_screen": "main", "options": ["continue", "abandon_run", "timeline"], "pending_epoch_ids": ["SILENT2_EPOCH"]});
    assert_eq!(strategy::menu(&busy, &mut Memory::new(), "auto")[0], act("menu_select", json!({"option": "continue"})));
}

/// The first click on a "choose 1 of 3" screen is often ignored by the game.
#[test]
fn test_choose_screen_click_is_retried_quickly() {
    #[derive(Default)]
    struct ChooseGame {
        clicks: i64,
    }
    impl ChooseGame {
        fn state(&mut self) -> Value {
            let done = self.clicks >= 2;
            json!({"state_type": if done { "map" } else { "card_select" }, "card_select": {"screen_type": "choose", "prompt": "Choose a card.", "cards": if done { vec![] } else { vec![STRIKE(0)] }}})
        }
        fn act(&mut self, _action: &str, _params: &Value) -> Value {
            self.clicks += 1;
            json!({"status": "ok", "message": "Choosing card"})
        }
    }
    game_impl!(ChooseGame);

    let (game, clock) = (shared(ChooseGame::default()), FakeClock::new());
    let mut bot = Bot::new(game.clone(), BotArgs { clock: clock.clock_fn(), sleep: clock.sleep_fn(), ..Default::default() });
    bot.step().unwrap();
    bot.step().unwrap();
    assert_eq!(game.borrow().clicks, 2);
    assert!(clock.t.get() < 1.5);
}

/// A rest site whose room opens only after `closed` refused choices (x16 on the game's clock: "Rest site room is not open").
struct SlowRestSite {
    closed: i64,
    sent: Vec<(String, Value)>,
}

impl Game for SlowRestSite {
    fn state(&mut self) -> Result<Value, GameUnavailable> {
        let options = json!([{"index": 0, "id": "rest", "name": "Rest", "is_enabled": true}, {"index": 1, "id": "smith", "name": "Smith", "is_enabled": true}]);
        Ok(json!({"state_type": "rest_site", "run": {"act": 3, "floor": 47, "ascension": 0}, "player": {"character": "The Regent", "hp": 21, "max_hp": 71, "gold": 56, "potions": []},
                  "rest_site": {"options": options, "can_proceed": false}}))
    }
    fn act(&mut self, action: &str, params: &Value) -> Result<Value, GameUnavailable> {
        self.sent.push((action.to_string(), params.clone()));
        if action == "choose_rest_option" && self.closed > 0 {
            self.closed -= 1;
            return Ok(json!({"status": "error", "error": "Rest site room is not open"}));
        }
        Ok(json!({"status": "ok", "message": "done"}))
    }
    fn profile(&mut self) -> Result<Value, GameUnavailable> {
        Ok(json!({"total_wins": 0, "characters": []}))
    }
    fn card(&mut self, _card_id: &str) -> Result<Option<Value>, GameUnavailable> {
        Ok(None)
    }
    fn ping(&mut self) -> bool {
        true
    }
}

#[test]
fn test_a_room_still_opening_does_not_cost_the_best_option() {
    // 2026-12-13: Rest was refused twice ("Rest site room is not open") and the bot took Smith at 21/71 HP before the last boss.
    for closed in [1, 2, 3, 10, 60] {
        let game = shared(SlowRestSite { closed, sent: vec![] });
        let mut bot = make_bot(game.clone());
        for _ in 0..closed + 1 {
            bot.step().unwrap();
        }
        let choices: Vec<Value> = game.borrow().sent.iter().filter(|(a, _)| a == "choose_rest_option").map(|(_, p)| p["index"].clone()).collect();
        assert_eq!(choices, vec![json!(0); closed as usize + 1], "{closed} refusals");
    }
}

#[test]
fn test_a_room_that_never_opens_still_falls_back_to_the_next_option() {
    let game = shared(SlowRestSite { closed: i64::MAX, sent: vec![] });
    let mut bot = make_bot(game.clone());
    for _ in 0..300 {
        bot.step().unwrap();
    }
    let choices: Vec<Value> = game.borrow().sent.iter().filter(|(a, _)| a == "choose_rest_option").map(|(_, p)| p["index"].clone()).collect();
    assert!(choices.iter().take(80).all(|i| *i == json!(0)), "Rest is tried for as long as a room may take to open");
    assert!(choices.contains(&json!(1)), "then the next option is tried: {choices:?}");
}
