//! The bot after a crash of its game, and the real HTTP client against a local server that fronts the fake game.

use super::*;

// CrashLoop

#[test]
fn test_what_was_asked_when_the_game_died_is_not_asked_again_in_that_room() {
    /// A shop with two things to buy, where buying the first kills the game.
    #[derive(Default)]
    struct Shop {
        actions: Vec<(String, Value)>,
    }
    impl Shop {
        fn state(&mut self) -> Value {
            let items: Vec<Value> = [0, 1].iter().map(|i| json!({"index": i, "category": "relic", "price": 50, "is_stocked": true, "can_afford": true})).collect();
            json!({"state_type": "shop", "run": {"act": 3, "floor": 46}, "player": {"hp": 50, "max_hp": 80, "gold": 300, "potions": []},
                   "shop": {"items": items, "can_proceed": true}})
        }
        fn act(&mut self, action: &str, params: &Value) -> Value {
            self.actions.push((action.to_string(), params.clone()));
            json!({"status": "ok", "message": "ok"})
        }
    }
    game_impl!(Shop);

    let game = shared(Shop::default());
    let mut bot = make_bot(game.clone());
    bot.step().unwrap();
    let first = game.borrow().actions.last().unwrap().clone();
    assert_eq!(first.0, "shop_purchase");
    let (crashed, _) = assert_logs("sts2bot", Level::Warning, || bot.note_crash());
    assert!(crashed); // the game died: that purchase is the suspect
    assert!(!bot.note_crash()); // (nothing more was asked since)
    bot._strikes.clear();
    bot.step().unwrap();
    assert_ne!(game.borrow().actions.last().unwrap(), &first); // back in the same shop, it buys the other thing
                                                               // Slow play is for the room that crashed, not for the ones after it.
    (bot.careful_until, bot.careful_at) = (bot.clock() + 120.0, Some(Progress(0, Some((Some(3), Some(46))))));
    bot._last_where = Some((Some(3), Some(46)));
    assert!(bot._careful());
    bot._last_where = Some((Some(3), Some(47)));
    assert!(!bot._careful());
}

#[test]
fn test_a_crash_in_a_fight_is_not_blamed_on_an_earlier_request() {
    let game = FakeGame::new(3, 50, 70, 22).shared();
    let mut bot = make_bot(game.clone());
    for _ in 0..400 {
        if game.borrow_mut().state()["state_type"] == "monster" {
            break;
        }
        bot.step().unwrap();
    }
    assert_eq!(game.borrow_mut().state()["state_type"], "monster");
    // A hand-select confirm was the last request outside the fight; the bot then plays in the fight
    bot._last_sent = Some((json!(1), json!(4), "combat_confirm_selection".to_string(), "{}".to_string()));
    bot.step().unwrap();
    assert!(bot._last_sent.is_none()); // (a request made in the fight clears the record)
    assert!(!bot.note_crash()); // so nothing earlier is banned
}

// HttpClient
// The real Client against a local HTTP server that fronts the fake game.

/// One request off the socket: (method, path, body).
fn read_request(sock: &mut std::net::TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        match sock.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let length: usize = lines.filter_map(|l| l.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse().ok()).unwrap_or(0);
    let mut body = raw[head_end + 4..].to_vec();
    while body.len() < length {
        match sock.read(&mut chunk) {
            Ok(0) | Err(_) => return None,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    Some((method, path, body))
}

#[test]
fn test_round_trip_and_errors() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let server = std::thread::spawn(move || {
        let mut game = FakeGame::seeded(6, 2);
        for sock in listener.incoming() {
            if stopping.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut sock) = sock else { continue };
            let Some((method, path, body)) = read_request(&mut sock) else { continue };
            let (code, answer) = if method == "GET" {
                (200, if path.starts_with("/api") { game.state() } else { json!({"status": "ok"}) })
            } else {
                let mut body: Value = serde_json::from_slice(&body).unwrap();
                let action = body.as_object_mut().unwrap().shift_remove("action").unwrap();
                let result = game.act(action.as_str().unwrap(), &body);
                (if result["status"] == "ok" { 200 } else { 400 }, result)
            };
            let raw = sts2bot::base::json_dumps(&answer).into_bytes();
            let _ = sock.write_all(format!("HTTP/1.0 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", code, raw.len()).as_bytes());
            let _ = sock.write_all(&raw);
        }
    });
    let client = Client::on_port(port);
    let played = std::panic::catch_unwind(|| {
        assert!(client.ping());
        assert_eq!(client.state().unwrap()["state_type"], "menu");
        assert_eq!(client.act("end_turn", &json!({})).unwrap()["status"], "error");
        let mut bot = Bot::new(shared(client.clone()), BotArgs { poll: 0.0, settle: 0.05, ..Default::default() });
        bot.run(Some(1)).unwrap();
        assert_eq!(bot.runs_finished, 1);
    });
    // (server.shutdown(); server.server_close())
    stop.store(true, Ordering::SeqCst);
    let _ = std::net::TcpStream::connect(("127.0.0.1", port));
    server.join().unwrap();
    if let Err(e) = played {
        std::panic::resume_unwind(e);
    }
    assert!(client.state().is_err()); // (GameUnavailable)
    assert!(!client.ping());
}
