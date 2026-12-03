//! The reports against the goldens made from a synthetic state directory, the wiki dump against a stand-in game, and the
//! log patterns against the bot's own lines.

use serde_json::Value;

use super::files::with_state;
use super::game::wiki_at;
use super::main;
use super::parse::{ACT, OVER};
use super::values::{strftime, strptime, upto};
use super::DOC;
use crate::base::{self, JsonExt};
use crate::re;
use crate::scripts::modelfight::{capture, golden};

/// The synthetic state directory the goldens were made from (tests/golden/logs/state).
pub(crate) fn state() -> super::files::StateGuard {
    with_state(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/logs/state"))
}

macro_rules! as_recorded {
    ($($test:ident: $file:literal, $args:expr;)*) => {$(
        #[test]
        fn $test() {
            let _state = state();
            golden(main, &$args, include_str!(concat!("../../../tests/golden/logs/fightlog_", $file, ".txt")));
        }
    )*};
}

as_recorded! {
    bosses_as_recorded: "bosses", ["bosses"];
    bosses_from_an_ascension: "bosses_2", ["bosses", "2"];
    costs_as_recorded: "costs", ["costs"];
    show_as_recorded: "show", ["show", "2026-11-21 13:4"];
    show_other_kinds: "show_elite", ["show", "2026-11-22 12:0", "elite,monster"];
    deaths_as_recorded: "deaths", ["deaths"];
    deaths_since: "deaths_since", ["deaths", "2026-11-22"];
    knobs_as_recorded: "knobs", ["knobs"];
    knobs_since: "knobs_since", ["knobs", "2026-11-21T00:00"];
    pace_as_recorded: "pace", ["pace"];
    pace_since: "pace_since", ["pace", "2026-11-22 12:00"];
    reads_as_recorded: "reads", ["reads"];
    unplayed_as_recorded: "unplayed", ["unplayed"];
    unplayed_in_ordinary_fights: "unplayed_monster", ["unplayed", "monster"];
    rooms_as_recorded: "rooms", ["rooms", "caution"];
    rooms_since: "rooms_since", ["rooms", "punch", "2026-11-21 13:55"];
    surprises_as_recorded: "surprises", ["surprises"];
    surprises_since: "surprises_since", ["surprises", "2026-11-22"];
    idle_as_recorded: "idle", ["idle"];
    idle_since: "idle_since", ["idle", "2026-11-22"];
    pit_as_recorded: "pit", ["pit"];
    pit_since: "pit_since", ["pit", "2026-11-21 13:55"];
    artifact_as_recorded: "artifact", ["artifact"];
    artifact_of_every_kind: "artifact_all", ["artifact", "2026-11-21 13:50", "boss,elite,monster"];
    crabs_as_recorded: "crabs", ["crabs"];
    crabs_since: "crabs_since", ["crabs", "2026-11-21 13:53"];
    bosspace_as_recorded: "bosspace", ["bosspace"];
    bosspace_since: "bosspace_since", ["bosspace", "2026-11-22"];
    powers_as_recorded: "powers", ["powers"];
    events_as_recorded: "events", ["events"];
    ancients_as_recorded: "ancients", ["ancients"];
}

#[test]
fn no_command_prints_the_usage() {
    for args in [vec![], vec!["nothing"], vec!["rooms"], vec!["show"]] {
        let (code, text) = capture(|| main(args.iter().map(|a| a.to_string()).collect()));
        assert_eq!((code, text), (0, format!("{DOC}\n")));
    }
}

/// The made-up game the original `wiki` golden was made against (a small stand-in server): the profile, and a search that
/// answers with near misses beside the hit.
fn serve(listener: std::net::TcpListener, profile: Value, cards: Value) {
    use std::io::{Read, Write};
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { break };
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let target = head.split(' ').nth(1).unwrap_or("").to_string();
        if target == "/stop" {
            break;
        }
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        let unquote = |text: &str| {
            let (bytes, mut raw, mut i) = (text.as_bytes(), Vec::new(), 0);
            while i < bytes.len() {
                if bytes[i] == b'%' {
                    raw.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
                    i += 3;
                } else {
                    raw.push(bytes[i]);
                    i += 1;
                }
            }
            String::from_utf8(raw).unwrap()
        };
        let arg = |name: &str| query.split('&').find_map(|pair| pair.strip_prefix(&format!("{name}="))).map(unquote).unwrap_or_default();
        let body = if path == "/api/v1/profile" {
            profile.clone()
        } else {
            let (key, kind) = (arg("q"), arg("type"));
            let hits: Vec<Value> = if kind == "card" {
                if cards.has(&key) {
                    cards.entries().filter(|(k, _)| k.starts_with(upto(&key, 5))).take(3).map(|(_, v)| v.clone()).collect()
                } else {
                    Vec::new()
                }
            } else if key == "LOST" {
                Vec::new()
            } else {
                vec![serde_json::json!({"id": format!("{key}_X"), "name": "near"}), serde_json::json!({"id": key, "name": base::title(&key), "description": "A relic \u{2014} \u{e9}."})]
            };
            serde_json::json!({ "results": hits })
        };
        let raw = serde_json::to_vec(&body).unwrap();
        let _ = stream.write_all(format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n", raw.len()).as_bytes());
        let _ = stream.write_all(&raw);
    }
}

#[test]
fn wiki_as_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let _state = with_state(dir.path());
    let profile: Value = serde_json::from_str(include_str!("../../../tests/golden/logs/wiki_profile.json")).unwrap();
    let cards: Value = serde_json::from_str::<Value>(include_str!("../../../tests/golden/logs/state/wiki.json")).unwrap()["cards"].clone();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || serve(listener, profile, cards));
    let (result, text) = capture(|| wiki_at(port));
    let _ = crate::client::Client::new("127.0.0.1", port, 5.0)._request(&format!("http://127.0.0.1:{port}/stop"), None);
    server.join().unwrap();
    result.unwrap();
    assert_eq!(text.replace(&*dir.path().to_string_lossy(), "STATE"), include_str!("../../../tests/golden/logs/fightlog_wiki.txt"));
    assert_eq!(std::fs::read_to_string(dir.path().join("wiki.json")).unwrap(), include_str!("../../../tests/golden/logs/wiki_written.json"));
}

/// The patterns read what the bot writes: every "act", "run over" and "power" line of the bot's whole-session goldens
/// (tests/golden/bot: the messages the Rust bot is held to), as bot.log would hold it.
#[test]
fn patterns_match_the_bots_lines() {
    let (mut acts, mut overs, mut powers) = (0, 0, 0);
    for name in ["sim_a", "sim_c", "screens", "fake_lose"] {
        let text = std::fs::read_to_string(format!("{}/tests/golden/bot/{name}.json", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let session: Value = serde_json::from_str(&text).unwrap();
        for entry in session["logs"].list() {
            let (level, message) = (entry[0].s(), entry[2].s());
            let line = format!("2026-11-27 10:00:00 {level} {message}");
            let line = line.split('\n').next().unwrap();
            if message.starts_with("act ") {
                let m = ACT().captures(line).unwrap_or_else(|| panic!("{line}"));
                assert!(message.starts_with(&format!("act {} floor {}  {}  hp {}/{}  gold {}", &m[2], &m[3], &m[4], &m[5], &m[6], &m[7])), "{line}");
                acts += 1;
            } else if message.starts_with("run ") && message.contains(" over: ") {
                let m = OVER().captures(line).unwrap_or_else(|| panic!("{line}"));
                assert!(matches!(&m[2], "win" | "loss"), "{line}");
                assert_eq!(strftime(strptime(&m[1]).unwrap()), &m[1]);
                overs += 1;
            } else if message.starts_with("power ") {
                let m = re!(r" INFO power (\w+?)(?:_POWER)? \(on (.+?)\): (.*)$").captures(line).unwrap_or_else(|| panic!("{line}"));
                assert!(!m[1].ends_with("_POWER"), "{line}");
                powers += 1;
            } else if message.starts_with("boss fight over") {
                assert!(re!(r"boss hp \d+ -> (\d+)").is_match(line) && (line.contains(" won;") || line.contains(" lost;")), "{line}");
            }
        }
    }
    assert!(acts > 50 && overs >= 4 && powers > 20, "{acts} {overs} {powers}");
}

#[test]
fn dates() {
    assert_eq!(strftime(strptime("2026-11-21 13:49:57").unwrap() + 7), "2026-11-21 13:50:04");
    assert_eq!(strftime(strptime("2024-02-28 23:59:59").unwrap() + 1), "2024-02-29 00:00:00");
    assert_eq!(strftime(strptime("2026-01-01 00:00:01").unwrap() - 2), "2025-12-31 23:59:59");
    assert_eq!(strftime(strptime("2000-3-1 0:0:0").unwrap() - 1), "2000-02-29 23:59:59");
    assert!(strptime("2026-02-30 00:00:00").is_err());
    assert!(strptime("yesterday").is_err());
}
