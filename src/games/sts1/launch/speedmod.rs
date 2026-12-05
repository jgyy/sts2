//! The first game's ModTheSpire mods of our own, built with javac against the game's jars when their source has changed
//! (`ensure`). sts2botspeed (scripts/sts1_mod/TimeScale.java; Fast Mode alone left an enemy turn at 2.6 s) runs libGDX's
//! clock STS2BOT_TIME_SCALE times faster, in steps the game's logic takes in its stride, draws at the screen's refresh rate,
//! does what the death screen's button would and CommunicationMod's "proceed" skips (unlocks, ascension, act 4), and adds
//! card numbers, keys, the stance and power text to CommunicationMod's state. sts2botachieve (Achievements.java) lets the
//! game's achievements reach Steam while it is modded. sts2botmouse (Mouse.java), only with --mouse, moves the game's cursor
//! to what each command acts on, clicking and dragging, before the command is carried out.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::logging::Logger;
use crate::{log_info, log_warning};

#[allow(non_upper_case_globals)]
static log: Logger = Logger::new("sts2bot.supervisor");

/// The environment variable that gives sts2botspeed the game clock's speed (a factor, 1 for the game's own).
pub const ENV: &str = "STS2BOT_TIME_SCALE";

/// One of our mods: its id (the jar's name and the word in ModTheSpire's --mods), its one Java class and its manifest.
struct Mod {
    id: &'static str,
    class: &'static str,
    java: &'static str,
    manifest: &'static str,
}

const SPEED: Mod = Mod { id: "sts2botspeed", class: "TimeScale", java: include_str!("../../../../scripts/sts1_mod/TimeScale.java"), manifest: include_str!("../../../../scripts/sts1_mod/sts2botspeed.json") };
const ACHIEVE: Mod = Mod { id: "sts2botachieve", class: "Achievements", java: include_str!("../../../../scripts/sts1_mod/Achievements.java"), manifest: include_str!("../../../../scripts/sts1_mod/sts2botachieve.json") };
const MODS: [&Mod; 2] = [&SPEED, &ACHIEVE];
/// The mouse pointer's mod, for ModTheSpire's --mods after the others (--mouse only).
pub(crate) const MOUSE_ID: &str = "sts2botmouse";
const MOUSE: Mod = Mod { id: MOUSE_ID, class: "Mouse", java: include_str!("../../../../scripts/sts1_mod/Mouse.java"), manifest: include_str!("../../../../scripts/sts1_mod/sts2botmouse.json") };

/// The ids for ModTheSpire's --mods, after its own two.
pub fn mod_ids() -> String {
    MODS.iter().map(|m| m.id).collect::<Vec<_>>().join(",")
}

impl Mod {
    /// What its built jar's .stamp file says while the jar is up to date: 16 hex digits of the SHA-256 of its source and manifest.
    fn stamp(&self) -> String {
        let digest = Sha256::digest(format!("{}{}", self.java, self.manifest).as_bytes());
        digest.iter().map(|b| format!("{:02x}", b)).collect::<String>()[..16].to_string()
    }
}

/// `shutil.which(name)`: the program of that name on PATH.
fn which(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(name)).find(|p| p.metadata().map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false))
}

/// What a finished program left: its exit code (minus the signal that ended it), stdout and stderr.
struct Completed {
    returncode: i64,
    stdout: String,
    stderr: String,
}

/// `subprocess.run(argv, capture_output=True, text=True, timeout=timeout)`. None: it could not be started, or it was
/// still going after `timeout` seconds (and was killed).
fn run(argv: &[String], timeout: f64) -> Option<Completed> {
    use std::os::unix::process::ExitStatusExt;
    let mut child = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().ok()?;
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
    let deadline = Instant::now() + Duration::from_secs_f64(timeout);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let returncode = status.code().map(|c| c as i64).unwrap_or_else(|| -(status.signal().unwrap_or(0) as i64));
    Some(Completed { returncode, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

/// The last `n` characters of the text with the blanks around it taken off (`text.strip()[-n:]`).
fn last(text: &str, n: usize) -> String {
    let text = text.trim();
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(n)).collect()
}

fn shown<T: std::fmt::Display>(x: &Option<T>) -> String {
    x.as_ref().map(|v| v.to_string()).unwrap_or_else(|| "None".to_string())
}

/// A directory of our own under the system's for temporary files, removed when dropped (`tempfile.TemporaryDirectory`).
struct TemporaryDirectory(PathBuf);

impl TemporaryDirectory {
    fn new() -> std::io::Result<Self> {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
        for n in 0..1000u32 {
            let path = std::env::temp_dir().join(format!("tmp-sts2bot-{}-{:08x}", std::process::id(), nanos.wrapping_add(n)));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(TemporaryDirectory(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other("no usable temporary directory name found"))
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

thread_local! {
    static ENSURE: std::cell::RefCell<Option<std::rc::Rc<dyn Fn(&Path, Option<&Path>) -> bool>>> = const { std::cell::RefCell::new(None) };
}

/// Puts the earlier `ensure` back when dropped.
#[must_use = "the override ends when this is dropped"]
pub struct EnsureGuard(Option<std::rc::Rc<dyn Fn(&Path, Option<&Path>) -> bool>>);

impl Drop for EnsureGuard {
    fn drop(&mut self) {
        ENSURE.with(|h| *h.borrow_mut() = self.0.take());
    }
}

/// `mock.patch.object(speedmod, "ensure", f)`: on this thread, until the guard is dropped.
pub fn with_ensure_hook(f: impl Fn(&Path, Option<&Path>) -> bool + 'static) -> EnsureGuard {
    EnsureGuard(ENSURE.with(|h| h.borrow_mut().replace(std::rc::Rc::new(f))))
}

/// Build and install our mods where missing or out of date. True if all of them are in place.
pub(crate) fn ensure(game_dir: &Path, mts_jar: Option<&Path>) -> bool {
    if let Some(hook) = ENSURE.with(|h| h.borrow().clone()) {
        return hook(game_dir, mts_jar);
    }
    MODS.iter().all(|m| m.ensure(game_dir, mts_jar))
}

/// The same for the mouse pointer's mod.
pub(crate) fn ensure_mouse(game_dir: &Path, mts_jar: Option<&Path>) -> bool {
    if let Some(hook) = ENSURE.with(|h| h.borrow().clone()) {
        return hook(game_dir, mts_jar);
    }
    MOUSE.ensure(game_dir, mts_jar)
}

impl Mod {
    fn ensure(&self, game_dir: &Path, mts_jar: Option<&Path>) -> bool {
        let target = game_dir.join("mods").join(format!("{}.jar", self.id));
        let stamp = target.with_extension("stamp");
        if target.is_file() && stamp.is_file() && std::fs::read_to_string(&stamp).map(|s| s.trim() == self.stamp()).unwrap_or(false) {
            return true;
        }
        let (javac, jar) = (which("javac"), which("jar"));
        let game_jar = game_dir.join("desktop-1.0.jar");
        let (javac, jar, mts_jar) = match (&javac, &jar, mts_jar) {
            (Some(javac), Some(jar), Some(mts)) if mts.is_file() && game_jar.is_file() => (javac, jar, mts),
            _ => {
                log_warning!(
                    log,
                    "cannot build the first game's mod {} (javac {}, jar {}, ModTheSpire {}, game {})",
                    self.id,
                    shown(&javac.as_ref().map(|p| p.display())),
                    shown(&jar.as_ref().map(|p| p.display())),
                    shown(&mts_jar.map(|p| p.display())),
                    if game_jar.is_file() { "True" } else { "False" }
                );
                return false;
            }
        };
        let text = |p: &Path| p.to_string_lossy().into_owned();
        let failed = |what: &str, why: &str| {
            log_warning!(log, "the first game's mod {} {}: {}", self.id, what, why);
            false
        };
        // (the source and the manifest in a temporary folder, removed when `_tmp` goes)
        let written = (|| -> std::io::Result<(TemporaryDirectory, PathBuf, PathBuf)> {
            let tmp = TemporaryDirectory::new()?;
            let src = tmp.0.join("src").join(self.id);
            std::fs::create_dir_all(&src)?;
            let file = src.join(format!("{}.java", self.class));
            std::fs::write(&file, self.java)?;
            let out = tmp.0.join("out");
            std::fs::create_dir(&out)?;
            std::fs::write(out.join("ModTheSpire.json"), self.manifest)?;
            Ok((tmp, file, out))
        })();
        let (_tmp, file, out) = match written {
            Ok(written) => written,
            Err(e) => return failed("could not be written out", &e.to_string()),
        };
        let classpath = format!("{}:{}", game_jar.display(), mts_jar.display());
        match run(&[text(javac), "--release".into(), "8".into(), "-nowarn".into(), "-cp".into(), classpath, "-d".into(), text(&out), text(&file)], 300.0) {
            Some(built) if built.returncode == 0 => {}
            Some(built) => return failed("did not compile", &last(if built.stderr.is_empty() { &built.stdout } else { &built.stderr }, 500)),
            None => return failed("did not compile", "javac did not run to its end"),
        }
        if let Some(Err(e)) = target.parent().map(std::fs::create_dir_all) {
            return failed("could not be installed", &e.to_string());
        }
        match run(&[text(jar), "cf".into(), text(&target), "-C".into(), text(&out), ".".into()], 120.0) {
            Some(packed) if packed.returncode == 0 => {}
            Some(packed) => return failed("could not be packed", &last(&packed.stderr, 300)),
            None => return failed("could not be packed", "jar did not run to its end"),
        }
        if let Err(e) = std::fs::write(&stamp, format!("{}\n", self.stamp())) {
            return failed("could not be installed", &e.to_string());
        }
        log_info!(log, "built {}", target.display());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sources and manifests as last reviewed (sts2botspeed's was the original's until Match and Keep's face-up card was
    /// added, 2026-11-28; the stepped clock and sts2botachieve came 2026-12-02): a change here is one on purpose, and rebuilds
    /// that mod at the next launch.
    #[test]
    fn the_stamps_are_the_recorded() {
        assert_eq!(MODS.map(|m| (m.id, m.stamp())), [("sts2botspeed", "b109bdaa7b7dde0e".to_string()), ("sts2botachieve", "e41f4c6cd6f109ea".to_string())]);
        assert_eq!(mod_ids(), "sts2botspeed,sts2botachieve");
        for m in [&SPEED, &ACHIEVE, &MOUSE] {
            assert!(m.java.starts_with(&format!("package {};\n\nimport", m.id)) && m.java.contains(&format!("public class {} {{", m.class)) && m.java.ends_with("}\n}\n"));
            assert!(m.manifest.starts_with(&format!("{{\n  \"modid\": \"{}\"", m.id)) && m.manifest.ends_with("]\n}\n"));
        }
    }

    #[test]
    fn an_up_to_date_mod_is_left_alone_and_a_missing_toolchain_is_said() {
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir(&mods).unwrap();
        // nothing to build with (no game jar): a warning, and no mod
        let (built, said) = crate::logging::capture(|| ensure(dir.path(), None));
        assert!(!built);
        assert_eq!(said.len(), 1);
        assert!(said[0].output().starts_with("WARNING:sts2bot.supervisor:cannot build the first game's mod sts2botspeed (javac "), "{}", said[0].output());
        assert!(said[0].message.ends_with(", ModTheSpire None, game False)"), "{}", said[0].message);
        // in place with these sources' stamps: nothing to do
        for m in MODS {
            std::fs::write(mods.join(format!("{}.jar", m.id)), b"jar").unwrap();
            std::fs::write(mods.join(format!("{}.stamp", m.id)), format!("{}\n", m.stamp())).unwrap();
        }
        let (built, said) = crate::logging::capture(|| ensure(dir.path(), None));
        assert!(built && said.is_empty());
        // another source's stamp: to be built again (and it cannot be, here)
        std::fs::write(mods.join("sts2botachieve.stamp"), "0123456789abcdef\n").unwrap();
        let (built, said) = crate::logging::capture(|| ensure(dir.path(), None));
        assert!(!built && said[0].message.starts_with("cannot build the first game's mod sts2botachieve "), "{}", said[0].message);
    }

    #[test]
    fn programs_are_run_with_their_output_kept() {
        let words = |w: &[&str]| w.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        let done = run(&words(&["/bin/sh", "-c", "echo out; echo err >&2; exit 3"]), 10.0).unwrap();
        assert_eq!((done.returncode, done.stdout.as_str(), done.stderr.as_str()), (3, "out\n", "err\n"));
        assert!(run(&words(&["/bin/sleep", "5"]), 0.1).is_none());
        assert!(run(&words(&["/nonexistent/program"]), 1.0).is_none());
        assert_eq!(which("sh").map(|p| p.file_name().unwrap().to_owned()), Some("sh".into()));
        assert_eq!(which("no-such-program-anywhere"), None);
        assert_eq!(last("  abcdé \n", 3), "cdé");
    }
}
