use std::cell::RefCell;
use std::rc::Rc;

use sts2bot::supervisor::service::{self, Action, Printed, RunPatch};

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

/// Never let a test reach the real systemctl: that would stop the live bot.
fn no_systemctl() -> RunPatch {
    service::patch_run(|_| panic!("tests must not run systemctl"))
}

/// `sts2bot service WORDS` with systemctl's part played by `rc` (None: there is no systemctl): the exit code, what
/// systemctl was asked and what was printed.
fn service(words: &[&str], rc: Option<i32>) -> (i32, Vec<Vec<String>>, Printed) {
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
