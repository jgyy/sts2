//! Command line entry point: `sts2bot`.
//!
//! clap reads the command line: the bot's own options, or the subcommand `service` (the systemd unit or launchd agent). As
//! with the original's argparse, the start of a long option stands for it when it names only one (`--verb`), an option
//! given twice keeps its last value, and numbers are read as Python reads them (`base_int`, `base_float`). Help exits with
//! 0, a command line that cannot be read with 2.

use std::cell::RefCell;
use std::convert::Infallible;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::anyhow;
use clap::error::ErrorKind;
use clap::{CommandFactory, Parser, Subcommand};

use crate::bot::{Bot, BotArgs, BotError, SharedGame};
use crate::client::Client;
use crate::logging::{self, Handler, Level, Logger, RotatingFile, Sink};
use crate::proc;
use crate::supervisor::service;
use crate::supervisor::{self, Supervisor, SupervisorArgs, DEFAULT_LAUNCH, FAST_MODES};
use crate::{base, learn, log_error, log_info, log_warning};

static log: Logger = Logger::new("sts2bot");

// (x3 to x6 made no difference while the bot's 0.2 s waits and the mod's 27 ms state builds held up every turn; with both cut, 2026-11-25: x6;
// 2026-11-26, the user: "x16 the speed" (the mod allows up to 20).)
const DEFAULT_TIME_SCALE: f64 = 16.0;
// 2026-12-01, the user: smoother frames, to try the clock at x60, drawn at the screen's 165 a second. The game drew every frame it
// processed, 150-280 a second on one core; drawing only the screen's rate (-1) and processing the rest leaves it several steps
// between two pictures. With the mod's other two changes that day (see McpMod.Pace.cs) frames of 20 ms or more went from 40% of
// the time to 15%. The mod takes a clock up to x100.
const DEFAULT_RENDER_FPS: f64 = -1.0;
/// Where the mod listens by default.
const DEFAULT_PORT: i64 = 15526;

// ---------------------------------------------------------------------------------------------------------------------
// What tests put in the place of the parts of `main` that reach outside it (the original's mock.patch of logging.basicConfig
// and Supervisor).

/// What sets up logging: `logging.basicConfig(level=..., handlers=...)`.
pub type BasicConfig = dyn Fn(Level, Vec<Handler>);
/// What plays with the supervisor made, given `--runs` (None: forever).
pub type Play = dyn Fn(&mut Supervisor, Option<i64>) -> Result<(), BotError>;

/// The stand-ins in force on this thread (None: the real thing). See `patch`.
#[derive(Clone, Default)]
pub struct Hooks {
    /// `logging.basicConfig(level=..., handlers=...)`
    pub basic_config: Option<Rc<BasicConfig>>,
    /// `sup.run(args.runs)`, with the supervisor `main` made
    pub play: Option<Rc<Play>>,
}

thread_local! {
    static HOOKS: RefCell<Hooks> = RefCell::new(Hooks::default());
}

/// Puts the earlier hooks back when dropped.
#[must_use = "the stand-ins end when this is dropped"]
pub struct Patched(Option<Hooks>);

impl Drop for Patched {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            HOOKS.with(|h| *h.borrow_mut() = before);
        }
    }
}

/// Stand-ins on this thread until the guard is dropped: `let _p = cli::patch(|h| h.basic_config = Some(Rc::new(|_, _| {})));`
pub fn patch(change: impl FnOnce(&mut Hooks)) -> Patched {
    let before = HOOKS.with(|h| h.borrow().clone());
    HOOKS.with(|h| change(&mut h.borrow_mut()));
    Patched(Some(before))
}

fn basic_config(level: Level, handlers: Vec<Handler>) {
    match HOOKS.with(|h| h.borrow().basic_config.clone()) {
        Some(hook) => hook(level, handlers),
        None => logging::configure(level, handlers),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Numbers and paths as the original read them (clap value parsers).

/// Digits, with single underscores between them (the original's numbers): the digits alone.
fn digits(s: &str) -> Option<String> {
    let ok = !s.is_empty() && s.split('_').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    ok.then(|| s.replace('_', ""))
}

/// `int(text)`: blanks around it, a sign, digits with single underscores between them (not a number past 64 bits).
pub(crate) fn base_int(text: &str) -> Result<i64, &'static str> {
    let s = base::strip(text);
    let (negative, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let n: i64 = digits(body).and_then(|d| d.parse().ok()).ok_or("not a whole number")?;
    Ok(if negative { -n } else { n })
}

/// `float(text)`: as `base_int`, with a point and an exponent, or inf, infinity and nan in any case.
pub(crate) fn base_float(text: &str) -> Result<f64, &'static str> {
    python_float(text).ok_or("not a number")
}

fn python_float(text: &str) -> Option<f64> {
    let s = base::strip(text);
    let (negative, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let lower = body.to_ascii_lowercase();
    let x = if lower == "inf" || lower == "infinity" {
        f64::INFINITY
    } else if lower == "nan" {
        f64::NAN
    } else {
        // digits[.digits][e[+-]digits], digits on at least one side of the point
        let (mantissa, exponent) = match lower.split_once('e') {
            Some((m, e)) => (m, Some(e)),
            None => (lower.as_str(), None),
        };
        let (whole, fraction) = match mantissa.split_once('.') {
            Some((w, f)) => (w, Some(f)),
            None => (mantissa, None),
        };
        let whole_digits = if whole.is_empty() { Some(String::new()) } else { digits(whole) }?;
        let fraction_digits = match fraction {
            Some("") | None => String::new(),
            Some(f) => digits(f)?,
        };
        if whole_digits.is_empty() && fraction_digits.is_empty() {
            return None;
        }
        let mut plain = format!("{whole_digits}.{fraction_digits}0");
        if let Some(e) = exponent {
            let (sign, e) = match e.strip_prefix('-') {
                Some(rest) => ("-", rest),
                None => ("", e.strip_prefix('+').unwrap_or(e)),
            };
            plain.push_str(&format!("e{sign}{}", digits(e)?));
        }
        plain.parse::<f64>().ok()?
    };
    Some(if negative { -x } else { x })
}

/// `Path(text)`: doubled and trailing slashes and "." parts taken out, "." for nothing (never an error: a `Result` for clap).
pub(crate) fn base_path(text: &str) -> Result<PathBuf, Infallible> {
    let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    let root = if text.starts_with("//") && !text.starts_with("///") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let joined = format!("{root}{}", parts.join("/"));
    Ok(PathBuf::from(if joined.is_empty() { "." } else { &joined }))
}

// ---------------------------------------------------------------------------------------------------------------------
// The command line.

/// Plays Slay the Spire 2 nonstop through the STS2_MCP mod.
#[derive(Debug, Parser)]
#[command(name = "sts2bot", infer_long_args = true, args_override_self = true, args_conflicts_with_subcommands = true, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    #[command(flatten)]
    args: Args,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Install, start, stop, enable or disable the bot's background service (Linux: systemd; a Mac: launchd).
    Service(service::ServiceArgs),
}

/// The bot's own options (the original's argparse Namespace).
#[derive(Clone, Debug, PartialEq, clap::Args)]
struct Args {
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    /// where the mod listens (default: 15526)
    #[arg(long, value_parser = base_int, allow_negative_numbers = true)]
    port: Option<i64>,
    /// "auto" and "random" play a character with the lowest ascension unlocked (drawn at random among those on that level),
    /// always at the highest ascension it has unlocked; or a character id (e.g. IRONCLAD), or "cycle" over unlocked ones
    /// (default: auto)
    #[arg(long, default_value = "auto", hide_default_value = true)]
    character: String,
    /// play only the standard game at this ascension (or the highest unlocked below it), the characters taking turns
    /// (default: climb, every run at the highest ascension unlocked, Blitz and Dread in their turn)
    #[arg(long, value_name = "LEVEL", value_parser = base_int, allow_negative_numbers = true)]
    ascension: Option<i64>,
    /// stop after this many runs (default: never stop)
    #[arg(long, value_parser = base_int, allow_negative_numbers = true)]
    runs: Option<i64>,
    /// with --character auto: play this character until it has earned all of its own epochs, then carry on as usual
    #[arg(long, value_name = "CHARACTER")]
    first: Option<String>,
    /// always play with the default settings instead of trying variations and learning from the results
    #[arg(long)]
    no_tuning: bool,
    /// never start or kill the game; only play when it is up
    #[arg(long)]
    no_launch: bool,
    // (a value may start with "-": "-x y" was a launch command to argparse, which took a word with a blank for a value)
    #[arg(long, allow_hyphen_values = true, help = format!("command that starts the game (default: {})", base::str_repr(&DEFAULT_LAUNCH())))]
    launch_cmd: Option<String>,
    /// game animation speed, set through the mod each time the bot connects; "keep" leaves the setting alone (default:
    /// instant, the fastest)
    #[arg(long, default_value = "instant", default_value_if("mouse", "true", "fast"), value_parser = clap::builder::PossibleValuesParser::new(FAST_MODES.into_iter().chain(["keep"])), hide_default_value = true)]
    fast_mode: String,
    /// show a mouse pointer clicking and dragging as a person would; the game then runs at its own speed
    /// (--time-scale 1, --fast-mode fast) unless those are given
    #[arg(long)]
    mouse: bool,
    /// play unseen and silent: the game the bot starts runs inside an off-screen gamescope, and is closed when the bot stops
    #[arg(long, conflicts_with = "mouse")]
    headless: bool,
    /// keep the game's normal window and graphics (default: maximised window, no anti-aliasing, uncapped frame rate)
    #[arg(long)]
    full_graphics: bool,
    /// shrink the game window to 960x540 instead of full screen
    #[arg(long)]
    small_window: bool,
    /// a maximised window instead of full screen
    #[arg(long)]
    windowed: bool,
    #[arg(long, default_value_t = DEFAULT_TIME_SCALE, default_value_if("mouse", "true", "1"), value_parser = base_float, allow_negative_numbers = true, hide_default_value = true,
          help = format!("how many times faster the game's clock runs, set through the mod for the session (default: {}; 1 leaves it alone)", base::float_g(DEFAULT_TIME_SCALE)))]
    time_scale: f64,
    /// frames Slay the Spire 2 draws a second; the frames between are processed without drawing, which keeps a fast clock
    /// smooth (default: the screen's refresh rate; 0 draws every frame)
    #[arg(long, value_name = "FPS", default_value_t = DEFAULT_RENDER_FPS, value_parser = base_float, allow_negative_numbers = true, hide_default_value = true)]
    render_fps: f64,
    /// seconds without any change before the game is restarted
    #[arg(long, default_value_t = 300.0, value_parser = base_float, allow_negative_numbers = true)]
    stuck_timeout: f64,
    /// seconds between state polls when there is nothing to do (0.2 until 2026-11-26)
    #[arg(long, default_value_t = 0.08, value_parser = base_float, allow_negative_numbers = true)]
    poll: f64,
    /// logs and run history (default: ~/.local/state/sts2bot)
    #[arg(long, value_parser = base_path)]
    log_dir: Option<PathBuf>,
    /// log every action
    #[arg(short, long)]
    verbose: bool,
}

/// `sts2bot ARGV`, read.
fn parse(argv: &[String]) -> Result<Cli, clap::Error> {
    Cli::try_parse_from(std::iter::once("sts2bot").chain(argv.iter().map(String::as_str)))
}

/// A command line clap read but the bot refuses: clap's usage error (exit code 2).
fn usage_error(kind: ErrorKind, message: String) -> anyhow::Error {
    Cli::command().error(kind, message).into()
}

/// Where the logs and the run history go by default.
pub(crate) fn default_log_dir() -> PathBuf {
    let base = supervisor::environ_or("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| supervisor::home().join(".local").join("state"));
    base.join("sts2bot")
}

/// Frames Slay the Spire 2 draws a second with `--headless` (nobody sees them: spare the graphics card).
const HEADLESS_RENDER_FPS: f64 = 30.0;

/// `--headless`: the command run inside a gamescope that shows nothing, with no sound. (gamescope's own 60 Hz held Slay the
/// Spire 2 to 60 frames a second, too few for the fast clock. Its Vulkan layer is off: when the game was told to quit it put
/// up a dialog nobody could see or close. Silence: our mod holds FMOD's volume at zero and Godot's audio goes to its dummy
/// driver.)
fn hidden(cmd: &str) -> String {
    format!("gamescope --backend headless -W 1920 -H 1080 -r 240 -- env ENABLE_GAMESCOPE_WSI=0 STS2BOT_MUTE=1 {cmd} --audio-driver Dummy")
}

/// `args`: the command line after the program's name (the original's `sys.argv[1:]`). Returns the exit code: clap's for
/// help (0) and a command line it could not read (2), 1 for an error that ended the program (said on stderr).
pub fn main(args: Vec<String>) -> i32 {
    match try_main(args) {
        Ok(code) => code,
        Err(e) => match e.downcast_ref::<clap::Error>() {
            Some(usage) => {
                // (as argparse's `_print_message`: a closed stdout or stderr is not an error)
                let _ = usage.print();
                usage.exit_code()
            }
            None => {
                eprintln!("{e}");
                1
            }
        },
    }
}

/// `main`, with what made the program leave early (a clap error for help and usage) handed back instead of printed.
pub(crate) fn try_main(raw: Vec<String>) -> anyhow::Result<i32> {
    let cli = parse(&raw)?;
    let mut args = match cli.command {
        Some(Command::Service(service)) => return service::run(&service), // no bot
        None => cli.args,
    };
    if args.headless && !supervisor::platform().can_run_unseen() {
        return Err(usage_error(ErrorKind::ArgumentConflict, "--headless needs gamescope, which only runs on Linux: on this system the game cannot be hidden".to_string()));
    }
    learn::update_knobs(&learn::defaults()); // (with tuning, each run then draws its own from learn's choices)
    let port = args.port.filter(|p| *p != 0).unwrap_or(DEFAULT_PORT);
    args.port = Some(port);
    let Ok(port16) = u16::try_from(port) else {
        // (the original took any number and then never reached the game)
        return Err(usage_error(ErrorKind::ValueValidation, format!("invalid value '{port}' for '--port <PORT>': no such port")));
    };
    let log_dir = args.log_dir.clone().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(default_log_dir);
    args.log_dir = Some(log_dir.clone());

    std::fs::create_dir_all(&log_dir).map_err(|e| anyhow!(supervisor::os_error(&e, &log_dir.to_string_lossy())))?;
    // bot.log keeps its format (the analysis scripts read it); the terminal and the journal also say which game a line is from.
    let screen = Handler { sink: Sink::Stderr, level: Level::Debug, format: "%(datetime)s sts2 %(levelname)s %(message)s".to_string() };
    // (A run takes about three minutes now: 5 MB held under half an hour of play, and the log reports read whole sessions.)
    let bot_log = log_dir.join("bot.log");
    let file = RotatingFile::new(&bot_log, 20_000_000, 8).map_err(|e| anyhow!(supervisor::os_error(&e, &bot_log.to_string_lossy())))?;
    let file = Handler { sink: Sink::File(file), level: Level::Debug, format: "%(datetime)s %(levelname)s %(message)s".to_string() };
    // (as launchd's agent, what the bot prints would fill service.log, which nothing rotates: bot.log has it all)
    let handlers = if service::under_launchd() { vec![file] } else { vec![screen, file] };
    basic_config(if args.verbose { Level::Debug } else { Level::Info }, handlers);
    if service::under_launchd() {
        if let Err(e) = service::keep_awake() {
            log_warning!(log, "could not keep the Mac awake: {}", supervisor::os_error(&e, "caffeinate"));
        }
    }

    let client: SharedGame = Rc::new(RefCell::new(Client::new(&args.host, port16, 15.0)));
    let launch_cmd = args.launch_cmd.clone().filter(|c| !c.is_empty()).unwrap_or_else(DEFAULT_LAUNCH);
    let launch_cmd = if args.headless { hidden(&launch_cmd) } else { launch_cmd };
    let character = match &args.first {
        Some(first) if !first.is_empty() && args.character.to_lowercase() == "auto" => format!("auto:{first}"),
        _ => args.character.clone(),
    };
    let mut bot = Bot::new(Rc::clone(&client), BotArgs { character, ascension: args.ascension, log_dir: Some(log_dir.clone()), poll: args.poll, stuck_timeout: args.stuck_timeout, tune: !args.no_tuning, ..Default::default() });
    if !args.mouse {
        // (at the game's own speed, --mouse, the bot's gentler waits stay)
        // The game now runs 1,500-2,300 frames a second (McpMod.Pace.cs) and answers within one, and what used to bring it down
        // under quick asking is guarded in the mod (McpMod.CrashGuards.cs). So the waits made for a game at 60-200 frames are cut
        // (2026-12-01, the user: "help edit the bot script to be even faster"): before each look for what an action did 0.03 ->
        // 0.008 s, between looks in an enemy's turn 0.08 -> 0.02, after leaving a room 0.1 -> 0.03 and while it loads 0.06 -> 0.03,
        // after ticking a card of a grid 0.3 -> 0.03 (five of twenty took 1.5 s).
        (bot.change_poll, bot.fight_poll, bot.room_pause, bot.room_poll, bot.quiet_settle) = (0.008, 0.02, 0.03, 0.03, 0.03);
    }
    let mut sup = Supervisor::new(
        bot,
        client,
        SupervisorArgs {
            launch_cmd,
            manage_game: !args.no_launch,
            fast_mode: if args.fast_mode == "keep" { None } else { Some(args.fast_mode.clone()) },
            light_graphics: !args.full_graphics,
            small_window: args.small_window,
            fullscreen: !args.windowed,
            time_scale: args.time_scale,
            render_fps: match args.render_fps {
                _ if args.full_graphics => 0.0,
                fps if args.headless && fps < 0.0 => HEADLESS_RENDER_FPS,
                fps => fps,
            },
            mouse: Some(args.mouse),
            ..Default::default()
        },
    );
    log_info!(log, "playing Slay the Spire 2; logs and run history in {}", log_dir.display());
    // (Ctrl+C ends the play; what it interrupted is not told apart)
    let played = match HOOKS.with(|h| h.borrow().play.clone()) {
        Some(hook) => hook(&mut sup, args.runs),
        None => {
            let _ctrl_c = proc::CtrlC::new();
            sup.run(args.runs)
        }
    };
    // (an unseen game left running could be neither seen nor closed; Slay the Spire 2 may hang on being asked to quit, so the
    // kill that follows the asking must not be cut short)
    if args.headless && !args.no_launch {
        proc::finish_up();
        if let Err(e) = sup.host.kill() {
            log_warning!(log, "could not close the hidden game: {}", e);
        }
    }
    // (anything else, such as a game that cannot be started or stopped, ends the bot with exit code 1: systemd starts it again)
    let failed = match played {
        Ok(()) | Err(BotError::Interrupted(_)) => None,
        Err(e) => Some(e),
    };
    if let Some(e) = &failed {
        log_error!(log, "stopping: {}", e);
    }
    log_info!(log, "stopped after {} runs ({} wins)", sup.bot.runs_finished, sup.bot.wins);
    Ok(if failed.is_some() { 1 } else { 0 })
}

#[cfg(test)]
mod tests;
