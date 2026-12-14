//! `sts2bot service ...`: install the bot's background service and turn it on or off (killing the bot does not: the service
//! restarts it). On Linux it is a systemd user unit (`systemd/sts2bot.service`), on a Mac a launchd agent
//! (`launchd/jgyy.sts2bot.plist`); the actions mean the same on both.

use std::cell::RefCell;
use std::path::Path;
use std::thread::LocalKey;

use anyhow::anyhow;

use super::Platform;

/// The user unit `systemd/sts2bot.service` is installed as.
pub const UNIT: &str = "sts2bot";

/// What goes in front of the unit's name to make the launchd agent's label (`jgyy.sts2bot`: also its file's name, without
/// `.plist`).
pub const LABEL_PREFIX: &str = "jgyy.";

/// How long launchd is given to unload the agent, in seconds: `bootout` returns at once, and launchd lets the bot finish for
/// up to 20 s before it kills it.
const UNLOAD_WAIT: f64 = 30.0;

/// Seconds between two looks at whether the agent is unloaded.
const UNLOAD_POLL: f64 = 0.25;

/// What `sts2bot service` is asked to do.
#[derive(Clone, Copy, Debug, PartialEq, clap::ValueEnum)]
pub enum Action {
    /// Write the service's file for this checkout (Linux: a systemd user unit; a Mac: a launchd agent).
    Install,
    /// Say whether the bot runs.
    Status,
    /// Start the bot now.
    Start,
    /// Stop the bot until it is started again or the next login.
    Stop,
    /// Start the bot now and at every login.
    Enable,
    /// Stop the bot and keep it from starting at login.
    Disable,
}

impl Action {
    /// systemctl's words for it, before the unit's name (`install`: once the unit's file is written, and with no name).
    fn words(self) -> &'static [&'static str] {
        match self {
            Action::Install => &["daemon-reload"],
            Action::Status => &["status", "--no-pager", "--lines=0"],
            Action::Start => &["start"],
            Action::Stop => &["stop"],
            Action::Enable => &["enable", "--now"],
            Action::Disable => &["disable", "--now"],
        }
    }

    /// What is said once it is done.
    fn note(self) -> &'static [&'static str] {
        const GAME_STAYS: &str = "The game keeps running; close it from the game or Steam if you want it gone too.";
        match self {
            Action::Status | Action::Start => &[],
            Action::Install => &["Start it now and at every login with: sts2bot service enable"],
            Action::Stop => &["The bot is stopped until you start it again or log in next time.", GAME_STAYS],
            Action::Enable => &["The bot is started now and at every login."],
            Action::Disable => &["The bot is stopped and will not start at login. Start it again with: sts2bot service enable", GAME_STAYS],
        }
    }
}

/// `sts2bot service`'s command line.
#[derive(Clone, Debug, PartialEq, clap::Args)]
pub struct ServiceArgs {
    /// what to do
    #[arg(value_enum)]
    pub action: Action,
    /// unit name (on a Mac the launchd agent is jgyy.NAME)
    #[arg(long, default_value = UNIT, allow_negative_numbers = true)]
    pub unit: String,
}

/// What runs a command line and gives its exit code (an error of kind NotFound: there is no such program).
pub type Runner = dyn FnMut(&[String]) -> std::io::Result<i32>;

/// What runs a command line unseen and gives its exit code with what it printed (launchd is asked about the agent this way).
pub type Asker = dyn FnMut(&[String]) -> std::io::Result<(i32, String)>;

/// What a test caught of the lines `run` printed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Printed {
    /// Lines printed on stdout, each with its newline.
    pub stdout: String,
    /// Lines printed on stderr, each with its newline.
    pub stderr: String,
}

/// Where a thread keeps its stand-in for a way of running commands.
type Seam<F> = LocalKey<RefCell<Option<Box<F>>>>;

thread_local! {
    static RUN: RefCell<Option<Box<Runner>>> = const { RefCell::new(None) };
    static ASK: RefCell<Option<Box<Asker>>> = const { RefCell::new(None) };
    static PRINTED: RefCell<Option<Printed>> = const { RefCell::new(None) };
}

/// Puts the earlier way of running commands back when dropped.
#[must_use = "the stand-in ends when this is dropped"]
pub struct Patch<F: ?Sized + 'static>(&'static Seam<F>, Option<Box<F>>);

/// The guard of `patch_run`.
pub type RunPatch = Patch<Runner>;

impl<F: ?Sized + 'static> Drop for Patch<F> {
    fn drop(&mut self) {
        let before = self.1.take();
        self.0.with(|r| *r.borrow_mut() = before);
    }
}

/// A stand-in for running commands on this thread (tests: so that none reaches the real systemctl or launchctl), until the
/// guard is dropped.
pub fn patch_run(run: impl FnMut(&[String]) -> std::io::Result<i32> + 'static) -> RunPatch {
    Patch(&RUN, RUN.with(|r| r.borrow_mut().replace(Box::new(run))))
}

/// A stand-in for asking launchd about the agent on this thread (`launchctl print`: exit code 0 and what it says of an agent
/// it has loaded), until the guard is dropped.
pub fn patch_ask(ask: impl FnMut(&[String]) -> std::io::Result<(i32, String)> + 'static) -> Patch<Asker> {
    Patch(&ASK, ASK.with(|r| r.borrow_mut().replace(Box::new(ask))))
}

/// What `call` makes of the thread's stand-in (looked up now, so another can replace it meanwhile), or `real` without one.
fn through<F: ?Sized + 'static, T>(seam: &'static Seam<F>, call: impl FnOnce(&mut F) -> T, real: impl FnOnce() -> T) -> T {
    match seam.with(|r| r.borrow_mut().take()) {
        Some(mut stand_in) => {
            let out = call(&mut stand_in);
            seam.with(|r| {
                r.borrow_mut().get_or_insert(stand_in);
            });
            out
        }
        None => real(),
    }
}

/// Run `f` and return what it returned with what this thread printed meanwhile (nothing reaches the terminal).
pub fn capture_print<T>(f: impl FnOnce() -> T) -> (T, Printed) {
    let before = PRINTED.with(|p| p.borrow_mut().replace(Printed::default()));
    let out = f();
    let printed = PRINTED.with(|p| std::mem::replace(&mut *p.borrow_mut(), before)).unwrap_or_default();
    (out, printed)
}

fn print(text: &str, to_stderr: bool) {
    let caught = PRINTED.with(|p| match p.borrow_mut().as_mut() {
        Some(printed) => {
            let buffer = if to_stderr { &mut printed.stderr } else { &mut printed.stdout };
            buffer.push_str(text);
            buffer.push('\n');
            true
        }
        None => false,
    });
    if caught {
    } else if to_stderr {
        eprintln!("{text}");
    } else {
        println!("{text}");
    }
}

/// `returncode`: the exit code, or minus the signal that ended it.
fn exit_code(status: std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| -status.signal().unwrap_or(0))
}

/// `subprocess.run(args).returncode`.
fn subprocess_run(args: &[String]) -> std::io::Result<i32> {
    Ok(exit_code(std::process::Command::new(&args[0]).args(&args[1..]).status()?))
}

/// `subprocess.run(args, capture_output=True)`: the exit code and what it printed, on either stream.
fn subprocess_output(args: &[String]) -> std::io::Result<(i32, String)> {
    let out = std::process::Command::new(&args[0]).args(&args[1..]).stdin(std::process::Stdio::null()).output()?;
    Ok((exit_code(out.status), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)))
}

/// What running `command` gave, or None when there is no such program (which is said); an error for any other reason it
/// could not be run.
fn found<T>(ran: std::io::Result<T>, command: &[String]) -> anyhow::Result<Option<T>> {
    match ran {
        Ok(out) => Ok(Some(out)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let needs = if command[0] == "systemctl" { "this only works on a systemd Linux desktop" } else { "on a Mac the service is a launchd agent" };
            print(&format!("{} was not found: {needs}", command[0]), true);
            Ok(None)
        }
        Err(e) => Err(anyhow!("could not run {}: {}", command.join(" "), e)),
    }
}

/// Run the command the thread's way (`patch_run`, or else for real): its exit code, or 127 without the program.
fn carry_out(command: &[String]) -> anyhow::Result<i32> {
    Ok(found(through(&RUN, |run| run(command), || subprocess_run(command)), command)?.unwrap_or(127))
}

/// Run the command unseen, the thread's way (`patch_ask`, else `patch_run` with nothing printed, so that either keeps a test
/// from the real launchctl; or else for real): its exit code and what it printed, or None without the program.
fn ask(command: &[String]) -> anyhow::Result<Option<(i32, String)>> {
    let as_run = || through(&RUN, |run| run(command).map(|code| (code, String::new())), || subprocess_output(command));
    found(through(&ASK, |ask| ask(command), as_run), command)
}

/// The command line that does `action` to `unit`.
pub fn systemctl_args(action: Action, unit: &str) -> Vec<String> {
    let unit = (action != Action::Install).then_some(unit);
    ["systemctl", "--user"].iter().chain(action.words()).copied().chain(unit).map(str::to_string).collect()
}

/// The checkout this program was built from: the service runs its `target/release/sts2bot`.
fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The systemd unit for a checkout: the template with the checkout's path filled in.
pub fn unit_text(repo: &Path) -> String {
    include_str!("../../systemd/sts2bot.service").replace("@REPO@", &repo.to_string_lossy())
}

/// A text as it stands inside an XML element.
fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The launchd agent's label for a unit's name.
pub fn label(unit: &str) -> String {
    format!("{LABEL_PREFIX}{unit}")
}

/// The launchd agent for a checkout: the template with its label, the checkout's path, the folder its output goes to and
/// the `PATH` it runs with filled in.
pub fn agent_text(label: &str, repo: &Path, log_dir: &Path, path: &str) -> String {
    let template = include_str!("../../launchd/jgyy.sts2bot.plist");
    template.replace("@LABEL@", &xml(label)).replace("@REPO@", &xml(&repo.to_string_lossy())).replace("@LOG@", &xml(&log_dir.to_string_lossy())).replace("@PATH@", &xml(path))
}

/// The `PATH` the agent runs with: the one `service install` was run with, then where Homebrew and dotnet usually are
/// (launchd's own has neither, and the bot builds the mod by itself).
pub fn agent_path(mine: &str, home: &Path) -> String {
    let usual = ["/opt/homebrew/bin".to_string(), "/usr/local/bin".to_string(), "/usr/local/share/dotnet".to_string(), home.join(".dotnet").to_string_lossy().into_owned()];
    let system = ["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(str::to_string);
    let mut out: Vec<String> = Vec::new();
    for dir in mine.split(':').map(str::to_string).chain(usual).chain(system) {
        if !dir.is_empty() && !out.contains(&dir) {
            out.push(dir);
        }
    }
    out.join(":")
}

/// What launchctl is asked for an action, one command line after another, given launchd's name for the user's desktop
/// session (`gui/<uid>`), the agent's label and file and whether launchd has the agent loaded now. `stop` unloads it (the
/// next login loads it again): an agent that is kept alive cannot just be stopped. `install` asks nothing.
pub fn launchctl_steps(action: Action, domain: &str, label: &str, plist: &Path, loaded: bool) -> Vec<Vec<String>> {
    let line = |words: &[&str]| -> Vec<String> { std::iter::once("launchctl").chain(words.iter().copied()).map(str::to_string).collect() };
    let target = format!("{domain}/{label}");
    let start = if loaded { line(&["kickstart", &target]) } else { line(&["bootstrap", domain, &plist.to_string_lossy()]) };
    let unload = if loaded { vec![line(&["bootout", &target])] } else { Vec::new() };
    match action {
        Action::Install => Vec::new(),
        Action::Status => vec![line(&["print", &target])],
        Action::Start => vec![start],
        Action::Stop => unload,
        Action::Enable => vec![line(&["enable", &target]), start],
        Action::Disable => unload.into_iter().chain([line(&["disable", &target])]).collect(),
    }
}

/// What `launchctl print` says that is worth showing: whether the agent runs, as what process, and how it last ended.
pub fn status_lines(print: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for key in ["state = ", "pid = ", "runs = ", "last exit code = "] {
        out.extend(print.lines().map(str::trim).find(|line| line.starts_with(key)).map(str::to_string));
    }
    out
}

/// Whether launchd started this process as the bot's agent (what it prints then goes to a file nobody rotates).
pub fn under_launchd() -> bool {
    super::environ_or("XPC_SERVICE_NAME").is_some_and(|name| name.starts_with(LABEL_PREFIX))
}

/// Keep the Mac from idling to sleep for as long as this process lives, as the agent does (the systemd unit has
/// systemd-inhibit for that): caffeinate watches the bot and ends with it, however it ends. (Not a shell around the bot in
/// the agent: launchd is to stop the bot itself, and macOS keeps a shell out of a checkout under ~/Documents.)
pub fn keep_awake() -> std::io::Result<()> {
    let argv = ["/usr/bin/caffeinate", "-i", "-w", &std::process::id().to_string()].map(str::to_string);
    super::_spawn(&argv, super::SpawnArgs::default())
}

/// The unit's name is also its file's: refuse one that is no file name.
fn file_named(unit: &str) -> anyhow::Result<()> {
    if unit.is_empty() || unit.starts_with('.') || unit.contains('/') {
        return Err(anyhow!("--unit {unit:?} cannot name the service's file"));
    }
    Ok(())
}

/// Write the service's file, and its folder if need be.
fn write(file: &Path, text: &str) -> anyhow::Result<()> {
    let written = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(file, text));
    written.map_err(|e| anyhow!("could not write the service's file: {}", super::os_error(&e, &file.to_string_lossy())))
}

/// `sts2bot service` on Linux, the systemd user unit. The exit code: systemctl's, or 127 without systemctl.
fn systemd(args: &ServiceArgs) -> anyhow::Result<i32> {
    if args.action == Action::Install {
        file_named(&args.unit)?;
        let file = super::home().join(".config/systemd/user").join(format!("{}.service", args.unit));
        write(&file, &unit_text(repo()))?;
        print(&format!("Installed {}", file.display()), false);
    }
    let code = carry_out(&systemctl_args(args.action, &args.unit))?;
    if code == 0 {
        for line in args.action.note() {
            print(line, false);
        }
    }
    Ok(code)
}

/// Wait until launchd no longer has the agent (`print` asks it): false when it still has it after `UNLOAD_WAIT`.
fn unloaded(print: &[String]) -> anyhow::Result<bool> {
    for _ in 0..(UNLOAD_WAIT / UNLOAD_POLL) as usize {
        if !matches!(ask(print)?, Some((0, _))) {
            return Ok(true);
        }
        if super::sleep(UNLOAD_POLL).is_err() {
            break;
        }
    }
    Ok(false)
}

/// `sts2bot service` on a Mac, the launchd agent. The exit code: 0, that of the launchctl step that failed, 3 for the
/// status of a bot that does not run (as systemctl's), 1 when the agent is not installed, or 127 without launchctl.
fn launchd(args: &ServiceArgs) -> anyhow::Result<i32> {
    file_named(&args.unit)?;
    let (action, label, home) = (args.action, label(&args.unit), super::home());
    let plist = home.join("Library/LaunchAgents").join(format!("{label}.plist"));
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    // what launchd has loaded now (its exit code says whether it has the agent at all)
    let print_agent = launchctl_steps(Action::Status, &domain, &label, &plist, false).remove(0);
    let Some((seen, said)) = ask(&print_agent)? else {
        return Ok(127);
    };
    let loaded = seen == 0;
    match action {
        Action::Install => {
            let log_dir = crate::cli::default_log_dir();
            std::fs::create_dir_all(&log_dir).map_err(|e| anyhow!(super::os_error(&e, &log_dir.to_string_lossy())))?;
            write(&plist, &agent_text(&label, repo(), &log_dir, &agent_path(&super::environ_or("PATH").unwrap_or_default(), &home)))?;
            print(&format!("Installed {}", plist.display()), false);
            if loaded {
                print("The bot is running as the agent installed before: sts2bot service stop, then start, to run this one.", false);
            } else {
                for line in action.note() {
                    print(line, false);
                }
            }
            return Ok(0);
        }
        Action::Status if !loaded => {
            let how = if plist.is_file() { " (start it with: sts2bot service start)" } else { " and not installed (sts2bot service install)" };
            print(&format!("The bot's service is not running{how}."), false);
            return Ok(3);
        }
        Action::Status => {
            print(&format!("{label} ({})", plist.display()), false);
            for line in status_lines(&said) {
                print(&format!("  {line}"), false);
            }
            return Ok(0);
        }
        Action::Start | Action::Enable if !plist.is_file() => {
            print(&format!("{} is not there: run sts2bot service install first", plist.display()), true);
            return Ok(1);
        }
        _ => {}
    }
    for step in launchctl_steps(action, &domain, &label, &plist, loaded) {
        let code = carry_out(&step)?;
        if code != 0 {
            if step[1] == "bootstrap" {
                print("launchd did not take the agent (one that was disabled is enabled again with: sts2bot service enable)", true);
            }
            return Ok(code);
        }
        if step[1] == "bootout" && !unloaded(&print_agent)? {
            print("launchd is still stopping the bot", true);
        }
    }
    for line in action.note() {
        print(line, false);
    }
    Ok(0)
}

/// Do what `sts2bot service` was asked, on this system's kind of service (commands are run the thread's way: `patch_run`
/// and `patch_ask`, or else for real), and say what was done. An error: a command that could not be run at all (other
/// than for want of the program), or a service's file that could not be written.
pub fn run(args: &ServiceArgs) -> anyhow::Result<i32> {
    match super::platform() {
        Platform::Linux => systemd(args),
        Platform::MacOs => launchd(args),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::JsonExt;
    use serde_json::Value;

    /// Every command line of the golden file, as `sts2bot service ARGV`: the exit code, what systemctl was asked and what
    /// was printed, as the original's. Of help and of a command line that could not be read (clap's words, which
    /// `cli::main` prints) only the exit code is compared.
    #[test]
    fn command_lines_as_recorded() {
        let golden: Value = serde_json::from_str(include_str!("../../tests/golden/service.json")).unwrap();
        assert!(golden.list().len() > 100);
        // (the record is of systemd: on a Mac the same words go to launchd)
        let _linux = crate::supervisor::patch(|s| s.PLATFORM = Some(Platform::Linux));
        for case in golden.list() {
            let argv: Vec<String> = ["service"].into_iter().chain(case["argv"].list().iter().map(|a| a.s())).map(String::from).collect();
            let calls: std::rc::Rc<RefCell<Vec<Vec<String>>>> = Default::default();
            let (seen, rc) = (calls.clone(), case["rc"].clone());
            let _run = patch_run(move |args| {
                seen.borrow_mut().push(args.to_vec());
                match &rc {
                    Value::String(_) => Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
                    rc => Ok(rc.int() as i32),
                }
            });
            let (code, printed) = capture_print(|| crate::cli::try_main(argv).unwrap_or_else(|e| e.downcast_ref::<clap::Error>().map_or(1, clap::Error::exit_code)));
            assert_eq!(code as i64, case["code"].int(), "{case}");
            assert_eq!(serde_json::json!(*calls.borrow()), case["calls"], "{case}");
            if !calls.borrow().is_empty() {
                assert_eq!(printed.stdout, case["stdout"].s(), "{case}");
                assert_eq!(printed.stderr, case["stderr"].s(), "{case}");
            }
        }
    }
}
