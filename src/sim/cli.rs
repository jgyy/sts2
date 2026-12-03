//! `sim`: play model runs, report on them, or print a digest of every decision.
//!
//! ```text
//!     sim run --game sts1 --character IRONCLAD --runs 1000 --jobs 4 --out sim-runs.jsonl
//!     sim run --game sts2 --character all --runs 1000 --vary      # each run draws its own value of every setting
//!     sim report sim-runs.jsonl [--md docs/strategy/simulation.md]
//!     sim trace --game sts1 --runs 2                             # one hash per character: changes iff a decision does
//!     sim prior sts2.jsonl sts1.jsonl --out src/run/model_cards.json   # the card table `model_lean` weighs in
//!     sim prior runs.jsonl --onto src/run/model_cards.json --out new.json  # ... plus what runs that played it still say
//!     sim run --game sts2 --vary --only model_table,caution --alt-cards new.json   # two tables (and caution) drawn per run
//!     sim run --game sts1 --vary --only caution,belt_spare --grid caution=1,1.35       # ... caution from these two values only
//! ```
//!
//! clap reads the command line (a subcommand and its options, the start of a long option for it as with argparse); `sim run`
//! shows its progress on stderr with --out.
//!
//! How this differs from the original: the worker processes of `sim run` (`multiprocessing.Pool`) are threads, each
//! with its own game, settings and card table; a setting's value is kept as the JSON number it was given as
//! (`--settings` and `model_table` may be whole numbers, and a run's line prints them as the original does).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Instant;

use anyhow::{anyhow, bail};
use clap::{Parser, Subcommand};
use indexmap::IndexMap;
use indicatif::{ProgressBar, ProgressStyle};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::base::{self, JsonExt, Random};
use crate::cards::key_of;
use crate::cli::{base_float, base_int};
use crate::games;
use crate::learn;
use crate::logging;
use crate::sim::content::{self, Content};
use crate::sim::report;
use crate::sim::run::Run;

/// The settings tried with --vary: the bot's own choices (learn.CHOICES) and a value on either side where that is cheap.
fn grid_default() -> IndexMap<String, Vec<Value>> {
    let rows: [(&str, &[f64]); 14] = [
        ("caution", &[0.75, 1.0, 1.35]),
        ("elite_worth", &[0.8, 2.5, 6.0]),
        ("upgrade_worth", &[1.3, 2.5, 4.0]),
        ("pickiness", &[-1.0, 0.0, 1.0]),
        ("crowd", &[0.0, 0.3, 0.6]),
        ("punch", &[0.9, 2.7]),
        ("weak_want", &[0.0, 1.0]),
        ("free_lean", &[0.0, 1.0]),
        ("attack_room", &[3.0, 99.0]),
        ("block_want", &[0.0, 1.5]),
        ("cards_first", &[0.0, 1.0]),
        ("debuff_worth", &[1.0, 2.0, 3.0]),
        ("model_lean", &[0.0, 1.0, 2.0]),
        ("belt_spare", &[0.0, 1.0]), // a full belt is a reason to drink in a hallway fight (round 5: 0 in Slay the Spire 2, 1 in the first game)
    ];
    rows.iter().map(|(k, v)| (k.to_string(), v.iter().map(|x| json!(x)).collect())).collect()
}

/// model_table setting -> the card table learn::model_shift reads (1, 2, ...: --alt-cards).
type Tables = IndexMap<i64, Arc<Value>>;

thread_local! {
    static PANIC: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

/// The game's content, with the game made the one being played (on this thread).
///
/// # Panics
/// For a game that is not one of `games::GAMES`: a caller's mistake (the command line takes no other).
pub fn content(game: &str) -> Rc<Content> {
    if let Err(unknown) = games::select(game) {
        panic!("{unknown}");
    }
    content::content(game)
}

/// One seeded run as `sim trace` plays it (`Run(content(game), character, seed, knobs, ascension).play()`):
/// the digest of every decision, and the run's result (an error for a character the game does not have).
pub fn trace_run(game: &str, character: &str, seed: i64, ascension: i64, knobs: &IndexMap<String, f64>) -> anyhow::Result<(Vec<String>, Value)> {
    crate::logging::disable(Some(crate::logging::Level::Critical));
    let made = Run::new(&content(game), character, seed, Some(knobs), ascension);
    let played = made.map(|mut run| (run.play(), std::mem::take(&mut run.digest)));
    crate::logging::disable(None);
    let (result, digest) = played?;
    Ok((digest, result))
}

/// One run of `sim run`: (game, character, seed, knobs, ascension).
type Job = (String, String, i64, Map<String, Value>, i64);

/// A name in capitals is a constant of the planner (`--set WARP_CUT=0`), not one of the bot's settings.
fn is_constant(name: &str) -> bool {
    name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// A run's settings as the bot reads them (numbers).
fn floats(knobs: &Map<String, Value>) -> IndexMap<String, f64> {
    knobs.iter().filter(|(k, _)| !is_constant(k)).map(|(k, v)| (k.clone(), v.float())).collect()
}

/// `_job(args)`: the run's result, or what went wrong in it (`tables`: the original's TABLES, which its workers inherit).
/// Err for a run that cannot start (a card table or a constant that is not there), which ends the batch as the
/// original's exception did.
fn job(args: &Job, tables: &Tables) -> anyhow::Result<Value> {
    let (game, character, seed, knobs, asc) = args;
    logging::disable(Some(logging::Level::Critical));
    if !tables.is_empty() {
        let n = knobs.get("model_table").map_or(0, |v| base::trunc(v.float()));
        learn::set_model_shared(Some(tables.get(&n).ok_or_else(|| anyhow!("KeyError: {n}"))?.clone()));
    }
    for (name, value) in knobs.iter().filter(|(k, _)| is_constant(k)) {
        // (for this worker thread from now on: every run of a batch names the same constants)
        let set = crate::fight::bosses::eruption::set_tunable(name, value.float())
            || crate::fight::bosses::closing::set_tunable(name, value.float())
            || crate::fight::fool::sadness::set_tunable(name, value.float())
            || crate::run::strategy::set_tunable(name, value.float())
            || crate::scripts::modelfight::setting(name, value.float()).is_ok();
        if !set {
            bail!("{name} is not a constant that can be set by name");
        }
    }
    let played = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Run::new(&content(game), character, *seed, Some(&floats(knobs)), *asc).map(|mut run| run.play())));
    let failed = |message: String, place: String| json!({"game": game, "character": character, "seed": seed, "knobs": knobs, "error": message, "trace": place});
    Ok(match played {
        Ok(Err(e)) => failed(e.to_string(), String::new()),
        Ok(Ok(mut result)) => {
            // (the settings as they were given: a whole number stays one)
            result["knobs"] = Value::Object(knobs.clone());
            if let Some(lean) = knobs.get("model_lean") {
                result["model_lean"] = lean.clone();
            }
            result
        }
        Err(payload) => {
            // a model bug must not end a thousand-run batch: it is counted and reported instead
            let (message, place) = PANIC.with(|p| p.borrow_mut().take()).unwrap_or_else(|| {
                let text = payload.downcast_ref::<String>().cloned().or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
                (text, String::new())
            });
            failed(message, place)
        }
    })
}

/// `knobs_for(seed, vary)`: the run's own value of every setting in `grid`.
fn knobs_for(seed: i64, vary: bool, grid: &IndexMap<String, Vec<Value>>) -> Map<String, Value> {
    if !vary {
        return Map::new();
    }
    let mut rng = Random::new(seed as i128 * 7919 + 17);
    grid.iter().map(|(k, v)| (k.clone(), rng.choice(v).clone())).collect()
}

/// `NAME=VALUE`, split at its first "=".
fn name_value(item: &str) -> anyhow::Result<(&str, &str)> {
    item.split_once('=').ok_or_else(|| anyhow!("ValueError: not enough values to unpack (expected 2, got 1): {item}"))
}

/// Settings given on the command line (--set NAME=VALUE) and, per character, in a JSON file (--settings).
fn fixed(a: &RunArgs, character: &str) -> anyhow::Result<Map<String, Value>> {
    let mut out = Map::new();
    if let Some(path) = &a.settings {
        if let Some(own) = read_json(path)?.dict().and_then(|t| t.get(character)).and_then(|own| own.dict()) {
            for (k, v) in own {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    for item in &a.set {
        let (name, value) = name_value(item)?;
        out.insert(name.to_string(), json!(float(value)?));
    }
    Ok(out)
}

/// `float(text)`.
fn float(text: &str) -> anyhow::Result<f64> {
    base_float(text).map_err(|_| anyhow!("ValueError: could not convert string to float: {}", base::str_repr(text)))
}

fn read_json(path: &str) -> anyhow::Result<Value> {
    let text = std::fs::read_to_string(path).map_err(|e| anyhow!("FileNotFoundError: {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| anyhow!("json.decoder.JSONDecodeError: {path}: {e}"))
}

/// `sim run`: every run's line on stdout or appended to --out, as the runs end (in any order).
fn cmd_run(a: &RunArgs) -> anyhow::Result<i32> {
    let game = content(&a.game);
    let mut grid = grid_default();
    let mut tables: Tables = IndexMap::new();
    if let Some(alt) = &a.alt_cards {
        // a second card table to set against the shipped one: `--set model_table=1`, or drawn per run with --vary
        tables.insert(0, Arc::new(Value::Object(learn::load_model_cards())));
        for (n, path) in alt.split(',').enumerate() {
            tables.insert(n as i64 + 1, Arc::new(read_json(path)?));
        }
        let mut numbers: Vec<i64> = tables.keys().copied().collect();
        numbers.sort();
        grid.insert("model_table".to_string(), numbers.into_iter().map(|n| json!(n)).collect());
    }
    if let Some(only) = a.only.as_deref().filter(|o| !o.is_empty()) {
        // --vary over these settings alone, the rest at each game's defaults
        let keep: Vec<&str> = only.split(',').collect();
        grid.retain(|name, _| keep.contains(&name.as_str()));
    }
    for item in &a.grid {
        // --grid NAME=V1,V2: the values --vary draws this setting from
        let (name, values) = name_value(item)?;
        let values = values.split(',').map(|v| float(v).map(|x| json!(x))).collect::<anyhow::Result<Vec<Value>>>()?;
        grid.insert(name.to_string(), values);
    }
    let chars: Vec<String> = if a.character == "all" { game.CHARACTERS.keys().cloned().collect() } else { a.character.split(',').map(|c| c.trim().to_uppercase()).collect() };
    // (Interleaved, so that every character's numbers grow together; seeds are shared by characters and arms.)
    let mut jobs: Vec<Job> = Vec::new();
    for n in 0..a.runs.max(0) {
        for ch in &chars {
            let mut knobs = knobs_for(a.seed + n, a.vary, &grid);
            for (k, v) in fixed(a, ch)? {
                knobs.insert(k, v);
            }
            jobs.push((a.game.clone(), ch.clone(), a.seed + n, knobs, a.ascension));
        }
    }
    let mut out: Box<dyn Write> = match &a.out {
        Some(path) => Box::new(std::fs::OpenOptions::new().append(true).create(true).open(path).map_err(|e| anyhow!("{path}: {e}"))?),
        None => Box::new(std::io::stdout()),
    };
    if a.jobs < 1 {
        bail!("ValueError: Number of processes must be at least 1");
    }
    // (on stderr, and only while it is a terminal; the runs' lines go to --out)
    let bar = if a.out.is_some() { ProgressBar::new(jobs.len() as u64) } else { ProgressBar::hidden() };
    bar.set_style(ProgressStyle::with_template("{bar:40} {pos}/{len} runs, {msg}, {elapsed} (eta {eta})")?);
    bar.set_message("0 errors");
    let (t0, mut done, mut errors) = (Instant::now(), 0, 0);
    let next = AtomicUsize::new(0);
    // (A panic in a run is that run's error line, not a message on stderr.)
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
        let message = info.payload().downcast_ref::<String>().cloned().or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        let place = info.location().map_or(String::new(), |l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        PANIC.with(|p| *p.borrow_mut() = Some((message, place)));
    }));
    let failed: Option<anyhow::Error> = std::thread::scope(|scope| {
        let (send, receive) = mpsc::channel::<anyhow::Result<Value>>();
        for _ in 0..(a.jobs as usize).min(jobs.len().max(1)) {
            let (send, jobs, tables, next) = (send.clone(), &jobs, &tables, &next);
            let worker = move || {
                learn::update_knobs(&learn::DEFAULTS.iter().map(|(k, v)| (k.to_string(), *v)).collect());
                loop {
                    let at = next.fetch_add(1, Ordering::SeqCst);
                    if at >= jobs.len() || send.send(job(&jobs[at], tables)).is_err() {
                        return;
                    }
                }
            };
            if let Err(e) = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, worker) {
                next.store(jobs.len(), Ordering::SeqCst);
                return Some(e.into());
            }
        }
        drop(send);
        for r in receive {
            let written = r.and_then(|r| {
                errors += r.has("error") as i64;
                out.write_all((base::json_dumps(&r) + "\n").as_bytes()).and_then(|_| out.flush()).map_err(anyhow::Error::from)
            });
            if let Err(e) = written {
                next.store(jobs.len(), Ordering::SeqCst);
                return Some(e);
            }
            done += 1;
            bar.inc(1);
            bar.set_message(format!("{errors} errors"));
        }
        None
    });
    std::panic::set_hook(hook);
    bar.finish_and_clear();
    if let Some(error) = failed {
        return Err(error);
    }
    if a.out.is_some() {
        eprintln!("{done}/{} runs, {errors} errors, {:.0}s", jobs.len(), t0.elapsed().as_secs_f64());
    }
    Ok(0)
}

/// A hash of every decision in a few seeded runs per character: equal before and after a change iff the bot chose alike.
fn cmd_trace(a: &TraceArgs) -> anyhow::Result<i32> {
    logging::disable(Some(logging::Level::Critical));
    for game in a.game.split(',') {
        let g = content(game);
        for ch in g.CHARACTERS.keys() {
            let mut h = Sha256::new();
            for n in 0..a.runs {
                let mut r = Run::new(&g, ch, a.seed + n, Some(&IndexMap::new()), a.ascension)?;
                let result = r.play();
                h.update((r.digest.join("|") + &base::json_dumps(&result["deck"])).as_bytes());
            }
            let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
            println!("{game} {ch:12} {}", &hex[..16]);
        }
    }
    Ok(0)
}

/// learn::MODEL_CARDS from run files: per game and character, the floors each card's picks gained over the runs that left the same
/// floor alive (report::card_table's measure), less the character's average pick, shrunk by `--prior` picks and capped. Runs that
/// played with the table (model_lean) are left out, so that it never learns from itself.
fn cmd_prior(a: &PriorArgs) -> anyhow::Result<i32> {
    let mut groups: IndexMap<(String, String), Vec<Value>> = IndexMap::new();
    let base: Option<Value> = match &a.onto {
        Some(path) => Some(read_json(path)?),
        None => None,
    };
    let defaults = learn::game_defaults();
    for r in report::load(&a.files)? {
        let lean = match r.dict().and_then(|d| d.get("model_lean")) {
            Some(lean) => lean.clone(),
            None => match r["knobs"].dict().and_then(|k| k.get("model_lean")) {
                Some(lean) => lean.clone(),
                None => json!(0.0),
            },
        };
        let keep = if base.is_some() {
            // --onto: only runs that played the base table at its game's own lean (learn::GAME_DEFAULTS)
            lean.truthy()
                && defaults.get(r["game"].s()).and_then(|d| d.get("model_lean")).is_some_and(|own| lean.as_f64() == Some(*own))
                && r["knobs"].dict().and_then(|k| k.get("model_table")).map_or(Some(0.0), |t| t.as_f64()) == Some(a.table as f64)
        } else {
            !lean.truthy() // (not runs that leaned on the table)
        };
        if !r.has("error") && keep {
            groups.entry((r["game"].s().to_string(), r["character"].s().to_string())).or_default().push(r);
        }
    }
    let mut out: Map<String, Value> = match &base {
        Some(Value::Object(base)) => base.clone(),
        _ => Map::new(),
    };
    groups.sort_keys();
    for ((game, ch), runs) in &groups {
        if !games::GAMES.contains(&game.as_str()) {
            bail!("No module named 'sim.content.{game}'");
        }
        let g = content(game);
        let mut usual: HashMap<u64, f64> = HashMap::new();
        let mut gained: IndexMap<String, Vec<f64>> = IndexMap::new();
        for r in runs {
            for pick in r["picks"].list() {
                let (floor, key) = (pick[0].float(), base::str_of(&pick[1]));
                let at = (floor + 0.0).to_bits();
                let par = *usual.entry(at).or_insert_with(|| {
                    let alive: Vec<i64> = runs.iter().filter(|x| x["floor"].float() > floor || x["won"].truthy()).map(report::score).collect();
                    alive.iter().sum::<i64>() as f64 / alive.len().max(1) as f64
                });
                gained.entry(key).or_default().push(report::score(r) as f64 - par);
            }
        }
        let picks: usize = gained.values().map(|g| g.len()).sum();
        let par = base::fsum(gained.values().map(|g| base::fsum(g.iter().copied()))) / picks.max(1) as f64;
        let who = learn::who_key(&g.CHARACTERS.get(ch).ok_or_else(|| anyhow!("KeyError: {ch}"))?.title);
        // On top of a base table (--onto), what the runs that leaned on it still say: a card whose picks still gained moves up.
        let mut table: IndexMap<String, Value> = match base.as_ref().map(|b| &b[game.as_str()][who.as_str()]) {
            Some(Value::Object(table)) => table.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
            _ => IndexMap::new(),
        };
        for (key, gains) in &gained {
            let name = key_of(g.CARDS.get(key).map_or(key.as_str(), |d| d.name.as_str()));
            let said = table.get(&name).map_or(0.0, |v| v.float()) + (base::fsum(gains.iter().copied()) - par * gains.len() as f64) / (gains.len() as f64 + a.prior);
            // (`max(-most, min(most, said))`)
            let capped = if said < a.most { said } else { a.most };
            let shift = if capped > -a.most { capped } else { -a.most };
            table.insert(name, json!(base::round_to(shift, 2)));
        }
        let mut kept: Vec<(&String, &Value)> = table.iter().filter(|(_, v)| v.float().abs() >= 0.05).collect();
        kept.sort_by(|x, y| x.0.cmp(y.0));
        let kept: Map<String, Value> = kept.into_iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let slot = out.entry(game.clone()).or_insert_with(|| json!({}));
        match slot.as_object_mut() {
            Some(by_character) => {
                by_character.insert(who, Value::Object(kept));
            }
            None => bail!("TypeError: the table's {game} is not a dict"),
        }
        eprintln!("{game} {ch}: {} runs, {picks} picks, {} cards", runs.len(), table.len());
    }
    let text = base::json_dumps_pretty(&Value::Object(out), 1, true) + "\n";
    match &a.out {
        Some(path) => std::fs::write(path, text).map_err(|e| anyhow!("{path}: {e}"))?,
        None => {
            let mut stdout = std::io::stdout();
            stdout.write_all(text.as_bytes()).and_then(|_| stdout.flush())?;
        }
    }
    Ok(0)
}

/// `sim report`: the report on stdout, and in --md.
fn cmd_report(a: &ReportArgs) -> anyhow::Result<i32> {
    let text = report::report(&a.files, a.min_runs.max(0) as usize)?;
    if let Some(md) = &a.md {
        std::fs::write(md, &text).map_err(|e| anyhow!("{md}: {e}"))?;
    }
    println!("{text}");
    Ok(0)
}

// ---------------------------------------------------------------- the command line

/// Play model runs, report on them, or print a digest of every decision.
#[derive(Debug, Parser)]
#[command(name = "sim", infer_long_args = true, args_override_self = true, disable_help_subcommand = true)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// play model runs and write one JSON line per run
    Run(RunArgs),
    /// hash every decision of a few seeded runs (a refactor must leave these unchanged)
    Trace(TraceArgs),
    /// summarise run files
    Report(ReportArgs),
    /// the model's card table the bot reads (learn::MODEL_CARDS) from run files
    Prior(PriorArgs),
}

/// `sim run`'s options.
#[derive(Debug, clap::Args)]
struct RunArgs {
    #[arg(long, default_value = games::GAMES[1], value_parser = games::GAMES)]
    game: String,
    /// a character id, several joined by commas, or all
    #[arg(long, default_value = "all")]
    character: String,
    /// runs per character
    #[arg(long, default_value_t = 100, value_parser = base_int, allow_negative_numbers = true)]
    runs: i64,
    #[arg(long, default_value_t = 1, value_parser = base_int, allow_negative_numbers = true)]
    seed: i64,
    #[arg(long, default_value_t = 0, value_parser = base_int, allow_negative_numbers = true)]
    ascension: i64,
    /// each run draws its own value of every setting in GRID
    #[arg(long)]
    vary: bool,
    /// with --vary: vary only these settings (comma-separated)
    #[arg(long, value_name = "NAMES")]
    only: Option<String>,
    /// with --vary: draw this setting from these values (repeatable)
    #[arg(long, value_name = "NAME=V1,V2")]
    grid: Vec<String>,
    /// play every run with this setting (repeatable)
    #[arg(long, value_name = "NAME=VALUE")]
    set: Vec<String>,
    /// JSON {character: {setting: value}} to play each character with
    #[arg(long, value_name = "FILE")]
    settings: Option<String>,
    /// another card table (sim prior) for runs with model_table 1 (several, comma-separated: 1, 2, ...)
    #[arg(long, value_name = "FILE")]
    alt_cards: Option<String>,
    /// worker threads (default: one per core)
    #[arg(long, default_value_t = std::thread::available_parallelism().map_or(2, |n| n.get() as i64), value_parser = base_int, allow_negative_numbers = true, hide_default_value = true)]
    jobs: i64,
    /// the file the runs' lines are added to (default: stdout)
    #[arg(long)]
    out: Option<String>,
}

/// `sim trace`'s options.
#[derive(Debug, clap::Args)]
struct TraceArgs {
    /// the games, comma-separated
    #[arg(long, default_value = "sts1,sts2", value_parser = game_list)]
    game: String,
    #[arg(long, default_value_t = 2, value_parser = base_int, allow_negative_numbers = true)]
    runs: i64,
    #[arg(long, default_value_t = 1, value_parser = base_int, allow_negative_numbers = true)]
    seed: i64,
    #[arg(long, default_value_t = 0, value_parser = base_int, allow_negative_numbers = true)]
    ascension: i64,
}

/// `sim report`'s options.
#[derive(Debug, clap::Args)]
struct ReportArgs {
    #[arg(required = true)]
    files: Vec<String>,
    #[arg(long)]
    md: Option<String>,
    #[arg(long, default_value_t = 30, value_parser = base_int, allow_negative_numbers = true)]
    min_runs: i64,
}

/// `sim prior`'s options.
#[derive(Debug, clap::Args)]
struct PriorArgs {
    #[arg(required = true)]
    files: Vec<String>,
    #[arg(long)]
    out: Option<String>,
    /// picks before a card's own record counts for half
    #[arg(long, default_value_t = 40.0, value_parser = base_float, allow_negative_numbers = true)]
    prior: f64,
    /// no card moves further than this
    #[arg(long, default_value_t = 3.0, value_parser = base_float, allow_negative_numbers = true)]
    most: f64,
    /// add to this table what the runs that played it (at the game's default model_lean) still say
    #[arg(long, value_name = "TABLE")]
    onto: Option<String>,
    /// with --onto: the runs whose model_table was this (1: run with --alt-cards TABLE)
    #[arg(long, default_value_t = 0, value_parser = base_int, allow_negative_numbers = true)]
    table: i64,
}

/// Games joined by commas, each one of `games::GAMES`.
fn game_list(text: &str) -> Result<String, String> {
    match text.split(',').find(|g| !games::GAMES.contains(g)) {
        Some(other) => Err(format!("no such game: {}", base::str_repr(other))),
        None => Ok(text.to_string()),
    }
}

/// `args`: the command line after the program's name. Returns the exit code: clap's for help (0) and a command line it
/// could not read (2), 1 for an error that ended the command (said on stderr).
pub fn main(args: Vec<String>) -> i32 {
    let cli = match Cli::try_parse_from(std::iter::once("sim".to_string()).chain(args)) {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            return e.exit_code();
        }
    };
    learn::update_knobs(&learn::DEFAULTS.iter().map(|(k, v)| (k.to_string(), *v)).collect());
    let done = match &cli.cmd {
        Cmd::Run(a) => cmd_run(a),
        Cmd::Trace(a) => cmd_trace(a),
        Cmd::Report(a) => cmd_report(a),
        Cmd::Prior(a) => cmd_prior(a),
    };
    match done {
        Ok(code) => code,
        Err(error) => {
            // (the original ends with the exception's traceback and 1)
            eprintln!("{error}");
            1
        }
    }
}
