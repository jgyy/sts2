//! `sts2bot service ...`: turn the bot's systemd user service on or off (killing the bot does not: the unit restarts it).

use std::cell::RefCell;

use anyhow::anyhow;

/// The user unit `systemd/sts2bot.service` is installed as.
pub const UNIT: &str = "sts2bot";

/// What `sts2bot service` asks systemctl to do.
#[derive(Clone, Copy, Debug, PartialEq, clap::ValueEnum)]
pub enum Action {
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
    /// systemctl's words for it, before the unit's name.
    fn words(self) -> &'static [&'static str] {
        match self {
            Action::Status => &["status", "--no-pager", "--lines=0"],
            Action::Start => &["start"],
            Action::Stop => &["stop"],
            Action::Enable => &["enable", "--now"],
            Action::Disable => &["disable", "--now"],
        }
    }

    /// What is said once systemctl has done it.
    fn note(self) -> &'static [&'static str] {
        const GAME_STAYS: &str = "The game keeps running; close it from the game or Steam if you want it gone too.";
        match self {
            Action::Status | Action::Start => &[],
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
    /// unit name
    #[arg(long, default_value = UNIT, allow_negative_numbers = true)]
    pub unit: String,
}

/// What runs a command line and gives its exit code (an error of kind NotFound: there is no such program).
pub type Runner = dyn FnMut(&[String]) -> std::io::Result<i32>;

/// What a test caught of the lines `run` printed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Printed {
    /// Lines printed on stdout, each with its newline.
    pub stdout: String,
    /// Lines printed on stderr, each with its newline.
    pub stderr: String,
}

thread_local! {
    static RUN: RefCell<Option<Box<Runner>>> = const { RefCell::new(None) };
    static PRINTED: RefCell<Option<Printed>> = const { RefCell::new(None) };
}

/// Puts the earlier way of running commands back when dropped.
#[must_use = "the stand-in ends when this is dropped"]
pub struct RunPatch(Option<Box<Runner>>);

impl Drop for RunPatch {
    fn drop(&mut self) {
        let before = self.0.take();
        RUN.with(|r| *r.borrow_mut() = before);
    }
}

/// A stand-in for running commands on this thread (tests: so that none reaches the real systemctl), until the guard is dropped.
pub fn patch_run(run: impl FnMut(&[String]) -> std::io::Result<i32> + 'static) -> RunPatch {
    RunPatch(RUN.with(|r| r.borrow_mut().replace(Box::new(run))))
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

/// `subprocess.run(args).returncode`: the exit code, or minus the signal that ended it.
fn subprocess_run(args: &[String]) -> std::io::Result<i32> {
    use std::os::unix::process::ExitStatusExt;
    let status = std::process::Command::new(&args[0]).args(&args[1..]).status()?;
    Ok(status.code().unwrap_or_else(|| -status.signal().unwrap_or(0)))
}

/// The command line that does `action` to `unit`.
pub fn systemctl_args(action: Action, unit: &str) -> Vec<String> {
    ["systemctl", "--user"].iter().chain(action.words()).chain([&unit]).map(|w| w.to_string()).collect()
}

/// Run the command the thread's way (`patch_run`, or else for real) and say what it did. The exit code: systemctl's, or
/// 127 without systemctl; an error for any other reason it could not be run.
pub fn run(args: &ServiceArgs) -> anyhow::Result<i32> {
    let command = systemctl_args(args.action, &args.unit);
    // looked up now, so a stand-in can replace it
    let patched = RUN.with(|r| r.borrow_mut().take());
    let ran = match patched {
        Some(mut run) => {
            let ran = run(&command);
            RUN.with(|r| {
                r.borrow_mut().get_or_insert(run);
            });
            ran
        }
        None => subprocess_run(&command),
    };
    let code = match ran {
        Ok(code) => code,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            print("systemctl was not found: this only works on a systemd Linux desktop", true);
            return Ok(127);
        }
        Err(e) => return Err(anyhow!("could not run {}: {}", command.join(" "), e)),
    };
    if code == 0 {
        for line in args.action.note() {
            print(line, false);
        }
    }
    Ok(code)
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
