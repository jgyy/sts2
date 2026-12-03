//! Logging as the original version did it: named loggers with levels, a line per record to the terminal and to a file
//! that is rotated by size, and a way for tests to read what was logged.
//!
//! ```ignore
//! static LOG: Logger = Logger::new("sts2bot.learn");
//! log_warning!(LOG, "could not read {} ({}); starting afresh", path.display(), e);
//! let (out, records) = logging::capture(|| risky());          // tests: what this thread logged meanwhile
//! ```
//! Level and capture are per thread where it matters (`disable`, `capture`); handlers are the process's.

use std::cell::{Cell, RefCell};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

/// How much a record matters, with the original's numbers: a logger lets through its level and above.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum Level {
    /// What the bot is doing, step by step.
    Debug = 10,
    /// What a person watching wants to read.
    Info = 20,
    /// Something went wrong, and the bot plays on.
    Warning = 30,
    /// Something went wrong that needs a person.
    Error = 40,
    /// The program cannot go on.
    Critical = 50,
}

impl Level {
    /// As a line shows it: "DEBUG", "INFO", "WARNING", "ERROR", "CRITICAL".
    pub fn name(self) -> &'static str {
        match self {
            Level::Debug => "DEBUG",
            Level::Info => "INFO",
            Level::Warning => "WARNING",
            Level::Error => "ERROR",
            Level::Critical => "CRITICAL",
        }
    }
}

/// One message logged, as `capture` hands it back.
#[derive(Clone, Debug)]
pub struct Record {
    /// The logger's name ("sts2bot.learn").
    pub logger: &'static str,
    /// Its level.
    pub level: Level,
    /// The message, formatted.
    pub message: String,
}

impl Record {
    /// As `assertLogs` showed a record: "WARNING:sts2bot.learn:message".
    pub fn output(&self) -> String {
        format!("{}:{}:{}", self.level.name(), self.logger, self.message)
    }
}

/// A named logger (`static LOG: Logger = Logger::new("sts2bot.learn");`), written to with the `log_*!` macros.
pub struct Logger {
    /// Its name, dotted like the original's ("sts2bot.supervisor").
    pub name: &'static str,
}

/// A file that is renamed to `.1` (older ones to `.2` ...) when it passes `max_bytes`, keeping `backups` old files.
pub struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    backups: usize,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    /// Open (or create, with its directory) the file at `path` for appending.
    pub fn new(path: impl Into<PathBuf>, max_bytes: u64, backups: usize) -> std::io::Result<Self> {
        let path = path.into();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(RotatingFile { path, max_bytes, backups, file: Some(file), size })
    }

    fn numbered(&self, n: usize) -> PathBuf {
        PathBuf::from(format!("{}.{}", self.path.display(), n))
    }

    fn rotate(&mut self) {
        self.file = None;
        if self.backups > 0 {
            for n in (1..self.backups).rev() {
                let _ = std::fs::rename(self.numbered(n), self.numbered(n + 1));
            }
            let _ = std::fs::rename(&self.path, self.numbered(1));
        } else {
            let _ = std::fs::remove_file(&self.path);
        }
        self.file = OpenOptions::new().create(true).append(true).open(&self.path).ok();
        self.size = 0;
    }

    fn write_line(&mut self, line: &str) {
        if self.max_bytes > 0 && self.size > 0 && self.size + line.len() as u64 + 1 >= self.max_bytes {
            self.rotate();
        }
        if let Some(f) = self.file.as_mut() {
            if writeln!(f, "{line}").is_ok() {
                self.size += line.len() as u64 + 1;
            }
        }
    }
}

/// Where a handler writes its lines.
pub enum Sink {
    /// The terminal's error stream.
    Stderr,
    /// The terminal's output stream.
    Stdout,
    /// A file rotated by size.
    File(RotatingFile),
}

/// Where records go and how a line looks. `format` knows `%(asctime)s`, `%(levelname)s`, `%(name)s` and `%(message)s`,
/// and `%(datetime)s`: the time without its milliseconds (the original's `%(asctime)s` under `datefmt="%Y-%m-%d %H:%M:%S"`).
pub struct Handler {
    /// Where its lines go.
    pub sink: Sink,
    /// The least a record must matter to be written here.
    pub level: Level,
    /// How a line looks (see above).
    pub format: String,
}

static HANDLERS: Mutex<Vec<Handler>> = Mutex::new(Vec::new());
static ROOT_LEVEL: AtomicU8 = AtomicU8::new(Level::Warning as u8);

thread_local! {
    static DISABLED: Cell<u8> = const { Cell::new(0) };
    static CAPTURE: RefCell<Vec<Vec<Record>>> = const { RefCell::new(Vec::new()) };
}

/// `logging.basicConfig`: the level below which nothing is logged, and the handlers (replacing any there were).
pub fn configure(level: Level, handlers: Vec<Handler>) {
    ROOT_LEVEL.store(level as u8, Ordering::Relaxed);
    *HANDLERS.lock().unwrap_or_else(|e| e.into_inner()) = handlers;
}

/// `logging.disable(level)` for this thread: records at `level` and below are dropped (None: nothing is).
pub fn disable(level: Option<Level>) {
    DISABLED.with(|d| d.set(level.map(|l| l as u8).unwrap_or(0)));
}

/// Would a record at `level` go anywhere? (So that the message need not be built otherwise.)
#[inline]
pub fn enabled(level: Level) -> bool {
    let l = level as u8;
    if l <= DISABLED.with(|d| d.get()) {
        return false;
    }
    l >= ROOT_LEVEL.load(Ordering::Relaxed) || CAPTURE.with(|c| !c.borrow().is_empty())
}

/// Seconds since the epoch as local "YYYY-MM-DD HH:MM:SS,mmm" (the original's `%(asctime)s`).
fn asctime() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02},{:03}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec, now.subsec_millis())
}

/// Log `message` at `level` under the logger called `logger`: into the innermost `capture` on this thread if there is one, else
/// to every handler whose level it reaches (WARNING and above to stderr when there are none).
pub fn emit(logger: &'static str, level: Level, message: String) {
    if level as u8 <= DISABLED.with(|d| d.get()) {
        return;
    }
    let captured = CAPTURE.with(|c| {
        let mut c = c.borrow_mut();
        match c.last_mut() {
            Some(top) => {
                top.push(Record { logger, level, message: message.clone() });
                true
            }
            None => false,
        }
    });
    if captured || (level as u8) < ROOT_LEVEL.load(Ordering::Relaxed) {
        return;
    }
    let mut handlers = HANDLERS.lock().unwrap_or_else(|e| e.into_inner());
    if handlers.is_empty() {
        if level >= Level::Warning {
            eprintln!("{message}"); // (the original's handler of last resort)
        }
        return;
    }
    let mut when: Option<String> = None;
    for h in handlers.iter_mut() {
        if level < h.level {
            continue;
        }
        let line = h
            .format
            .replace("%(asctime)s", when.get_or_insert_with(asctime))
            .replace("%(datetime)s", when.get_or_insert_with(asctime).split(',').next().unwrap_or(""))
            .replace("%(levelname)s", level.name())
            .replace("%(name)s", logger)
            .replace("%(message)s", &message);
        match &mut h.sink {
            Sink::Stderr => eprintln!("{line}"),
            Sink::Stdout => println!("{line}"),
            Sink::File(f) => f.write_line(&line),
        }
    }
}

/// Run `f` and return what it returned with every record this thread logged meanwhile (at any level; nothing reaches the handlers).
pub fn capture<T>(f: impl FnOnce() -> T) -> (T, Vec<Record>) {
    CAPTURE.with(|c| c.borrow_mut().push(Vec::new()));
    struct Pop;
    impl Drop for Pop {
        fn drop(&mut self) {
            CAPTURE.with(|c| {
                let mut c = c.borrow_mut();
                if c.len() > 1 {
                    if let Some(top) = c.pop() {
                        if let Some(outer) = c.last_mut() {
                            outer.extend(top);
                        }
                    }
                }
            });
        }
    }
    let guard = Pop;
    let out = f();
    let records = CAPTURE.with(|c| {
        let mut c = c.borrow_mut();
        let top = c.pop().unwrap_or_default();
        if let Some(outer) = c.last_mut() {
            outer.extend(top.iter().cloned());
        }
        top
    });
    std::mem::forget(guard);
    (out, records)
}

impl Logger {
    /// The logger called `name`.
    pub const fn new(name: &'static str) -> Self {
        Logger { name }
    }

    /// Would a record at `level` go anywhere? (So that a costly message need not be built otherwise.)
    #[inline]
    pub fn enabled(&self, level: Level) -> bool {
        enabled(level)
    }
}

/// `log_at!(level, LOGGER, "format", args...)`: log at that level, the message formatted only when it would go somewhere.
#[macro_export]
macro_rules! log_at {
    ($level:expr, $logger:expr, $($arg:tt)+) => {
        if $crate::logging::enabled($level) {
            $crate::logging::emit($logger.name, $level, format!($($arg)+));
        }
    };
}

/// `log_debug!(LOGGER, "format", args...)`: log at DEBUG.
#[macro_export]
macro_rules! log_debug {
    ($logger:expr, $($arg:tt)+) => { $crate::log_at!($crate::logging::Level::Debug, $logger, $($arg)+) };
}

/// `log_info!(LOGGER, "format", args...)`: log at INFO.
#[macro_export]
macro_rules! log_info {
    ($logger:expr, $($arg:tt)+) => { $crate::log_at!($crate::logging::Level::Info, $logger, $($arg)+) };
}

/// `log_warning!(LOGGER, "format", args...)`: log at WARNING.
#[macro_export]
macro_rules! log_warning {
    ($logger:expr, $($arg:tt)+) => { $crate::log_at!($crate::logging::Level::Warning, $logger, $($arg)+) };
}

/// `log_error!(LOGGER, "format", args...)`: log at ERROR.
#[macro_export]
macro_rules! log_error {
    ($logger:expr, $($arg:tt)+) => { $crate::log_at!($crate::logging::Level::Error, $logger, $($arg)+) };
}
