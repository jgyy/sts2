//! Whole runs against the fake game, and the pace of the bot's own loop.

use super::*;

/// While the travel animation plays the map still answers; wait it out.
#[test]
fn test_map_travel_is_not_clicked_twice() {
    #[derive(Default)]
    struct TravellingMap {
        clicks: i64,
        polls_left: i64,
    }
    impl TravellingMap {
        fn state(&mut self) -> Value {
            if self.clicks != 0 && self.polls_left <= 0 {
                return json!({"state_type": "event", "event": {"in_dialogue": true}});
            }
            self.polls_left -= 1;
            let opts = json!([{"index": 0, "col": self.clicks, "row": 1, "type": "Monster"}]);
            json!({"state_type": "map", "map": {"next_options": opts, "nodes": []}, "player": {"hp": 50, "max_hp": 80}})
        }
        fn act(&mut self, action: &str, _params: &Value) -> Value {
            if action == "choose_map_node" {
                (self.clicks, self.polls_left) = (self.clicks + 1, 5);
            }
            json!({"status": "ok"})
        }
    }
    game_impl!(TravellingMap);

    let game = shared(TravellingMap::default());
    make_bot(game.clone()).step().unwrap();
    assert_eq!(game.borrow().clicks, 1);
    assert_eq!(game.borrow_mut().state()["state_type"], "event");
}

#[test]
fn test_a_potion_is_not_one_of_the_cards_a_turn_allows() {
    let mut bot = make_bot(FakeGame::default().shared());
    let mut state = combat_state!([STRIKE(0), DEFEND(1)], [enemy!("KNOWLEDGE_DEMON_0", 200, attack = 30)], hp = 38);
    state["player"]["status"] = json!([{"id": "SLOTH_POWER", "amount": 0}]); // (the number is the game's count of cards so far)
    bot._combat(&state);
    bot._after_success(&state, "use_potion", &json!({"slot": 0}));
    bot._after_success(&state, "play_card", &json!({"card_index": 0}));
    bot._after_success(&state, "play_card", &json!({"card_index": 0}));
    state["player"]["status"][0]["amount"] = json!(2);
    bot._played_from = Value::Null; // (the hand as it was when the last card left it: not what this test is about)
    assert_eq!(bot._combat(&state)[0].0, "play_card"); // the third card of three, potion or no potion
    bot._after_success(&state, "play_card", &json!({"card_index": 0}));
    state["player"]["status"][0]["amount"] = json!(3);
    bot._played_from = Value::Null;
    assert_eq!(bot._combat(&state), vec![]); // (one more look before ending a turn with energy left)
    assert_eq!(bot._combat(&state)[0].0, "end_turn");
}

#[test]
fn test_a_choice_in_a_fight_is_told_how_its_turns_went() {
    // (The Knowledge Demon's offers: what Sloth or an energy less would cost shows in the turns played so far.)
    let mut bot = make_bot(FakeGame::default().shared());
    let mut state = combat_state!([STRIKE(0), DEFEND(1)], [enemy!("KNOWLEDGE_DEMON_0", 300, attack = 17)], kind = "boss");
    for (rnd, (cards_played, left)) in [(4, 0), (5, 2)].into_iter().enumerate() {
        (state["battle"]["round"], state["player"]["energy"]) = (json!(rnd + 1), json!(3));
        bot._combat(&state);
        for _ in 0..cards_played {
            bot._after_success(&state, "play_card", &json!({"card_index": 0}));
        }
        (state["player"]["energy"], bot._played_from) = (json!(left), Value::Null);
        bot._combat(&state);
    }
    let seen: Rc<RefCell<Value>> = Rc::new(RefCell::new(json!({})));
    let offer = json!({"state_type": "card_select", "run": state["run"], "player": state["player"], "card_select": {"screen_type": "choose", "cards": []}});
    {
        let noted = seen.clone();
        let _patch = strategy::with_card_select_hook(move |s, _mem| {
            let merged = with(noted.borrow().clone(), s.clone());
            *noted.borrow_mut() = merged;
            vec![]
        });
        bot.candidates(&offer);
        assert_eq!(seen.borrow()["_turns"], json!([[4, 0], [5, 2]]));
        *seen.borrow_mut() = json!({});
        bot.candidates(&with(offer.clone(), json!({"run": {"act": 1, "floor": 9}}))); // some other room's screen: no fight to speak of
        assert!(!seen.borrow().has("_turns"));
    }
    state["run"] = json!({"act": 1, "floor": 4, "ascension": 0}); // the next fight starts from nothing
    state["battle"]["round"] = json!(1);
    bot._combat(&state);
    assert_eq!(bot._turns, vec![]);
}

#[test]
fn test_what_each_enemy_has_done_so_far_is_remembered_for_the_fight() {
    let threat = |rows: [(&str, Threat); 2]| -> IndexMap<String, Threat> { rows.into_iter().map(|(k, v)| (k.to_string(), v)).collect() };
    let mut bot = make_bot(FakeGame::default().shared());
    let mut state = combat_state!([STRIKE(0)], [enemy!("BUG_0", 46, attack = 15), enemy!("BEETLE_0", 86)]);
    bot._combat(&state);
    bot._combat(&state); // the same turn seen again counts once
    assert_eq!(bot._threat, threat([("BUG_0", (15, 1, 15.0, 1)), ("BEETLE_0", (0, 1, 0.0, 0))]));
    state["battle"]["round"] = json!(2);
    state["battle"]["enemies"] = json!([enemy!("BUG_0", 46), enemy!("BEETLE_0", 86, attack = 16)]);
    bot._combat(&state);
    assert_eq!(bot._threat, threat([("BUG_0", (15, 2, 15.0, 1)), ("BEETLE_0", (16, 2, 16.0, 1))])); // (damage, rounds, blows, turns attacked)
    state["run"]["floor"] = json!(4); // the next fight starts from nothing
    state["battle"]["round"] = json!(1);
    bot._combat(&state);
    assert_eq!(bot._threat, threat([("BUG_0", (0, 1, 0.0, 0)), ("BEETLE_0", (16, 1, 16.0, 1))]));
}

/// The shop said yes to a potion a relic forbids; the bot must leave in the end.
#[test]
fn test_a_purchase_that_never_happens_is_given_up() {
    #[derive(Default)]
    struct DeafShop {
        buys: i64,
        left: bool,
    }
    impl DeafShop {
        fn state(&mut self) -> Value {
            if self.left {
                return json!({"state_type": "map", "map": {"next_options": [], "nodes": []}});
            }
            let items = json!([{"index": 0, "category": "relic", "price": 50, "is_stocked": true, "can_afford": true}]);
            json!({"state_type": "shop", "shop": {"items": items, "can_proceed": true}, "player": {"hp": 50, "max_hp": 80, "gold": 300}, "run": {"act": 1, "floor": 5}})
        }
        fn act(&mut self, action: &str, _params: &Value) -> Value {
            self.buys += (action == "shop_purchase") as i64;
            self.left = self.left || action == "proceed";
            json!({"status": "ok"})
        }
    }
    game_impl!(DeafShop);

    let game = shared(DeafShop::default());
    let mut bot = make_bot(game.clone());
    for _ in 0..40 {
        bot.step().unwrap();
        if game.borrow().left {
            break;
        }
    }
    assert!(game.borrow().left);
    assert!(game.borrow().buys <= 2);
}

/// The game resets its own time scale in boss fights; set once, x3 was gone for the session.
#[test]
fn test_the_game_speed_is_set_again_as_the_fight_goes_on() {
    #[derive(Default)]
    struct Idle {
        scales: Vec<Value>,
    }
    impl Idle {
        fn state(&mut self) -> Value {
            json!({"state_type": "unknown"})
        }
        fn act(&mut self, action: &str, params: &Value) -> Value {
            if action == "set_time_scale" {
                self.scales.push(params["scale"].clone());
            }
            json!({"status": "ok"})
        }
    }
    game_impl!(Idle);

    let game = shared(Idle::default());
    let mut bot = make_bot(game.clone());
    bot.time_scale = 3.0;
    for _ in 0..60 {
        bot.step().unwrap();
    }
    assert!(game.borrow().scales.len() > 1);
    assert!(game.borrow().scales.iter().all(|s| *s == json!(3.0)));
}

#[test]
fn test_plays_several_runs_back_to_back() {
    let game = FakeGame::seeded(1, 4).shared();
    let d = tempfile::tempdir().unwrap();
    let mut bot = make_bot_kw(game.clone(), BotArgs { log_dir: Some(d.path().to_path_buf()), ..Default::default() });
    bot.run(Some(3)).unwrap();
    let lines: Vec<Value> = std::fs::read_to_string(d.path().join("runs.jsonl")).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(bot.runs_finished, 3);
    let game = game.borrow();
    assert_eq!(game.runs_started, 3);
    assert_eq!(game.actions.last().unwrap(), &act("menu_select", json!({"option": "main_menu"})));
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|line| line["result"] == "win" && line["floor"].int() >= 4));
    assert_eq!(game.screen, "main");
    for name in ["play_card", "end_turn", "claim_reward", "select_card_reward", "choose_map_node", "choose_rest_option"] {
        assert!(game.actions.iter().any(|(a, _)| a == name), "{name}");
    }
}

#[test]
fn test_skipped_card_reward_does_not_loop() {
    let game = FakeGame::seeded(2, 3).shared();
    {
        let _bar = decks::SKIP_THRESHOLD.set(99.0); // (the bar for a card reward: skip everything)
        make_bot(game.clone()).run(Some(1)).unwrap();
    }
    let game = game.borrow();
    let skips = game.actions.iter().filter(|(a, _)| a == "skip_card_reward").count();
    let offered = game.actions.iter().filter(|a| **a == act("claim_reward", json!({"index": 1}))).count();
    assert!(skips >= 1);
    assert_eq!(skips, offered); // each card reward opened once, never re-opened
    assert_eq!(game.deck.len(), 10);
}

#[test]
fn test_loses_a_run_and_starts_again() {
    let mut bot = make_bot(FakeGame::new(3, 50, 70, 22).shared());
    bot.run(Some(2)).unwrap();
    assert_eq!((bot.runs_finished, bot.wins), (2, 0));
}

#[test]
fn test_resumes_a_saved_run_from_the_menu() {
    let (game, mut bot) = restarted(FakeGame::seeded(4, 3));
    bot.run(Some(1)).unwrap();
    assert_eq!(game.borrow().runs_started, 1);
    assert!(game.borrow().actions.contains(&act("menu_select", json!({"option": "continue"}))));
}

#[test]
fn test_a_blitz_run_plays_with_its_own_settings_and_gives_them_back() {
    use sts2bot::{learn, run::modes};
    let mut bot = make_bot(FakeGame::seeded(1, 3).shared());
    let drawn = [("crowd", 0.6), ("model_lean", 0.0), ("block_want", 0.0), ("pickiness", 0.0)];
    let _knobs = learn::with_knobs(&drawn);
    let settings = || drawn.map(|(k, _)| (k, learn::knob(k)));
    bot._note_state(&json!({"state_type": "event", "run": {"mode": "blitz", "act": 1, "floor": 1}, "player": {"hp": 52, "max_hp": 66}}));
    assert_eq!(settings(), modes::BLITZ_KNOBS);
    bot._over_logged = true; // (the run is over: the next screen starts another)
    bot._note_state(&json!({"state_type": "menu"}));
    assert_eq!(settings(), drawn);
}

#[test]
fn test_abandons_when_told_to() {
    let (game, mut bot) = restarted(FakeGame::seeded(5, 4));
    bot.abandon_next = true;
    for _ in 0..6 {
        bot.step().unwrap();
    }
    assert!(!bot.abandon_next);
    assert_eq!(game.borrow().runs_started, 2);
}

#[test]
fn test_raises_stuck_when_nothing_works() {
    #[derive(Default)]
    struct Frozen {
        actions: Vec<(String, Value)>,
    }
    impl Frozen {
        fn state(&mut self) -> Value {
            json!({"state_type": "overlay", "run": {"act": 1, "floor": 2}, "player": {"hp": 5, "max_hp": 80}, "overlay": {"screen_type": "NWeird"}})
        }
        fn act(&mut self, action: &str, p: &Value) -> Value {
            self.actions.push((action.to_string(), p.clone()));
            json!({"status": "error", "error": "nope"})
        }
    }
    game_impl!(Frozen);

    let mut bot = make_bot_kw(shared(Frozen::default()), BotArgs { stuck_timeout: 120.0, ..Default::default() });
    let mut raised = None;
    for _ in 0..10_000 {
        if let Err(e) = bot.step() {
            raised = Some(e);
            break;
        }
    }
    assert!(matches!(raised, Some(BotError::Stuck(_))), "{raised:?}");
}

// Pace
// 2026-11-25: a fight round took about 1 s, of which the enemy's turn 0.15 s; the bot's own waits were the rest.

#[test]
fn test_a_fight_with_nothing_to_send_is_looked_at_again_soon() {
    struct EnemyTurn(Value);
    impl EnemyTurn {
        fn state(&mut self) -> Value {
            self.0.clone()
        }
        fn act(&mut self, _action: &str, _params: &Value) -> Value {
            panic!("'Game' object has no attribute 'act'")
        }
    }
    game_impl!(EnemyTurn);

    let enemy_turn = with(combat_state!([STRIKE(0)], [enemy!("JAW_WORM_0", 40, attack = 11)]), json!({"battle": {"round": 2, "turn": "enemy", "is_play_phase": false, "enemies": [enemy!("JAW_WORM_0", 40, attack = 11)]}}));
    let slept: Rc<RefCell<Vec<f64>>> = Rc::new(RefCell::new(Vec::new()));
    let noted = slept.clone();
    let mut bot = Bot::new(shared(EnemyTurn(enemy_turn)), BotArgs { clock: FakeClock::new().clock_fn(), sleep: Some(Box::new(move |s| noted.borrow_mut().push(s))), ..Default::default() });
    bot.step().unwrap();
    assert_eq!(*slept.borrow(), vec![bot.poll.min(bot.fight_poll)]);
    assert!(bot.fight_poll < bot.poll);
}

#[test]
fn test_the_state_the_wait_ended_on_is_the_next_steps() {
    let game = FakeGame::seeded(6, 4).shared(); // (its `asked` counts the looks at the state)
    let mut bot = make_bot(game.clone());
    while game.borrow().screen != "combat" {
        bot.step().unwrap();
    }
    let before = game.borrow().asked;
    bot.step().unwrap(); // a card played: the wait asks until it shows ...
    let waited = game.borrow().asked - before;
    bot.step().unwrap(); // ... and the next play starts from what it saw
    assert_eq!(game.borrow().asked - before, waited + 1); // (its own wait's one look, no fresh one before it)
}
