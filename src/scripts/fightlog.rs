//! Read the bot's logs fight by fight (needs the bot to have run with -v).
//!
//! ```text
//! scripts fightlog bosses [ASCENSION]            win/loss per boss and character
//! scripts fightlog costs                         HP cost and deaths per ordinary encounter
//! scripts fightlog show 'YYYY-MM-DD HH:MM' [boss,elite,monster]   the first such fight from then on: a line per round, then the plays
//! scripts fightlog deaths ['YYYY-MM-DD HH:MM']   the fight each run ended in, from then on
//! scripts fightlog knobs ['YYYY-MM-DDTHH:MM']    how runs went under each value of each setting (runs.jsonl only)
//! scripts fightlog pace ['YYYY-MM-DD HH:MM']     rounds and enemy HP removed a round in ordinary fights, by act
//! scripts fightlog reads                         per card: the damage and Block the planner read against what the play did
//! scripts fightlog unplayed [boss,elite,monster] per card: played against left in hand at the end of a turn that could pay for it
//! scripts fightlog rooms SETTING ['YYYY-MM-DD HH:MM']   ordinary fights under each value of one setting, by character and act
//! scripts fightlog surprises ['YYYY-MM-DD']      turns that cost 3 HP or more beyond the plan, by enemy
//! scripts fightlog idle ['YYYY-MM-DD']           turns ended with energy and a payable card while 8 HP or more was about to go
//! scripts fightlog pit ['YYYY-MM-DD HH:MM']      the Insatiable's fights, and the Sandpit round by round (E: a Frantic Escape in hand)
//! scripts fightlog artifact ['YYYY-MM-DD HH:MM'] [boss,elite,monster]   Artifact charges on the enemies each round, and when gone
//! scripts fightlog crabs ['YYYY-MM-DD HH:MM']    Crusher and Rocket: which died first and when, then both crabs' HP by round
//! scripts fightlog bosspace ['YYYY-MM-DD HH:MM'] boss HP lost a round, won against lost, and under each value of each setting
//! scripts fightlog powers                        powers no module of the bot names, with their rules text
//! scripts fightlog events                        every event met: how often each option was taken, with the last scores
//! scripts fightlog ancients                      the Ancients' relics: rating, how the runs that held them went, the shift
//! scripts fightlog wiki                          save the game's text for every discovered card and relic to wiki.json
//! ```
//!
//! `load()` returns one record per fight joined to its run in runs.jsonl, for one-off questions.
//!
//! Where the Rust differs in shape from scripts/fightlog.rs:
//! - A fight is a `Fight`: the original's `"died" in f` is `f.died.is_some()`; a regex match of a `combat r` line is a `Combat`
//!   (`group(n)`); the generators `_turns` and `_endings` return lists.
//! - `powers` looked for `"NAME"` in the bot's the original sources beside the script; here in the Rust sources of the checkout the
//!   binary was built from (src/, without the model runs, the scripts and each file's tests).
//! - The log directory is `STS2BOT_STATE` or ~/.local/state/sts2bot/ as before; tests set it per thread with `with_state`.

mod fights;
mod files;
mod game;
mod parse;
#[cfg(test)]
pub(crate) mod tests;
mod turns;
mod values;

use anyhow::Result;

#[cfg(test)]
pub(crate) use files::with_state;
pub(crate) use files::{io_error, log_path, read_jsonl, read_text, state_home};
pub(crate) use values::{upto, Counter};

use super::modelfight::{exit_code, int, out};
use fights::{artifact, bosses, bosspace, costs, crabs, deaths, knobs, pace, rooms, show};
use game::{ancients, events, powers};
use turns::{idle, pit, reads, surprises, unplayed};

/// The usage, printed for no command or an unknown one.
pub(crate) const DOC: &str = "Read the bot's logs fight by fight (needs the bot to have run with -v).

    scripts fightlog bosses [ASCENSION]            win/loss per boss and character
    scripts fightlog costs                         HP cost and deaths per ordinary encounter
    scripts fightlog show 'YYYY-MM-DD HH:MM' [boss,elite,monster]   the first such fight from then on: a line per round, then the plays
    scripts fightlog deaths ['YYYY-MM-DD HH:MM']   the fight each run ended in, from then on
    scripts fightlog knobs ['YYYY-MM-DDTHH:MM']    how runs went under each value of each setting (runs.jsonl only)
    scripts fightlog pace ['YYYY-MM-DD HH:MM']     rounds and enemy HP removed a round in ordinary fights, by act
    scripts fightlog reads                         per card: the damage and Block the planner read against what the play did
    scripts fightlog unplayed [boss,elite,monster] per card: played against left in hand at the end of a turn that could pay for it
    scripts fightlog rooms SETTING ['YYYY-MM-DD HH:MM']   ordinary fights under each value of one setting, by character and act
    scripts fightlog surprises ['YYYY-MM-DD']      turns that cost 3 HP or more beyond the plan, by enemy
    scripts fightlog idle ['YYYY-MM-DD']           turns ended with energy and a payable card while 8 HP or more was about to go
    scripts fightlog pit ['YYYY-MM-DD HH:MM']      the Insatiable's fights, and the Sandpit round by round (E: a Frantic Escape in hand)
    scripts fightlog artifact ['YYYY-MM-DD HH:MM'] [boss,elite,monster]   Artifact charges on the enemies each round, and when gone
    scripts fightlog crabs ['YYYY-MM-DD HH:MM']    Crusher and Rocket: which died first and when, then both crabs' HP by round
    scripts fightlog bosspace ['YYYY-MM-DD HH:MM'] boss HP lost a round, won against lost, and under each value of each setting
    scripts fightlog powers                        powers no module of the bot names, with their rules text
    scripts fightlog events                        every event met: how often each option was taken, with the last scores
    scripts fightlog ancients                      the Ancients' relics: rating, how the runs that held them went, the shift
    scripts fightlog wiki                          save the game's text for every discovered card and relic to wiki.json

`load()` returns one record per fight joined to its run in runs.jsonl, for one-off questions.
";

/// One command of the usage.
fn script(args: &[String]) -> Result<()> {
    let rest: &[String] = if args.is_empty() { &[] } else { &args[1..] };
    let since = rest.first().map_or("", String::as_str);
    let kinds = |i: usize, default: &[&str]| -> Vec<String> {
        match rest.get(i) {
            Some(text) => text.split(',').map(str::to_string).collect(),
            None => default.iter().map(|k| k.to_string()).collect(),
        }
    };
    let usage = || -> Result<()> {
        out!("{DOC}");
        Ok(())
    };
    match args.first().map_or("", String::as_str) {
        "bosses" => bosses(match rest.first() {
            Some(text) => int(text)?,
            None => 0,
        }),
        "unplayed" => unplayed(&kinds(0, &["boss", "elite"])),
        "artifact" => artifact(since, &kinds(1, &["boss", "elite"])),
        "rooms" if !rest.is_empty() => rooms(&rest[0], rest.get(1).map_or("", String::as_str)),
        "show" if !rest.is_empty() => show(&rest[0], &kinds(1, &["boss"])),
        "costs" => costs(),
        "reads" => reads(),
        "powers" => powers(),
        "events" => events(),
        "wiki" => game::wiki_at(15526),
        "ancients" => ancients(),
        "deaths" => deaths(since),
        "knobs" => knobs(since),
        "pace" => pace(since),
        "surprises" => surprises(since),
        "idle" => idle(since),
        "pit" => pit(since),
        "bosspace" => bosspace(since),
        "crabs" => crabs(since),
        _ => usage(),
    }
}

/// `scripts fightlog COMMAND ARGS...`: 0, or 1 with the error on stderr.
pub(crate) fn main(args: Vec<String>) -> i32 {
    exit_code(script(&args))
}
