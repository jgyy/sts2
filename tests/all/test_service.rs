use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use indexmap::IndexMap;
use sts2bot::supervisor::service::{self, Action, Printed, RunPatch};
use sts2bot::supervisor::{self, Platform};

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// Never let a test reach the real systemctl: that would stop the live bot.
fn no_systemctl() -> RunPatch {
    service::patch_run(|_| panic!("tests must not run systemctl"))
}

/// `sts2bot service WORDS` on Linux with systemctl's part played by `rc` (None: there is no systemctl): the exit code, what
/// systemctl was asked and what was printed.
fn service(words: &[&str], rc: Option<i32>) -> (i32, Vec<Vec<String>>, Printed) {
    let _linux = supervisor::patch(|s| s.PLATFORM = Some(Platform::Linux));
    let calls: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
    let seen = Rc::clone(&calls);
    let _guard = service::patch_run(move |a| {
        seen.borrow_mut().push(a.to_vec());
        rc.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "systemctl"))
    });
    let (code, printed) = service::capture_print(|| sts2bot::cli::main(args(&[&["service"], words].concat())));
    let calls = calls.borrow().clone();
    (code, calls, printed)
}

#[test]
fn test_disable_stops_the_unit_and_keeps_it_from_starting_at_login() {
    let (code, calls, _printed) = service(&["disable"], Some(0));
    assert_eq!(code, 0);
    assert_eq!(calls, vec![args(&["systemctl", "--user", "disable", "--now", "sts2bot"])]);
}

#[test]
fn test_each_action_maps_to_its_systemctl_command() {
    let expected: [(Action, &[&str]); 5] = [
        (Action::Status, &["systemctl", "--user", "status", "--no-pager", "--lines=0", "sts2bot"]),
        (Action::Start, &["systemctl", "--user", "start", "sts2bot"]),
        (Action::Stop, &["systemctl", "--user", "stop", "sts2bot"]),
        (Action::Enable, &["systemctl", "--user", "enable", "--now", "sts2bot"]),
        (Action::Disable, &["systemctl", "--user", "disable", "--now", "sts2bot"]),
    ];
    for (action, want) in expected {
        assert_eq!(service::systemctl_args(action, service::UNIT), args(want));
    }
}

#[test]
fn test_a_failing_systemctl_gives_its_exit_code_and_no_success_note() {
    let (code, _calls, printed) = service(&["disable"], Some(5));
    assert_eq!(code, 5);
    assert_eq!(printed, Printed::default());
}

#[test]
fn test_unknown_action_is_refused() {
    let _guard = no_systemctl();
    // (clap's usage error: exit code 2, and nothing was run)
    assert_eq!(sts2bot::cli::main(args(&["service", "restart"])), 2);
}

#[test]
fn test_a_missing_systemctl_says_so() {
    let (code, _calls, printed) = service(&["stop"], None);
    assert_eq!(code, 127);
    assert!(printed.stderr.contains("systemctl was not found"));
    assert_eq!(printed.stdout, "");
}

#[test]
fn test_another_unit_can_be_named() {
    let (code, calls, printed) = service(&["enable", "--unit", "other"], Some(0));
    assert_eq!(code, 0);
    assert_eq!(calls, vec![args(&["systemctl", "--user", "enable", "--now", "other"])]);
    assert_eq!(printed.stdout, "The bot is started now and at every login.\n");
}

#[test]
fn test_install_writes_the_unit_for_this_checkout_and_tells_systemd() {
    let home = tempfile::tempdir().unwrap();
    let _home = supervisor::patch(|s| s.environ = Some(IndexMap::from([("HOME".to_string(), home.path().to_string_lossy().into_owned())])));
    let (code, calls, printed) = service(&["install"], Some(0));
    assert_eq!(code, 0);
    assert_eq!(calls, vec![args(&["systemctl", "--user", "daemon-reload"])]);
    let file = home.path().join(".config/systemd/user/sts2bot.service");
    let unit = std::fs::read_to_string(&file).unwrap();
    assert!(unit.contains(&format!("WorkingDirectory={}\n", env!("CARGO_MANIFEST_DIR"))));
    assert!(unit.contains(&format!(" {}/target/release/sts2bot\n", env!("CARGO_MANIFEST_DIR"))));
    assert!(!unit.contains("@REPO@"));
    assert_eq!(printed.stdout, format!("Installed {}\nStart it now and at every login with: sts2bot service enable\n", file.display()));
}

// On a Mac: the launchd agent.

/// The launchd a test plays.
#[derive(Clone, Copy, Default)]
struct Launchd {
    /// it has the agent loaded
    loaded: bool,
    /// the launchctl word that fails, and its exit code
    fail: Option<(&'static str, i32)>,
    /// the agent stays loaded after `bootout` (the bot does not end)
    lingers: bool,
    /// there is no launchctl
    missing: bool,
}

/// What `launchctl print` says of a loaded agent (shortened).
const PRINT: &str =
    "gui/501/jgyy.sts2bot = {\n\tactive count = 1\n\tpath = /Users/me/Library/LaunchAgents/jgyy.sts2bot.plist\n\tstate = running\n\n\tprogram = /bin/sh\n\tpid = 4242\n\truns = 2\n\tlast exit code = 130\n\tendpoints = {\n\t\tstate = other\n\t}\n}\n";

/// `sts2bot service WORDS` on a Mac whose home is `home` and whose launchd the test plays: the exit code, the launchctl
/// command lines in the order asked (the home written `~`, the user's session `gui/UID`) and what was printed.
fn mac(home: &Path, launchd: Launchd, words: &[&str]) -> (i32, Vec<String>, Printed) {
    let _mac = supervisor::patch(|s| {
        s.PLATFORM = Some(Platform::MacOs);
        s.environ = Some(IndexMap::from([("HOME".to_string(), home.to_string_lossy().into_owned()), ("PATH".to_string(), "/Users/me/bin:/usr/bin".to_string())]));
        s.set_sleep(|_| Ok(()));
    });
    let calls: Rc<RefCell<Vec<String>>> = Rc::default();
    let loaded = Rc::new(Cell::new(launchd.loaded));
    let missing = || std::io::Error::new(std::io::ErrorKind::NotFound, "launchctl");
    let tidy = {
        let home = home.to_string_lossy().into_owned();
        move |a: &[String]| {
            let line = a.join(" ").replace(&home, "~");
            match line.split_once("gui/") {
                Some((before, after)) => format!("{before}gui/UID{}", after.trim_start_matches(|c: char| c.is_ascii_digit())),
                None => line,
            }
        }
    };
    let (seen, has, name) = (Rc::clone(&calls), Rc::clone(&loaded), tidy.clone());
    let _ask = service::patch_ask(move |a| {
        seen.borrow_mut().push(name(a));
        match (launchd.missing, has.get()) {
            (true, _) => Err(missing()),
            (false, true) => Ok((0, PRINT.to_string())),
            (false, false) => Ok((113, "Could not find service \"jgyy.sts2bot\" in domain for user gui: 501\n".to_string())),
        }
    });
    let (seen, has) = (Rc::clone(&calls), Rc::clone(&loaded));
    let _run = service::patch_run(move |a| {
        seen.borrow_mut().push(tidy(a));
        if launchd.missing {
            return Err(missing());
        }
        if let Some((_, code)) = launchd.fail.filter(|(word, _)| a[1] == *word) {
            return Ok(code);
        }
        match a[1].as_str() {
            "bootstrap" => has.set(true),
            "bootout" if !launchd.lingers => has.set(false),
            _ => {}
        }
        Ok(0)
    });
    let (code, printed) = service::capture_print(|| sts2bot::cli::main(args(&[&["service"], words].concat())));
    let calls = calls.borrow().clone();
    (code, calls, printed)
}

const AGENT: &str = "gui/UID/jgyy.sts2bot";
const PLIST: &str = "~/Library/LaunchAgents/jgyy.sts2bot.plist";

#[test]
fn test_on_a_mac_disable_works_with_nothing_installed() {
    let home = tempfile::tempdir().unwrap();
    let (code, calls, printed) = mac(home.path(), Launchd::default(), &["disable"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl disable {AGENT}")]);
    assert!(printed.stdout.starts_with("The bot is stopped and will not start at login."));
    assert_eq!(printed.stderr, "");
}

#[test]
fn test_on_a_mac_disable_unloads_a_running_agent_and_waits_for_it_to_be_gone() {
    let home = tempfile::tempdir().unwrap();
    let (code, calls, _printed) = mac(home.path(), Launchd { loaded: true, ..Default::default() }, &["disable"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl bootout {AGENT}"), format!("launchctl print {AGENT}"), format!("launchctl disable {AGENT}")]);
}

#[test]
fn test_on_a_mac_stop_unloads_the_agent_until_the_next_login() {
    let home = tempfile::tempdir().unwrap();
    let (code, calls, printed) = mac(home.path(), Launchd { loaded: true, ..Default::default() }, &["stop"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl bootout {AGENT}"), format!("launchctl print {AGENT}")]);
    assert!(printed.stdout.starts_with("The bot is stopped until you start it again or log in next time.\n"));
    // not loaded: nothing to stop
    let (code, calls, _printed) = mac(home.path(), Launchd::default(), &["stop"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}")]);
}

#[test]
fn test_on_a_mac_a_bot_that_does_not_end_is_said_and_still_disabled() {
    let home = tempfile::tempdir().unwrap();
    let (code, calls, printed) = mac(home.path(), Launchd { loaded: true, lingers: true, ..Default::default() }, &["disable"]);
    assert_eq!(code, 0);
    assert_eq!(calls.last().unwrap(), &format!("launchctl disable {AGENT}"));
    assert_eq!(printed.stderr, "launchd is still stopping the bot\n");
}

#[test]
fn test_on_a_mac_install_writes_the_agent_for_this_checkout() {
    let home = tempfile::tempdir().unwrap();
    let (code, calls, printed) = mac(home.path(), Launchd::default(), &["install"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}")], "launchd is only asked, not told");
    let file = home.path().join("Library/LaunchAgents/jgyy.sts2bot.plist");
    let agent = std::fs::read_to_string(&file).unwrap();
    assert!(agent.contains("<string>jgyy.sts2bot</string>"));
    assert!(agent.contains(&format!("<string>{}/target/release/sts2bot</string>", env!("CARGO_MANIFEST_DIR"))));
    assert!(agent.contains(&format!("<string>{}/.local/state/sts2bot/service.log</string>", home.path().display())));
    assert!(agent.contains("<string>/Users/me/bin:/usr/bin:/opt/homebrew/bin:"), "the PATH install was run with, then Homebrew's");
    assert!(!agent.contains("@LABEL@") && !agent.contains("@REPO@") && !agent.contains("@LOG@") && !agent.contains("@PATH@"));
    assert!(home.path().join(".local/state/sts2bot").is_dir(), "launchd does not make the folder its output goes to");
    assert_eq!(printed.stdout, format!("Installed {}\nStart it now and at every login with: sts2bot service enable\n", file.display()));
    // (over a running agent: the one loaded is still the one installed before)
    let (code, _calls, printed) = mac(home.path(), Launchd { loaded: true, ..Default::default() }, &["install"]);
    assert_eq!(code, 0);
    assert!(printed.stdout.ends_with("sts2bot service stop, then start, to run this one.\n"));
}

/// macOS itself reads the agent as a property list.
#[cfg(target_os = "macos")]
#[test]
fn test_the_agent_is_a_property_list() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("agent.plist");
    std::fs::write(&file, service::agent_text("jgyy.sts2bot", Path::new("/Users/me/a & b/sts2"), Path::new("/Users/me/<logs>"), "/opt/homebrew/bin:/usr/bin")).unwrap();
    let read = |key: &str| {
        let out = std::process::Command::new("/usr/bin/plutil").args(["-extract", key, "raw", "-o", "-"]).arg(&file).output().unwrap();
        assert!(out.status.success(), "{key}: {}", String::from_utf8_lossy(&out.stdout));
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    };
    assert_eq!(read("Label"), "jgyy.sts2bot");
    assert_eq!(read("ProgramArguments.0"), "/Users/me/a & b/sts2/target/release/sts2bot");
    assert_eq!(read("WorkingDirectory"), "/Users/me/a & b/sts2");
    assert_eq!(read("EnvironmentVariables.PATH"), "/opt/homebrew/bin:/usr/bin");
    assert_eq!(read("StandardErrorPath"), "/Users/me/<logs>/service.log");
    assert_eq!(read("KeepAlive"), "true");
}

#[test]
fn test_on_a_mac_enable_needs_the_agent_installed() {
    let home = tempfile::tempdir().unwrap();
    for action in ["enable", "start"] {
        let (code, calls, printed) = mac(home.path(), Launchd::default(), &[action]);
        assert_eq!(code, 1);
        assert_eq!(calls, [format!("launchctl print {AGENT}")]);
        assert!(printed.stderr.ends_with("jgyy.sts2bot.plist is not there: run sts2bot service install first\n"));
        assert_eq!(printed.stdout, "");
    }
}

#[test]
fn test_on_a_mac_enable_loads_the_agent_now_and_at_every_login() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(mac(home.path(), Launchd::default(), &["install"]).0, 0);
    let (code, calls, printed) = mac(home.path(), Launchd::default(), &["enable"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl enable {AGENT}"), format!("launchctl bootstrap gui/UID {PLIST}")]);
    assert_eq!(printed.stdout, "The bot is started now and at every login.\n");
    // already loaded: it is only made sure to run
    let (code, calls, _printed) = mac(home.path(), Launchd { loaded: true, ..Default::default() }, &["enable"]);
    assert_eq!(code, 0);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl enable {AGENT}"), format!("launchctl kickstart {AGENT}")]);
}

#[test]
fn test_on_a_mac_a_failing_launchctl_gives_its_exit_code_and_no_success_note() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(mac(home.path(), Launchd::default(), &["install"]).0, 0);
    let (code, calls, printed) = mac(home.path(), Launchd { fail: Some(("bootstrap", 5)), ..Default::default() }, &["start"]);
    assert_eq!(code, 5);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl bootstrap gui/UID {PLIST}")]);
    assert_eq!(printed.stdout, "");
    assert!(printed.stderr.contains("sts2bot service enable"), "a disabled agent is the usual reason");
    // (a step that fails ends it: the agent is not disabled when it could not be unloaded)
    let (code, calls, printed) = mac(home.path(), Launchd { loaded: true, fail: Some(("bootout", 9)), ..Default::default() }, &["disable"]);
    assert_eq!(code, 9);
    assert_eq!(calls, [format!("launchctl print {AGENT}"), format!("launchctl bootout {AGENT}")]);
    assert_eq!(printed, Printed::default());
}

#[test]
fn test_on_a_mac_status_says_whether_the_bot_runs() {
    let home = tempfile::tempdir().unwrap();
    let (code, calls, printed) = mac(home.path(), Launchd::default(), &["status"]);
    assert_eq!(code, 3, "as systemctl's for a unit that is not running");
    assert_eq!(calls, [format!("launchctl print {AGENT}")]);
    assert_eq!(printed.stdout, "The bot's service is not running and not installed (sts2bot service install).\n");
    assert_eq!(mac(home.path(), Launchd::default(), &["install"]).0, 0);
    let (code, _calls, printed) = mac(home.path(), Launchd::default(), &["status"]);
    assert_eq!(code, 3);
    assert_eq!(printed.stdout, "The bot's service is not running (start it with: sts2bot service start).\n");
    let (code, _calls, printed) = mac(home.path(), Launchd { loaded: true, ..Default::default() }, &["status"]);
    assert_eq!(code, 0);
    assert_eq!(printed.stdout, format!("jgyy.sts2bot ({}/Library/LaunchAgents/jgyy.sts2bot.plist)\n  state = running\n  pid = 4242\n  runs = 2\n  last exit code = 130\n", home.path().display()));
}

#[test]
fn test_on_a_mac_a_missing_launchctl_says_so() {
    let home = tempfile::tempdir().unwrap();
    let (code, _calls, printed) = mac(home.path(), Launchd { missing: true, ..Default::default() }, &["stop"]);
    assert_eq!(code, 127);
    assert!(printed.stderr.contains("launchctl was not found"));
    assert_eq!(printed.stdout, "");
}

#[test]
fn test_on_a_mac_another_unit_is_another_agent() {
    let home = tempfile::tempdir().unwrap();
    assert_eq!(mac(home.path(), Launchd::default(), &["install", "--unit", "other"]).0, 0);
    assert!(std::fs::read_to_string(home.path().join("Library/LaunchAgents/jgyy.other.plist")).unwrap().contains("<string>jgyy.other</string>"));
    let (code, calls, _printed) = mac(home.path(), Launchd::default(), &["start", "--unit", "other"]);
    assert_eq!(code, 0);
    assert_eq!(calls, ["launchctl print gui/UID/jgyy.other", "launchctl bootstrap gui/UID ~/Library/LaunchAgents/jgyy.other.plist"]);
    // (a name that is no file name is refused before anything is asked or written)
    let (code, calls, _printed) = mac(home.path(), Launchd::default(), &["install", "--unit", "../x"]);
    assert_eq!(code, 1);
    assert!(calls.is_empty());
}

#[test]
fn test_the_agents_path_has_homebrew_and_dotnet() {
    let path = service::agent_path("/Users/me/bin:/usr/bin::/opt/homebrew/bin", Path::new("/Users/me"));
    assert_eq!(path, "/Users/me/bin:/usr/bin:/opt/homebrew/bin:/usr/local/bin:/usr/local/share/dotnet:/Users/me/.dotnet:/bin:/usr/sbin:/sbin");
    assert!(service::agent_path("", Path::new("/Users/me")).starts_with("/opt/homebrew/bin:"));
}

#[test]
fn test_as_the_agent_the_bot_keeps_the_mac_awake_while_it_lives() {
    let started: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
    let seen = Rc::clone(&started);
    let _spawn = supervisor::patch(|s| {
        s.set_spawn(move |argv, _kw| {
            seen.borrow_mut().push(argv.to_vec());
            Ok(())
        })
    });
    service::keep_awake().unwrap();
    assert_eq!(*started.borrow(), [args(&["/usr/bin/caffeinate", "-i", "-w", &std::process::id().to_string()])]);
}

#[test]
fn test_the_bot_knows_when_launchd_runs_it_as_the_agent() {
    let named = |name: Option<&str>| {
        let _env = supervisor::patch(|s| s.environ = Some(name.map(|n| ("XPC_SERVICE_NAME".to_string(), n.to_string())).into_iter().collect()));
        service::under_launchd()
    };
    assert!(named(Some("jgyy.sts2bot")));
    assert!(named(Some("jgyy.other")));
    assert!(!named(Some("0")), "a terminal's");
    assert!(!named(Some("application.com.apple.Terminal.1152921500311879969.1")));
    assert!(!named(None));
}
