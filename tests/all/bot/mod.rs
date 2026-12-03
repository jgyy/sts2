//! The bot against fake games: whole runs (`test_loop`), what the first sessions against the real game taught it
//! (`test_lessons`), crash loops and the real HTTP client (`test_client`), and the supervisor (`test_supervisor`).

use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{json, Value};
use sts2bot::base::JsonExt;
use sts2bot::bot::{Bot, BotArgs, BotError, Progress, SharedGame, Threat};
use sts2bot::cards::parse;
use sts2bot::client::{Client, Game, GameUnavailable};
use sts2bot::fight::combat::{self, SimulateArgs};
use sts2bot::games::both::{Popen, Proc};
use sts2bot::logging::{self, Level, Record};
use sts2bot::run::decks;
use sts2bot::run::events::EventOptionValueArgs;
use sts2bot::run::strategy::{self, Memory};
use sts2bot::supervisor::{self, Completed, Supervisor, SupervisorArgs};
use sts2bot::Action;

use crate::support::fake_game::{card, game_impl, with, FakeGame};
use crate::support::helpers::{combat_state, enemy, make_bot, make_bot_kw, FakeClock, DEFEND, STRIKE};

const ICON: &str = "[ironclad_energy_icon.png]";

/// (the original's defaults: hp 60, max_hp 80.)
fn event_value_at(title: &str, text: &str, hp: i64, max_hp: i64) -> f64 {
    strategy::_event_option_value(&json!({"title": title, "description": text}), hp, max_hp, EventOptionValueArgs::default())
}

fn event_value(title: &str, text: &str) -> f64 {
    event_value_at(title, text, 60, 80)
}

fn act(name: &str, params: Value) -> Action {
    (name.to_string(), params)
}

fn shared<G: Game + 'static>(game: G) -> Rc<RefCell<G>> {
    Rc::new(RefCell::new(game))
}

/// A bot whose waits take no time and leave its clock where it is. (`sleep`: the original's default does nothing.)
fn quiet_bot(game: SharedGame, sleep: Option<Box<dyn Fn(f64)>>) -> Bot {
    Bot::new(game, BotArgs { clock: FakeClock::new().clock_fn(), sleep: Some(sleep.unwrap_or_else(|| Box::new(|_| {}))), ..Default::default() })
}

/// A fake game and its bot, stopped at the first fight and back on the main menu, as after a game restart.
fn restarted(game: FakeGame) -> (Rc<RefCell<FakeGame>>, Bot) {
    let game = game.shared();
    let mut bot = make_bot(game.clone());
    while game.borrow().screen != "combat" {
        bot.step().unwrap();
    }
    {
        let mut g = game.borrow_mut();
        (g.saved_screen, g.screen) = ("combat".to_string(), "main".to_string());
    }
    bot.forget(); // (as the supervisor's restart does: bot.run starts from a fresh look)
    (game, bot)
}

/// `with self.assertLogs(logger, level=...) as logs`: what `f` returned and the records at that level or above, as `logs.output`
/// has them (at least one, or the assertion fails).
fn assert_logs<T>(logger: &str, level: Level, f: impl FnOnce() -> T) -> (T, Vec<String>) {
    let (out, records) = logging::capture(f);
    let said: Vec<String> = records.iter().filter(|r: &&Record| r.level >= level && (r.logger == logger || r.logger.starts_with(&format!("{logger}.")))).map(|r| r.output()).collect();
    assert!(!said.is_empty(), "no logs of level {} or higher triggered on {}", level.name(), logger);
    (out, said)
}

/// A game that only shows its profile: `wins` on the win counter, one more from the `late`-th look on (0: never).
struct Wins {
    wins: i64,
    late: i64,
    asked: i64,
}

impl Wins {
    fn new(wins: i64, late: i64) -> Rc<RefCell<Wins>> {
        shared(Wins { wins, late, asked: 0 })
    }
}

impl Game for Wins {
    fn state(&mut self) -> Result<Value, GameUnavailable> {
        panic!("'Wins' object has no attribute 'state'")
    }
    fn act(&mut self, _action: &str, _params: &Value) -> Result<Value, GameUnavailable> {
        panic!("'Wins' object has no attribute 'act'")
    }
    fn profile(&mut self) -> Result<Value, GameUnavailable> {
        self.asked += 1;
        Ok(json!({"total_wins": self.wins + (self.late != 0 && self.asked >= self.late) as i64, "characters": []}))
    }
    fn card(&mut self, _card_id: &str) -> Result<Option<Value>, GameUnavailable> {
        Ok(None)
    }
    fn ping(&mut self) -> bool {
        true
    }
}

mod test_client;
mod test_lessons;
mod test_loop;
mod test_supervisor;
