//! What differs between the systems the bot runs on: Linux (where it was made) and macOS. The game is the same, but Steam puts
//! it somewhere else, its program has another name, `ps` and the Steam client are not the same and Godot keeps the log in a
//! folder of its own. Everything else in the supervisor asks this module, so a test can say which system it is pretending to be
//! (`supervisor::patch(|s| s.PLATFORM = Some(Platform::Linux))`).

use std::path::PathBuf;

use super::seams::{home, SEAMS};

/// A system the bot knows how to run the game on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// A Linux desktop with Steam (and, to run unseen, gamescope).
    Linux,
    /// A Mac with the Steam app.
    MacOs,
}

impl Platform {
    /// The system this program was built for.
    pub fn current() -> Platform {
        if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        }
    }
}

/// The system the supervisor is working for: the stand-in a test put in place, else the real one.
pub fn platform() -> Platform {
    SEAMS.with(|s| s.borrow().PLATFORM).unwrap_or_else(Platform::current)
}

/// The game's folder in Steam's library.
const GAME_FOLDER: &str = "Slay the Spire 2";

impl Platform {
    /// Where Steam keeps its games by default.
    pub fn steam_library(self) -> PathBuf {
        match self {
            Platform::Linux => home().join(".local/share/Steam/steamapps/common"),
            Platform::MacOs => home().join("Library/Application Support/Steam/steamapps/common"),
        }
    }

    /// Where the game is installed by default (Steam's library, the game's folder).
    pub fn default_game_dir(self) -> PathBuf {
        self.steam_library().join(GAME_FOLDER)
    }

    /// The game's program, below the install folder.
    pub fn game_exe(self) -> &'static str {
        match self {
            Platform::Linux => "SlayTheSpire2",
            Platform::MacOs => "SlayTheSpire2.app/Contents/MacOS/Slay the Spire 2",
        }
    }

    /// The game's process, as `pgrep -x` and `pkill -x` name it (the program's file name: macOS has a space in it).
    pub fn process_name(self) -> &'static str {
        match self {
            Platform::Linux => "SlayTheSpire2",
            Platform::MacOs => "Slay the Spire 2",
        }
    }

    /// The folder (below the install folder) that holds the `data_sts2_*` folders with the game's code (`sts2.dll`).
    pub fn data_root(self) -> &'static str {
        match self {
            Platform::Linux => "",
            Platform::MacOs => "SlayTheSpire2.app/Contents/Resources",
        }
    }

    /// The folder (below the install folder) the game reads mods from.
    pub fn mods_dir(self) -> &'static str {
        match self {
            Platform::Linux => "mods",
            Platform::MacOs => "SlayTheSpire2.app/Contents/MacOS/mods",
        }
    }

    /// Where the game keeps its saves and logs (`user://`): Godot's user folder for a game that names its own.
    pub fn user_dir(self) -> PathBuf {
        match self {
            Platform::Linux => {
                let base = std::env::var("XDG_DATA_HOME").ok().filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
                    let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| home());
                    home.join(".local/share")
                });
                base.join("SlayTheSpire2")
            }
            Platform::MacOs => {
                let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_else(|_| home());
                home.join("Library/Application Support/SlayTheSpire2")
            }
        }
    }

    /// The Steam client's process, and the helper that runs its window (the game does not load the mod without them).
    pub fn steam_processes(self) -> (&'static str, &'static str) {
        match self {
            Platform::Linux => ("steam", "steamwebhelper"),
            Platform::MacOs => ("steam_osx", "Steam Helper"),
        }
    }

    /// The command that starts the game through Steam, when its program is not where it should be.
    pub fn steam_launch(self) -> &'static str {
        match self {
            Platform::Linux => "steam -applaunch 2868840",
            Platform::MacOs => "open steam://rungameid/2868840",
        }
    }

    /// Whether `--headless` can work here (it needs gamescope, which is Linux's).
    pub fn can_run_unseen(self) -> bool {
        self == Platform::Linux
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::fs::File;
    use std::rc::Rc;

    use serde_json::json;

    use super::super::testing::{env, Running};
    use super::super::*;
    use super::*;

    #[test]
    fn each_system_has_its_own_names() {
        assert_eq!(Platform::Linux.process_name(), "SlayTheSpire2");
        assert_eq!(Platform::MacOs.process_name(), "Slay the Spire 2");
        // (the process name is the program's file name: how `pgrep -x` finds the game)
        for p in [Platform::Linux, Platform::MacOs] {
            assert_eq!(std::path::Path::new(p.game_exe()).file_name().unwrap(), p.process_name());
        }
        assert!(Platform::MacOs.default_game_dir().ends_with("Library/Application Support/Steam/steamapps/common/Slay the Spire 2"));
        assert!(Platform::Linux.default_game_dir().ends_with(".local/share/Steam/steamapps/common/Slay the Spire 2"));
        assert!(Platform::Linux.can_run_unseen() && !Platform::MacOs.can_run_unseen());
        // (a program name longer than this would not match `pgrep -x`/`pkill -x`: the kernel keeps 16 characters of it)
        assert!(Platform::MacOs.process_name().len() <= 16);
    }

    #[test]
    fn a_test_can_choose_the_system() {
        let real = platform();
        for pretend in [Platform::Linux, Platform::MacOs] {
            let _p = patch(|s| s.PLATFORM = Some(pretend));
            assert_eq!(platform(), pretend);
        }
        assert_eq!(platform(), real);
    }

    /// The seams of a Mac whose programs answer as `answer` says (by program name), noting every command run.
    fn mac_running(answer: impl Fn(&[String]) -> String + 'static) -> (Patched, Rc<RefCell<Vec<Vec<String>>>>) {
        let seen: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let note = Rc::clone(&seen);
        let patched = patch(|s| {
            s.PLATFORM = Some(Platform::MacOs);
            s.environ = Some(env(&[]));
            s.set_run(move |argv, _| {
                note.borrow_mut().push(argv.to_vec());
                Ok(Completed { stdout: answer(argv), ..Default::default() })
            });
        });
        (patched, seen)
    }

    #[test]
    fn on_a_mac_a_process_is_found_by_pgrep_and_a_zombie_is_told_apart() {
        // (pgrep's pids, then ps's states for them)
        let cases: [(&str, &str, bool); 6] = [("", "", false), ("123\n", "S\n", true), ("123\n", "Z\n", false), ("123\n456\n", "Z\nS\n", true), ("123\n456\n", "Z\nZ\n", false), ("123\n", "", false)];
        for (pids, states, want) in cases {
            let (_p, seen) = mac_running(move |argv| if argv[0] == "pgrep" { pids } else { states }.to_string());
            assert_eq!(_process_running("Slay the Spire 2").unwrap(), want, "{pids:?} {states:?}");
            let seen = seen.borrow();
            assert_eq!(seen[0], ["pgrep", "-x", "Slay the Spire 2"]);
            // (nothing found: nothing to ask ps about)
            match pids {
                "" => assert_eq!(seen.len(), 1),
                _ => assert_eq!(seen[1], ["ps", "-o", "stat=", "-p", &pids.trim().replace('\n', ",")]),
            }
        }
    }

    #[test]
    fn on_a_mac_the_game_is_killed_by_the_name_of_its_program() {
        let (_p, seen) = mac_running(|_| String::new()); // (pkill says nothing, pgrep finds nothing: the game is gone)
        kill_game(10.0).unwrap();
        assert_eq!(seen.borrow()[0], ["pkill", "-x", "Slay the Spire 2"]);
        assert!(seen.borrow().iter().skip(1).all(|argv| argv == &["pgrep", "-x", "Slay the Spire 2"]));
    }

    #[test]
    fn on_a_mac_the_game_is_found_inside_its_app() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("game");
        let exe = folder.join("SlayTheSpire2.app/Contents/MacOS/Slay the Spire 2");
        let _p = patch(|s| {
            s.PLATFORM = Some(Platform::MacOs);
            s.environ = Some(env(&[("STS2_GAME_DIR", json!(folder.to_string_lossy()))]));
        });
        // not installed: through Steam
        assert_eq!(game_dir(), folder);
        assert_eq!(default_launch(), "open steam://rungameid/2868840");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "x").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        // installed: the program itself, quoted for its blank, and read back as one word
        assert_eq!(shlex_split(&default_launch()).unwrap(), [exe.to_string_lossy().to_string()]);
    }

    #[test]
    fn on_a_mac_the_game_is_started_in_its_folder_with_its_steam_id() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("SlayTheSpire2.app/Contents/MacOS/Slay the Spire 2");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let started: Rc<RefCell<Vec<(Vec<String>, Option<PathBuf>, Option<String>)>>> = Rc::default();
        let note = Rc::clone(&started);
        let _p = patch(|s| {
            s.PLATFORM = Some(Platform::MacOs);
            s.environ = Some(env(&[]));
            s.set_process_running(|_| true); // Steam is up
            s.set_popen(move |argv, kw| {
                note.borrow_mut().push((argv.to_vec(), kw.cwd.clone(), kw.env.as_ref().and_then(|e| e.get("SteamAppId").cloned())));
                Ok(Box::new(Running))
            });
        });
        launch_game(&shlex_quote(&exe.to_string_lossy())).unwrap();
        assert_eq!(*started.borrow(), [(vec![exe.to_string_lossy().to_string()], exe.parent().map(|p| p.to_path_buf()), Some("2868840".to_string()))]);
        _children(|c| c.clear());
    }

    #[test]
    fn on_a_mac_steam_is_opened_as_an_app_and_waited_for_by_its_own_process_names() {
        let up = Rc::new(Cell::new(false));
        let asked: Rc<RefCell<Vec<String>>> = Rc::default();
        let started: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let _p = patch(|s| {
            s.PLATFORM = Some(Platform::MacOs);
            s.environ = Some(env(&[]));
            let (is_up, noted) = (Rc::clone(&up), Rc::clone(&asked));
            s.set_process_running(move |name| {
                noted.borrow_mut().push(name.to_string());
                is_up.get()
            });
            let (is_up, noted) = (Rc::clone(&up), Rc::clone(&started));
            s.set_popen(move |argv, _| {
                is_up.set(true);
                noted.borrow_mut().push(argv.to_vec());
                Ok(Box::new(Running))
            });
            s.set_sleep(|_| Ok(()));
        });
        assert!(ensure_steam(60.0).unwrap());
        assert_eq!(*started.borrow(), [["open", "-g", "-a", "Steam", "--args", "-silent"]]);
        assert!(asked.borrow().iter().all(|n| n == "steam_osx" || n == "Steam Helper") && asked.borrow().iter().any(|n| n == "Steam Helper"), "{asked:?}");
        // (up already: nothing is started again)
        assert!(ensure_steam(60.0).unwrap());
        assert_eq!(started.borrow().len(), 1);
        _children(|c| c.clear());
    }

    #[test]
    fn on_a_mac_the_code_the_mod_is_built_against_is_in_the_apps_resources() {
        let d = tempfile::tempdir().unwrap();
        let game = d.path().join("game");
        let data = game.join("SlayTheSpire2.app/Contents/Resources/data_sts2_macos_arm64");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("sts2.dll"), "12345").unwrap();
        let ns: u64 = 1_700_000_000_123_456_789;
        File::options().write(true).open(data.join("sts2.dll")).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::new(ns / 1_000_000_000, (ns % 1_000_000_000) as u32)).unwrap();
        let _p = patch(|s| {
            s.PLATFORM = Some(Platform::MacOs);
            s.environ = Some(env(&[("STS2_GAME_DIR", json!(game.to_string_lossy()))]));
        });
        assert_eq!(game_fingerprint().as_deref(), Some("data_sts2_macos_arm64:5:1700000000123456789"));
    }

    #[test]
    fn headless_is_refused_on_a_mac_as_there_is_no_gamescope() {
        let _p = patch(|s| s.PLATFORM = Some(Platform::MacOs));
        let e = crate::cli::try_main(vec!["--headless".to_string()]).unwrap_err();
        assert_eq!(e.downcast_ref::<clap::Error>().map(|usage| usage.exit_code()), Some(2), "{e}");
        assert!(e.to_string().contains("gamescope"), "{e}");
    }

    #[test]
    fn the_user_folder_is_where_godot_puts_it_on_each_system() {
        // (the log's path is read from this: a wrong one would make the bot blind to the mod failing to load)
        let mac = Platform::MacOs.user_dir();
        assert!(mac.ends_with("Library/Application Support/SlayTheSpire2"), "{mac:?}");
        assert!(Platform::Linux.user_dir().ends_with("SlayTheSpire2"));
    }
}
