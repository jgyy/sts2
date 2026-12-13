//! The seams: everything the supervisor asks of the machine (programs run and started, the clocks, sleeping, the environment, a
//! few paths), and the functions the original tests replaced by name, each through a stand-in a test can put in its place per
//! thread with `patch(|s| ...)` until the guard is dropped (the original's `mock.patch.object(supervisor, ...)`).

use std::cell::RefCell;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use indexmap::IndexMap;

use super::KeyboardInterrupt;
use crate::base;
use crate::bot::{Bot, BotError};
use crate::client::os_error_text;
use crate::proc::{self, Proc};

/// What a finished program left (`subprocess.run(..., capture_output=True, text=True)`): its exit code (minus the signal
/// that ended it), stdout and stderr.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Completed {
    /// exit code; minus the signal for a program a signal ended
    pub returncode: i64,
    /// what it wrote to its output
    pub stdout: String,
    /// what it wrote to its error stream
    pub stderr: String,
}

/// `_spawn`'s keyword arguments: where the program starts, its environment (None: ours) and the file its output goes
/// to (stdout and stderr both; None: nowhere).
#[derive(Debug, Default)]
pub struct SpawnArgs {
    /// the directory it starts in (None: ours)
    pub cwd: Option<PathBuf>,
    /// its whole environment (None: ours)
    pub env: Option<IndexMap<String, String>>,
    /// where its output and errors go (None: nowhere)
    pub out: Option<File>,
}

/// A stand-in for one of the seams (None: the real thing).
pub type Seam<F> = Option<Rc<RefCell<F>>>;

macro_rules! seams {
    ($( $(#[$doc:meta])* $name:ident, $set:ident : ($($arg:ty),*) $(-> $ret:ty)? ;)*) => {
        /// The stand-ins in force on this thread (None: the real thing). See `patch`.
        #[derive(Clone, Default)]
        pub struct Seams {
            $( $(#[$doc])* pub $name: Seam<dyn FnMut($($arg),*) $(-> $ret)?>, )*
            /// `os.environ` (None: the process's own).
            pub environ: Option<IndexMap<String, String>>,
            /// the game's log (None: `GAME_LOG()`'s own)
            pub GAME_LOG: Option<PathBuf>,
            /// the file that says which game build the mod was last built for (None: `MOD_STAMP()`'s own)
            pub MOD_STAMP: Option<PathBuf>,
            /// the script that builds and installs the mod (None: `INSTALL_SCRIPT()`'s own)
            pub INSTALL_SCRIPT: Option<PathBuf>,
            /// the launch command (None: `DEFAULT_LAUNCH()`'s own)
            pub DEFAULT_LAUNCH: Option<String>,
            /// the system to work for: Linux or macOS (None: the one the program was built for)
            pub PLATFORM: Option<super::platform::Platform>,
        }

        impl Seams {
            $( #[doc = concat!("Put a stand-in for `", stringify!($name), "` in place.")]
            pub fn $set(&mut self, f: impl FnMut($($arg),*) $(-> $ret)? + 'static) {
                self.$name = Some(Rc::new(RefCell::new(f)));
            } )*
        }
    };
}

seams! {
    /// `subprocess.run(argv, capture_output=True, text=True, timeout=...)`. Err: what the original's exception said
    /// (the program could not be started, or was still going after the timeout).
    run, set_run: (&[String], Option<f64>) -> anyhow::Result<Completed>;
    /// `subprocess.Popen(argv, start_new_session=True, ...)`.
    popen, set_popen: (&[String], &SpawnArgs) -> std::io::Result<Box<dyn Proc>>;
    /// `shutil.which(name)`.
    which, set_which: (&str) -> Option<String>;
    /// `time.sleep(seconds)` (Err: Ctrl+C came meanwhile).
    sleep, set_sleep: (f64) -> Result<(), KeyboardInterrupt>;
    /// `time.monotonic()`.
    monotonic, set_monotonic: () -> f64;
    /// `time.time()`.
    time, set_time: () -> f64;
    /// `_process_running(name)`.
    _process_running, set_process_running: (&str) -> bool;
    /// `game_running()`.
    game_running, set_game_running: () -> bool;
    /// `game_fingerprint()`.
    game_fingerprint, set_game_fingerprint: () -> Option<String>;
    /// `mod_is_stale()`.
    mod_is_stale, set_mod_is_stale: () -> bool;
    /// `mod_load_error(since)`.
    mod_load_error, set_mod_load_error: (f64) -> Option<String>;
    /// `rebuild_mod()`.
    rebuild_mod, set_rebuild_mod: () -> bool;
    /// `launch_game(cmd)`.
    launch_game, set_launch_game: (&str);
    /// `kill_game(grace)`.
    kill_game, set_kill_game: (f64);
    /// `_spawn(argv, kw)`.
    _spawn, set_spawn: (&[String], SpawnArgs) -> std::io::Result<()>;
    /// `self.bot.run(max_runs)` in `Supervisor.run` (a bot that does as scripted: the original tests' mock bot).
    bot_run, set_bot_run: (&mut Bot, Option<i64>) -> Result<(), BotError>;
}

thread_local! {
    pub(crate) static SEAMS: RefCell<Seams> = RefCell::new(Seams::default());
    // games we started; must be reaped when they die
    static CHILDREN: RefCell<Vec<Box<dyn Proc>>> = const { RefCell::new(Vec::new()) };
}

/// Puts the earlier seams back when dropped.
#[must_use = "the stand-ins end when this is dropped"]
pub struct Patched(Option<Seams>);

impl Drop for Patched {
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            SEAMS.with(|s| *s.borrow_mut() = before);
        }
    }
}

/// Stand-ins on this thread until the guard is dropped: `let _p = supervisor::patch(|s| { s.set_sleep(|_| Ok(())); s.GAME_LOG = Some(path); });`
pub fn patch(change: impl FnOnce(&mut Seams)) -> Patched {
    let before = SEAMS.with(|s| s.borrow().clone());
    SEAMS.with(|s| change(&mut s.borrow_mut()));
    Patched(Some(before))
}

/// `os.environ.get(name)`.
pub(crate) fn environ_get(name: &str) -> Option<String> {
    match SEAMS.with(|s| s.borrow().environ.as_ref().map(|e| e.get(name).cloned())) {
        Some(found) => found,
        None => std::env::var_os(name).map(|v| v.to_string_lossy().into_owned()),
    }
}

/// `{**os.environ}`: the environment (the stand-in's, if there is one).
pub fn environ() -> IndexMap<String, String> {
    match SEAMS.with(|s| s.borrow().environ.clone()) {
        Some(env) => env,
        None => std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned())).collect(),
    }
}

/// `os.environ.get(name) or None`: set and not empty.
pub fn environ_or(name: &str) -> Option<String> {
    environ_get(name).filter(|v| !v.is_empty())
}

/// `Path.home()`.
pub fn home() -> PathBuf {
    if let Some(home) = environ_get("HOME") {
        return PathBuf::from(home);
    }
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if !pw.is_null() && !(*pw).pw_dir.is_null() {
            return PathBuf::from(std::ffi::CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned());
        }
    }
    PathBuf::from("/")
}

/// `shutil.which(name)`.
pub(crate) fn which(name: &str) -> Option<String> {
    stand_in!(which(name));
    use std::os::unix::fs::PermissionsExt;
    let path = environ_get("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(name)).find(|p| p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)).map(|p| p.to_string_lossy().into_owned())
}

/// `time.sleep(seconds)`; Err when we are told to stop meanwhile (the original's KeyboardInterrupt came out of the sleep).
pub fn sleep(seconds: f64) -> Result<(), KeyboardInterrupt> {
    stand_in!(sleep(seconds));
    proc::sleep(seconds)
}

/// `time.monotonic()`.
pub fn monotonic() -> f64 {
    stand_in!(monotonic());
    proc::monotonic()
}

/// `time.time()`.
pub fn time() -> f64 {
    stand_in!(time());
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

/// `str(e)` of the OSError the original raised over `name`: "[Errno 2] No such file or directory: 'steam'".
pub fn os_error(e: &std::io::Error, name: &str) -> String {
    format!("{}: {}", os_error_text(e), base::str_repr(name))
}

/// `subprocess.run(argv, capture_output=True, text=True, timeout=timeout)`, through the seam.
pub fn run(argv: &[String], timeout: Option<f64>) -> anyhow::Result<Completed> {
    stand_in!(run(argv, timeout));
    use std::io::Read;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};
    let mut child = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| anyhow::anyhow!(os_error(&e, &argv[0])))?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if timeout.is_none_or(|t| started.elapsed().as_secs_f64() < t) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let words: Vec<String> = argv.iter().map(|a| base::str_repr(a)).collect();
                anyhow::bail!("Command '[{}]' timed out after {} seconds", words.join(", "), base::float_g(timeout.unwrap_or(0.0)));
            }
            Err(e) => anyhow::bail!(os_error_text(&e)),
        }
    };
    let returncode = status.code().map(|c| c as i64).unwrap_or_else(|| -(status.signal().unwrap_or(0) as i64));
    Ok(Completed { returncode, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

/// `run` without a timeout, for a program the supervisor cannot do without (`ps`, `pkill`): Err when it could not be run.
pub(crate) fn ran(argv: &[&str]) -> anyhow::Result<Completed> {
    let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
    run(&argv, None)
}

/// `subprocess.Popen(argv, start_new_session=True, stdin=DEVNULL, stdout=..., stderr=..., cwd=..., env=...)`, through the seam.
pub(crate) fn popen(argv: &[String], kw: &SpawnArgs) -> std::io::Result<Box<dyn Proc>> {
    stand_in!(popen(argv, kw));
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]).stdin(Stdio::null());
    match &kw.out {
        Some(out) => {
            cmd.stdout(Stdio::from(out.try_clone()?)).stderr(Stdio::from(out.try_clone()?));
        }
        None => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    if let Some(cwd) = &kw.cwd {
        cmd.current_dir(cwd);
    }
    if let Some(env) = &kw.env {
        cmd.env_clear().envs(env);
    }
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    Ok(Box::new(proc::Popen { child: cmd.spawn()?, returncode: None }))
}

/// `shlex.quote(s)`.
pub fn shlex_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if s.chars().all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\"'\"'"))
}

/// `shlex.split(s)` (Err: what its ValueError said).
pub fn shlex_split(s: &str) -> anyhow::Result<Vec<String>> {
    // (shlex in posix mode with whitespace_split and no comments: a quote, even an empty one, makes a word)
    let (mut out, mut chars, mut word, mut quoted) = (Vec::new(), s.chars(), String::new(), false);
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                if quoted || !word.is_empty() {
                    out.push(std::mem::take(&mut word));
                    quoted = false;
                }
            }
            '\\' => word.push(chars.next().ok_or_else(|| anyhow::anyhow!("No escaped character"))?),
            '\'' | '"' => {
                quoted = true;
                loop {
                    match chars.next().ok_or_else(|| anyhow::anyhow!("No closing quotation"))? {
                        q if q == c => break,
                        '\\' if c == '"' => {
                            let e = chars.next().ok_or_else(|| anyhow::anyhow!("No escaped character"))?;
                            if e != '\\' && e != '"' {
                                word.push('\\');
                            }
                            word.push(e);
                        }
                        other => word.push(other),
                    }
                }
            }
            _ => word.push(c),
        }
    }
    if quoted || !word.is_empty() {
        out.push(word);
    }
    Ok(out)
}

/// `os.access(path, os.X_OK)`.
pub fn executable(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    match std::ffi::CString::new(path.as_os_str().as_bytes()) {
        Ok(c) => unsafe { libc::access(c.as_ptr(), libc::X_OK) == 0 },
        Err(_) => false,
    }
}

/// The games we started (`_children`): `supervisor::_children(|c| c.push(child))`.
pub fn _children<R>(f: impl FnOnce(&mut Vec<Box<dyn Proc>>) -> R) -> R {
    CHILDREN.with(|c| f(&mut c.borrow_mut()))
}

/// Collect the children that have exited (a crashed game stays a zombie until then, and would count as running).
pub fn _reap() {
    _children(|children| children.retain_mut(|proc| proc.poll().is_none()));
}
