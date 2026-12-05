//! Against the original: tests/golden/supervisor/cli.json holds what the first version made of some two hundred
//! command lines (the settings parsed, or the exit code and what was printed), of `service` command lines, and of
//! whole `main` calls with the games' side faked (what was logged, what `both.run` and the supervisor were given).
//! clap words help and errors its own way: of what argparse printed when it left early, only the exit code is compared.

use super::*;
use indexmap::IndexMap;
use serde_json::{json, Map, Value};

const GOLDEN: &str = include_str!("../../tests/golden/supervisor/cli.json");

/// Command lines clap reads otherwise than argparse did, on purpose: (argv, what it makes of them now, why).
const NOT_AS_RECORDED: [(&[&str], &str, &str); 4] = [
    (&["--launch-cmd", "-x"], "ok", "a launch command may start with a dash (argparse took one only with a blank in it, \"-x y\")"),
    (&["-h=1"], "help", "-h shows the help whatever follows it in the same word (argparse refused the \"=1\")"),
    (&["--"], "ok", "nothing after the end of the options is nothing to refuse (argparse called the \"--\" unrecognized)"),
    (&["--he"], "refused", "short for --help until --headless started the same way"),
];

fn golden() -> Value {
    serde_json::from_str(GOLDEN).unwrap()
}

fn words(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|w| w.as_str().unwrap().to_string()).collect()
}

fn float(x: f64) -> Value {
    json!({"f": base::float_repr(x)})
}

/// The seams as the golden cases were made: no home, Steam's launch command, a terminal `columns` wide.
fn world(columns: &Value, more: &[(&str, String)]) -> supervisor::Patched {
    let mut env: IndexMap<String, String> = IndexMap::new();
    env.insert("HOME".to_string(), "/nonexistent-home".to_string());
    env.insert("PATH".to_string(), "/usr/bin:/bin".to_string());
    env.insert("COLUMNS".to_string(), columns.to_string());
    for (k, v) in more {
        env.insert(k.to_string(), v.clone());
    }
    supervisor::patch(|s| {
        s.environ = Some(env);
        s.DEFAULT_LAUNCH = Some(supervisor::STEAM_LAUNCH.to_string());
    })
}

/// The exit code of what made `try_main` leave early.
fn exit_code(e: &anyhow::Error) -> i32 {
    e.downcast_ref::<clap::Error>().map_or(1, |e| e.exit_code())
}

#[test]
fn the_command_line_is_read_as_the_record_read_it() {
    let golden = golden();
    let cases = golden["parse"].as_array().unwrap();
    assert!(cases.len() >= 170);
    let mut different = 0;
    for case in cases {
        let argv = words(&case["argv"]);
        let _world = world(&case["columns"], &[]);
        let got: Result<Value, i32> = match parse(&argv) {
            Ok(Cli { command: Some(Command::Sts1Setup { port }), .. }) => Ok(json!({"port": port})),
            Ok(Cli { command: None, args: a }) => Ok(json!({"game": a.game, "host": a.host, "port": a.port, "character": a.character, "runs": a.runs, "first": a.first, "no_tuning": a.no_tuning,
                   "no_launch": a.no_launch, "launch_cmd": a.launch_cmd, "fast_mode": a.fast_mode, "full_graphics": a.full_graphics, "small_window": a.small_window, "windowed": a.windowed,
                   "time_scale": float(a.time_scale), "sts1_time_scale": float(a.sts1_time_scale), "stuck_timeout": float(a.stuck_timeout), "poll": float(a.poll),
                   "log_dir": a.log_dir.map(|d| d.to_string_lossy().into_owned()), "verbose": a.verbose})),
            Ok(other) => panic!("{argv:?} read as {other:?}"),
            Err(e) => Err(e.exit_code()),
        };
        if let Some((_, now, why)) = NOT_AS_RECORDED.iter().find(|(words, _, _)| *words == argv) {
            different += 1;
            // (argparse refused each of these but "--he", which it took for --help)
            assert_eq!(case["exit"]["code"], if *now == "refused" { 0 } else { 2 }, "{argv:?}: {why}");
            match *now {
                "ok" => assert!(got.is_ok(), "{argv:?}: {why}"),
                "refused" => assert_eq!(got, Err(2), "{argv:?}: {why}"),
                _ => assert_eq!(got, Err(0), "{argv:?}: {why}"),
            }
            continue;
        }
        match case.get("parsed") {
            Some(parsed) => assert_eq!(got.as_ref(), Ok(parsed), "{argv:?}"),
            None => assert_eq!(got, Err(case["exit"]["code"].as_i64().unwrap() as i32), "{argv:?}"),
        }
    }
    assert_eq!(different, NOT_AS_RECORDED.len());
}

#[test]
fn the_bots_options_keep_their_defaults() {
    let a = parse(&[]).unwrap().args;
    assert_eq!((a.ascension, a.render_fps, a.time_scale, a.sts1_time_scale), (None, DEFAULT_RENDER_FPS, DEFAULT_TIME_SCALE, DEFAULT_STS1_TIME_SCALE));
    let a = parse(&["--asc", "0", "--render-fps=165", "--game=sts1"].map(String::from)).unwrap().args;
    assert_eq!((a.ascension, a.render_fps, a.game.as_str()), (Some(0), 165.0, "sts1"));
    // --mouse: watched, so the games' own speed, unless asked otherwise
    let a = parse(&[]).unwrap().args;
    assert_eq!((a.mouse, a.fast_mode.as_str()), (false, "instant"));
    let a = parse(&["--mouse"].map(String::from)).unwrap().args;
    assert_eq!((a.mouse, a.time_scale, a.sts1_time_scale, a.fast_mode.as_str()), (true, 1.0, 1.0, "fast"));
    let a = parse(&["--mouse", "--time-scale", "4", "--sts1-time-scale=3", "--fast-mode", "instant"].map(String::from)).unwrap().args;
    assert_eq!((a.time_scale, a.sts1_time_scale, a.fast_mode.as_str()), (4.0, 3.0, "instant"));
    // what CommunicationMod is told to start (host.rs, `write_comm_config`)
    let relay = parse(&["relay", "--port", "15599"].map(String::from)).unwrap();
    assert!(matches!(relay.command, Some(Command::Relay(relay::RelayArgs { port: 15599 }))));
    // a subcommand is the first word, as before
    assert_eq!(parse(&["-v", "service", "status"].map(String::from)).unwrap_err().exit_code(), 2);
}

#[test]
fn headless_wraps_the_games_command() {
    let two = hidden("sts2", "/g/SlayTheSpire2");
    assert!(two.starts_with("gamescope --backend headless ") && two.ends_with(" STS2BOT_MUTE=1 /g/SlayTheSpire2 --audio-driver Dummy"), "{two}");
    // (the first game's host adds our mods where it finds `--mods`, which the wrapping must leave whole)
    let one = hidden("sts1", "java -jar M.jar --mods basemod,CommunicationMod");
    assert!(one.ends_with(" ALSOFT_DRIVERS=null STS2BOT_MUTE=1 java -jar M.jar --mods basemod,CommunicationMod"), "{one}");
    assert!(parse(&["--headless", "--mouse"].map(String::from)).is_err());
}

/// `--game both` starts a bot for each game with the rest of its command line (games/both.rs: `--game GAME` and the
/// words that were not about the game): each child's reads as the parent's.
#[test]
fn the_bots_of_both_games_read_their_command_lines() {
    let cases: [(&[&str], &[&str]); 3] =
        [(&["-v", "--game", "both", "--runs", "2"], &["-v", "--runs", "2"]), (&["--ga", "both", "--asc", "3", "--no-t"], &["--asc", "3", "--no-t"]), (&["--game=both", "--render-fps=165", "--poll", "0.1"], &["--render-fps=165", "--poll", "0.1"])];
    for (raw, rest) in cases {
        let parent = parse(&raw.iter().map(|w| w.to_string()).collect::<Vec<_>>()).unwrap().args;
        for game in games::GAMES {
            let child = parse(&["--game", game].iter().chain(rest).map(|w| w.to_string()).collect::<Vec<_>>()).unwrap().args;
            assert_eq!(child, Args { game: game.to_string(), ..parent.clone() }, "{raw:?}");
        }
    }
}

#[test]
fn service_commands_go_to_the_service() {
    let golden = golden();
    let cases = golden["service"].as_array().unwrap();
    assert!(cases.len() >= 27);
    for case in cases {
        let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let (seen, rc) = (Rc::clone(&calls), case["rc"].clone());
        let _run = service::patch_run(move |args| {
            seen.borrow_mut().push(args.to_vec());
            match rc.as_i64() {
                Some(code) => Ok(code as i32),
                None => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
            }
        });
        let (code, printed) = service::capture_print(|| try_main(words(&case["argv"])).unwrap_or_else(|e| exit_code(&e)));
        let mut want = case.clone();
        if case["calls"].as_array().unwrap().is_empty() {
            // (help or a command line that could not be read: clap's own words, printed by `main`)
            want["stdout"] = json!("");
            want["stderr"] = json!("");
        }
        let got = json!({"argv": case["argv"], "rc": case["rc"], "code": code, "calls": *calls.borrow(), "stdout": printed.stdout, "stderr": printed.stderr});
        assert_eq!(got, want);
    }
}

#[test]
fn main_starts_what_the_record_started() {
    let golden = golden();
    let cases = golden["main"].as_array().unwrap();
    assert!(cases.len() >= 31);
    let relay = format!("{} relay", sts1_host::executable());
    for case in cases {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().canonicalize().unwrap().to_string_lossy().into_owned();
        let _world = world(&case["columns"], &[("XDG_CONFIG_HOME", format!("{t}/cfg")), ("XDG_STATE_HOME", format!("{t}/state"))]);
        let _game = games::playing("sts2");
        let _knobs = learn::with_knobs(&[]);
        let both_calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let played: Rc<RefCell<Vec<Value>>> = Rc::default();
        let (seen_both, seen_play) = (Rc::clone(&both_calls), Rc::clone(&played));
        let _hooks = patch(|h| {
            h.basic_config = Some(Rc::new(|_, _| {}));
            h.both_run = Some(Rc::new(move |raw| {
                seen_both.borrow_mut().push(raw.to_vec());
                0
            }));
            h.play = Some(Rc::new(move |sup, max_runs| {
                let b = &sup.bot;
                seen_play.borrow_mut().push(json!({"runs": max_runs, "launch_cmd": sup.launch_cmd, "manage_game": sup.manage_game, "fast_mode": sup.fast_mode, "light_graphics": sup.light_graphics,
                    "small_window": sup.small_window, "fullscreen": sup.fullscreen, "time_scale": base::float_repr(sup.time_scale), "boot_timeout": base::float_repr(sup.boot_timeout),
                    "outage_grace": base::float_repr(sup.outage_grace), "heal_mod": sup.heal_mod, "host": sup.host.name(), "character": b.character, "poll": base::float_repr(b.poll),
                    "stuck_timeout": base::float_repr(b.stuck_timeout), "tune": b.tune, "room_pause": base::float_repr(b.room_pause), "room_poll": base::float_repr(b.room_poll),
                    "log_dir": b.log_dir.as_ref().map(|d| d.to_string_lossy().into_owned()), "game": games::active()}));
                Ok(())
            }));
        });
        if let Some(config) = case["config"].as_str() {
            match config.strip_prefix("ok:") {
                Some(port) => {
                    sts1_host::write_comm_config(port.parse().unwrap(), None).unwrap();
                }
                None => {
                    std::fs::create_dir_all(sts1_host::comm_config_path().parent().unwrap()).unwrap();
                    std::fs::write(sts1_host::comm_config_path(), config.replace("{RELAY}", &relay)).unwrap();
                }
            }
        }
        let mut argv = words(&case["argv"]);
        if case["log_dir"] == true {
            argv.extend(["--log-dir".to_string(), format!("{t}/logs")]);
        }
        let (ended, records) = logging::capture(|| try_main(argv));
        let logs: Vec<Value> = records.iter().filter(|r| r.logger == "sts2bot").map(|r| json!([r.level.name(), r.message])).collect();
        let mut got: Map<String, Value> = Map::new();
        for key in ["argv", "config", "log_dir", "columns"] {
            got.insert(key.to_string(), case[key].clone());
        }
        match ended {
            Ok(code) => got.insert("code".to_string(), json!(code)),
            Err(e) => got.insert("exit".to_string(), json!({"code": exit_code(&e)})),
        };
        got.insert("logs".to_string(), json!(logs));
        got.insert("both".to_string(), json!(*both_calls.borrow()));
        got.insert("played".to_string(), json!(*played.borrow()));
        let got: Value = serde_json::from_str(&Value::Object(got).to_string().replace(&t, "<T>").replace(&relay, "{RELAY}")).unwrap();
        // (which address the client was given cannot be read back through the shared game: left out here)
        let mut want = case.clone();
        for run in want["played"].as_array_mut().unwrap() {
            run.as_object_mut().unwrap().shift_remove("base");
        }
        if let Some(exit) = want.get_mut("exit") {
            *exit = json!({"code": exit["code"]}); // (argparse's words: see above)
        }
        assert_eq!(got, want, "{}", case["argv"]);
    }
}

#[test]
fn numbers_and_paths_as_the_record_reads_them() {
    assert_eq!(base_int(" +1_0 "), Ok(10));
    assert!(base_int("1__0").is_err());
    assert_eq!(base_float("-.5e-3"), Ok(-0.0005));
    assert!(base_float("NaN").unwrap().is_nan());
    let path = |text: &str| base_path(text).map(|p| p.to_string_lossy().into_owned());
    assert_eq!(path("a//b/./c/"), Ok("a/b/c".to_string()));
    assert_eq!(path(""), Ok(".".to_string()));
    assert_eq!(path("//x"), Ok("//x".to_string()));
    assert_eq!(path("///x"), Ok("/x".to_string()));
}
