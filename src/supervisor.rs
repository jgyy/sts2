//! Keeps the game and the bot alive around the clock: launches the game, waits for its bridge mod, plays, and restarts it
//! when it crashes, freezes or the bot gets stuck. What is particular to a game is its host (`Sts2Host` here, `games::sts1::launch::host::Sts1Host`).
//!
//! Everything this module asks of the machine goes through the seams (`seams`: `patch(|s| ...)` puts stand-ins in place per
//! thread); what it does to Slay the Spire 2 itself is in `sts2`.

#![allow(non_snake_case, non_upper_case_globals)]

/// The stand-in for `name` in force on this thread, if any (an `Option<Rc<RefCell<dyn FnMut ...>>>`).
macro_rules! seam {
    ($name:ident) => {
        $crate::supervisor::seams::SEAMS.with(|s| s.borrow().$name.clone())
    };
}

/// Returns what the stand-in for `name` returns, when one is in place (`=> value`: returns that after calling it).
macro_rules! stand_in {
    ($name:ident($($arg:expr),*)) => {
        if let Some(f) = seam!($name) { return (f.borrow_mut())($($arg),*); }
    };
    ($name:ident($($arg:expr),*) => $ret:expr) => {
        if let Some(f) = seam!($name) { (f.borrow_mut())($($arg),*); return $ret; }
    };
}

mod seams;
pub mod service;
mod sts2;

use std::rc::Rc;

use crate::bot::{Bot, BotError, Progress, SharedGame};
use crate::logging::Logger;
use crate::{log_error, log_info, log_warning};

pub use crate::games::both::KeyboardInterrupt;
pub use seams::*;
pub use sts2::*;

static log: Logger = Logger::new("sts2bot.supervisor");

/// What the supervisor needs to know about a game (the original's hosts were two classes with the same methods).
pub trait Host {
    /// The game's title, for the log.
    fn name(&self) -> &'static str;
    /// the bridge mod can be rebuilt by the supervisor
    fn heals_mod(&self) -> bool;
    /// A live game process exists (Err: the processes could not be listed).
    fn running(&self) -> Result<bool, BotError>;
    /// Start the game with this launch command.
    fn launch(&self, cmd: &str) -> Result<(), BotError>;
    /// Kill the game.
    fn kill(&self) -> Result<(), BotError>;
    /// The game files changed since the mod was last built.
    fn mod_is_stale(&self) -> bool;
    /// Build and install the mod; true on success.
    fn rebuild_mod(&self) -> bool;
    /// Why the game refused the mod, from a log written since `since` (a `time()`; None: it did not).
    /// (the original's default: `since=0.0`.)
    fn mod_load_error(&self, since: f64) -> Option<String>;
    /// True if the game came up (since `since`) without the Steam client it needs.
    /// (the original's default: `since=0.0`.)
    fn missing_steam(&self, since: f64) -> bool;
    /// What to check when the mod never answers, for the log.
    fn no_api_hint(&self) -> String;
    /// Session settings, sent each time the bot (re)connects.
    fn configure(&self, sup: &mut Supervisor) -> Result<(), BotError>;
    /// Seconds the game's process has run (None: not known), so that a bot started later still sees how old the game is.
    fn age(&self) -> Option<f64> {
        None
    }
}

crate::defaults! {
    /// The keyword arguments of `Supervisor(bot, client, ...)`, with the original's defaults.
    pub struct SupervisorArgs {
        /// (None: `Sts2Host`)
        pub host: Option<Rc<dyn Host>>,
        /// the command that starts the game
        pub launch_cmd: String = DEFAULT_LAUNCH(),
        /// start the game (and restart it) ourselves; false: wait for it to be started
        pub manage_game: bool = true,
        /// (None: left as the game has it)
        pub fast_mode: Option<String> = Some("instant".to_string()),
        /// cheap frames: no anti-aliasing, an uncapped frame rate
        pub light_graphics: bool = true,
        /// a small window rather than a maximised one or the full screen
        pub small_window: bool,
        /// the full screen rather than a maximised window
        pub fullscreen: bool = true,
        /// how many times faster the game's clock runs (1: as it is)
        pub time_scale: f64 = 1.0,
        /// frames drawn a second (0: every frame the game processes; negative: the screen's refresh rate)
        pub render_fps: f64,
        /// the bridge mod's mouse pointer on or off (None: not asked)
        pub mouse: Option<bool>,
        /// seconds a launched game has to bring its mod up
        pub boot_timeout: f64 = 240.0,
        /// seconds a game that stops answering has before it is restarted
        pub outage_grace: f64 = 45.0,
        /// rebuild the mod when the game rejects it or the game files changed
        pub heal_mod: bool = true,
    }
}

/// The bot and its game, kept going (see the module's doc). The settings are `SupervisorArgs`'s.
pub struct Supervisor {
    /// the bot that plays
    pub bot: Bot,
    /// the game it plays, shared with the bot
    pub client: SharedGame,
    /// what is particular to the game
    pub host: Rc<dyn Host>,
    /// the command that starts the game
    pub launch_cmd: String,
    /// start the game (and restart it) ourselves
    pub manage_game: bool,
    /// the animation speed asked for (None: as the game has it)
    pub fast_mode: Option<String>,
    /// cheap frames
    pub light_graphics: bool,
    /// a small window
    pub small_window: bool,
    /// the full screen
    pub fullscreen: bool,
    /// how many times faster the game's clock runs
    pub time_scale: f64,
    /// frames drawn a second (0: all; negative: the screen's rate)
    pub render_fps: f64,
    /// the bridge mod's mouse pointer on or off (None: not asked)
    pub mouse: Option<bool>,
    /// seconds a launched game has to bring its mod up
    pub boot_timeout: f64,
    /// seconds a game that stops answering has before it is restarted
    pub outage_grace: f64,
    /// rebuild the mod when needed (only for a game we manage, with a host that can)
    pub heal_mod: bool,
    restarts: i64,
    _last_stuck_at: Option<Progress>,
    /// outages during which the ping still answered: (when the first of them began, when the last one ended)
    _deaf: Option<(f64, f64)>,
    _mod_retry_at: f64,          // no rebuild attempts before this (after a failed build)
    _crash_at: Option<Progress>, // where the bot was when the game last crashed
    _crash_repeats: i64,
    _mod_backoff: f64,
}

impl Supervisor {
    /// `Supervisor(bot, client, *, host=None, launch_cmd=DEFAULT_LAUNCH, manage_game=True, fast_mode="instant", light_graphics=True,
    /// small_window=False, fullscreen=True, time_scale=1.0, boot_timeout=240.0, outage_grace=45.0, heal_mod=True)`.
    pub fn new(bot: Bot, client: SharedGame, args: SupervisorArgs) -> Supervisor {
        let SupervisorArgs { host, launch_cmd, manage_game, fast_mode, light_graphics, small_window, fullscreen, time_scale, render_fps, mouse, boot_timeout, outage_grace, heal_mod } = args;
        let host: Rc<dyn Host> = host.unwrap_or_else(|| Rc::new(Sts2Host));
        let heal_mod = heal_mod && manage_game && host.heals_mod();
        Supervisor {
            bot,
            client,
            host,
            launch_cmd,
            manage_game,
            fast_mode,
            light_graphics,
            small_window,
            fullscreen,
            time_scale,
            render_fps,
            mouse,
            boot_timeout,
            outage_grace,
            heal_mod,
            restarts: 0,
            _last_stuck_at: None,
            _deaf: None,
            _mod_retry_at: 0.0,
            _crash_at: None,
            _crash_repeats: 0,
            _mod_backoff: 300.0,
        }
    }

    fn ping(&self) -> bool {
        self.client.borrow_mut().ping()
    }

    /// Wait for the mod to answer. With `launched_at`, give up as soon as the game's log shows it refused the mod.
    fn _wait_for_api(&mut self, timeout: f64, launched_at: Option<f64>) -> Result<bool, BotError> {
        let started = monotonic();
        let deadline = started + timeout;
        while monotonic() < deadline {
            if self.ping() {
                return Ok(true);
            }
            if let Some(at) = launched_at {
                if self.host.mod_load_error(at).is_some_and(|why| !why.is_empty()) {
                    return Ok(false);
                }
            }
            if self.manage_game && monotonic() - started > 10.0 {
                if !self.host.running()? {
                    return Ok(false); // it died: no point waiting out the timeout
                }
                if self.host.missing_steam(launched_at.unwrap_or(0.0)) {
                    return Ok(false);
                }
            }
            sleep(2.0)?;
        }
        Ok(false)
    }

    /// Rebuild the mod, at most once per back-off period while it keeps failing.
    fn _rebuild_mod(&mut self) -> bool {
        if monotonic() < self._mod_retry_at {
            return false;
        }
        if self.host.rebuild_mod() {
            (self._mod_retry_at, self._mod_backoff) = (0.0, 300.0);
            return true;
        }
        self._mod_retry_at = monotonic() + self._mod_backoff;
        log_error!(log, "will try to rebuild the mod again in {:.0} minutes", self._mod_backoff / 60.0);
        self._mod_backoff = (self._mod_backoff * 2.0).min(3600.0);
        false
    }

    /// Block until the bridge mod answers, (re)launching the game as needed.
    pub fn ensure_game(&mut self) -> Result<(), BotError> {
        let mut backoff = 10.0;
        loop {
            if self.ping() {
                return Ok(());
            }
            if !self.manage_game {
                log_info!(log, "waiting for the game (start it yourself; --no-launch is set)");
                self._wait_for_api(60.0, None)?;
                continue;
            }
            let mut launched_at: Option<f64> = None;
            if !self.host.running()? {
                if self.heal_mod && self.host.mod_is_stale() {
                    log_warning!(log, "the game files changed since the bridge mod was built (game update?)");
                    self._rebuild_mod();
                }
                launched_at = Some(time() - 1.0);
                self.host.launch(&self.launch_cmd)?;
            }
            if self._wait_for_api(self.boot_timeout, if self.heal_mod { launched_at } else { None })? {
                log_info!(log, "game is up");
                return Ok(());
            }
            let since = launched_at.unwrap_or(0.0);
            if let Some(why) = self.host.mod_load_error(since).filter(|why| !why.is_empty()) {
                log_error!(log, "the game did not load the bridge mod: {}", why);
                self.host.kill()?;
                if self.heal_mod && self._rebuild_mod() {
                    backoff = 10.0;
                    continue; // relaunch straight away with the fresh build
                }
                // Nothing more to try until the mod is fixed or the game updates again.
                let wait = if self.heal_mod {
                    let until = self._mod_retry_at - monotonic();
                    if until > backoff {
                        until
                    } else {
                        backoff
                    }
                } else {
                    backoff
                };
                let capped = if 3600.0 < wait { 3600.0 } else { wait };
                sleep(if capped > 1.0 { capped } else { 1.0 })?;
                backoff = (backoff * 2.0_f64).min(300.0);
                continue;
            }
            if !self.host.running()? {
                log_error!(log, "the game exited before the bot API came up; starting it again");
            } else if self.host.missing_steam(since) {
                log_error!(log, "the game was started without Steam; restarting it with Steam running");
            } else {
                log_error!(log, "game did not expose the bot API within {:.0}s. {} Restarting the game.", self.boot_timeout, self.host.no_api_hint());
            }
            self.host.kill()?;
            sleep(backoff)?;
            backoff = (backoff * 2.0_f64).min(300.0);
        }
    }

    /// Break a crash loop: the game reloads the room it crashed in, so the bot avoids what it asked last (slowly, the second time),
    /// and the run is abandoned at the third crash in one place with nothing else to try, at the fifth in any case.
    pub fn _note_crash(&mut self) {
        let at = self.bot.progress();
        self._crash_repeats = if Some(&at) == self._crash_at.as_ref() { self._crash_repeats + 1 } else { 0 };
        self._crash_at = Some(at.clone());
        let another_way = self.bot.note_crash();
        if self._crash_repeats >= 4 || (self._crash_repeats >= 2 && !another_way) {
            log_warning!(log, "the game keeps crashing at {}; the run will be abandoned", at);
            self.bot.abandon_next = true;
            self._crash_repeats = 0;
        } else if self._crash_repeats >= 1 {
            log_warning!(log, "the game crashed again at {}; playing that room slowly", at);
            (self.bot.careful_until, self.bot.careful_at) = (self.bot.clock() + 120.0, Some(at));
        }
    }

    /// Count a restart and say why; kill the game if we manage it (the next `ensure_game` starts it again).
    fn restart_game(&mut self, why: &str) -> Result<(), BotError> {
        self.restarts += 1;
        log_warning!(log, "restart #{}: {}", self.restarts, why);
        if self.manage_game {
            self.host.kill()?;
            sleep(3.0)?;
        }
        Ok(())
    }

    /// Play until `max_runs` runs have finished (forever if None). Err: we were told to stop (`BotError::Interrupted`, the
    /// original's KeyboardInterrupt), or the machine failed us (`BotError::System`: a game that cannot be started or stopped).
    pub fn run(&mut self, max_runs: Option<i64>) -> Result<(), BotError> {
        while max_runs.is_none_or(|max_runs| self.bot.runs_finished < max_runs) {
            self.ensure_game()?;
            let age = std::time::Duration::from_secs_f64(self.host.age().unwrap_or(0.0));
            self.bot.game_up.get_or_insert_with(|| std::time::Instant::now().checked_sub(age).unwrap_or_else(std::time::Instant::now));
            let host = Rc::clone(&self.host);
            let played = match host.configure(self) {
                Ok(()) => match seam!(bot_run) {
                    Some(f) => (f.borrow_mut())(&mut self.bot, max_runs),
                    None => self.bot.run(max_runs),
                },
                Err(e) => Err(e),
            };
            match played {
                Ok(()) if self.bot.refresh_now => {
                    (self.bot.refresh_now, self.bot.game_up) = (false, None);
                    self.restart_game(&format!("a fresh game after {:.0} minutes", self.bot.refresh_after / 60.0))?;
                }
                Ok(()) => {}
                Err(e @ (BotError::Interrupted(_) | BotError::System(_))) => return Err(e),
                Err(BotError::GameUnavailable(e)) => {
                    log_warning!(log, "lost contact with the game: {}", e);
                    if self.manage_game && !self.host.running()? {
                        self._note_crash();
                        self.restart_game("the game crashed")?; // no point waiting for a dead process
                        continue;
                    }
                    if self._wait_for_api(self.outage_grace, None)? {
                        // The mod's ping is answered off the game's main thread: a game spinning in a loop still answers it and
                        // nothing else (2026-11-28: 25 minutes of this at one card of a Vantom fight). Outages that follow one
                        // another for longer than the grace are a hang: restart as after a crash, and avoid what was asked last.
                        let now = monotonic();
                        let since = match self._deaf {
                            Some((since, last)) if now - last < self.outage_grace + 30.0 => since,
                            _ => now,
                        };
                        self._deaf = Some((since, now));
                        if !self.manage_game || now - since < self.outage_grace {
                            continue;
                        }
                        self._deaf = None;
                        self._note_crash();
                        self.restart_game("the game answers pings but nothing else (hung)")?;
                        continue;
                    }
                    self.restart_game("game stopped answering")?;
                }
                Err(BotError::Stuck(e)) => {
                    let at = self.bot.progress();
                    if Some(&at) == self._last_stuck_at.as_ref() {
                        log_warning!(log, "stuck twice at {}; the run will be abandoned", at);
                        self.bot.abandon_next = true;
                    }
                    self._last_stuck_at = Some(at);
                    if !self.manage_game {
                        log_error!(log, "{} (not restarting: --no-launch is set)", e);
                        sleep(30.0)?;
                    }
                    self.restart_game(&e.to_string())?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
