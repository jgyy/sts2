//! What the supervisor does to Slay the Spire 2 itself: find, start and kill the game (and Steam), keep its bridge mod built
//! against the installed game, and set up each session through the mod (`Sts2Host`).

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use serde_json::{json, Value};

use super::seams::{environ, environ_or, executable, monotonic, os_error, popen, ran, run, shlex_quote, shlex_split, sleep, which, SpawnArgs, SEAMS};
use super::{_children, _reap, log, platform, Host, Platform, Supervisor};
use crate::base::{self, splitlines, strip, JsonExt};
use crate::bot::BotError;
use crate::client::Game;
use crate::{log_debug, log_error, log_info, log_warning};

/// The game's id on Steam.
pub const STEAM_APP_ID: i64 = 2868840;
/// Starts the game through Steam on Linux (`Platform::steam_launch` has each system's).
pub const STEAM_LAUNCH: &str = "steam -applaunch 2868840";
pub(super) const STEAM_SETTLE: f64 = 10.0; // after Steam's UI is up: logging in takes a moment longer

// SteamAppId lets the directly started game attach to Steam. (No STS2_DEV_SKIP: it kept what the Timeline unlocks locked.)
pub(super) const GAME_ENV: [(&str, &str); 2] = [("SteamAppId", "2868840"), ("SteamGameId", "2868840")];

/// Where the game is installed (`$STS2_GAME_DIR`, else Steam's default library on this system).
pub(crate) fn game_dir() -> PathBuf {
    match environ_or("STS2_GAME_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => platform().default_game_dir(),
    }
}

// The bridge mod is built against the game's code: rebuilt when a game update changed it, or the game's log says it failed to load.
pub(super) const MOD_NAME: &str = "STS2_MCP";

/// (the original's: beside the package it was imported from; here: in the directory the program was built in.)
pub(super) fn INSTALL_SCRIPT() -> PathBuf {
    SEAMS.with(|s| s.borrow().INSTALL_SCRIPT.clone()).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts").join("install_mod.sh"))
}

/// The file that says which game build the mod was last built for.
pub(super) fn MOD_STAMP() -> PathBuf {
    SEAMS.with(|s| s.borrow().MOD_STAMP.clone()).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".build").join("mod_built_for"))
}

/// The game's log. (As the environment was when it was first asked for: the original's was set at import.)
pub(super) fn GAME_LOG() -> PathBuf {
    static REAL: LazyLock<PathBuf> = LazyLock::new(|| Platform::current().user_dir().join("logs").join("godot.log"));
    SEAMS.with(|s| s.borrow().GAME_LOG.clone()).unwrap_or_else(|| REAL.clone())
}

/// Changes whenever a game update replaces the code the mod is built against.
pub(super) fn game_fingerprint() -> Option<String> {
    stand_in!(game_fingerprint());
    use std::os::unix::fs::MetadataExt;
    let root = game_dir().join(platform().data_root());
    let mut names: Vec<String> = match std::fs::read_dir(&root) {
        Ok(entries) => entries.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("data_sts2_")).collect(),
        Err(_) => Vec::new(),
    };
    names.sort();
    let mut parts = Vec::new();
    for name in names {
        if let Ok(st) = std::fs::metadata(root.join(&name).join("sts2.dll")) {
            parts.push(format!("{}:{}:{}", name, st.size(), st.mtime() as i128 * 1_000_000_000 + st.mtime_nsec() as i128));
        }
    }
    let joined = parts.join(";");
    (!joined.is_empty()).then_some(joined)
}

/// True if the game files changed since the mod was last built.
pub fn mod_is_stale() -> bool {
    stand_in!(mod_is_stale());
    let Some(now) = game_fingerprint() else { return false };
    if !INSTALL_SCRIPT().exists() {
        return false;
    }
    match std::fs::read_to_string(MOD_STAMP()) {
        Ok(text) => strip(&text) != now,
        Err(_) => true,
    }
}

/// The game's log ("" if there is none, or it was last written before `since`).
pub(super) fn _game_log(since: f64) -> String {
    use std::os::unix::fs::MetadataExt;
    let path = GAME_LOG();
    let Ok(st) = std::fs::metadata(&path) else { return String::new() };
    if st.mtime() as f64 + 1e-9 * st.mtime_nsec() as f64 >= since {
        std::fs::read(&path).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default()
    } else {
        String::new()
    }
}

/// Why the game refused to load the mod, from its log (None if it did not). `since` (a `time()`) skips an older log.
/// (the original's default: `since=0.0`.)
pub fn mod_load_error(since: f64) -> Option<String> {
    stand_in!(mod_load_error(since));
    let text = _game_log(since);
    let at = text.find(&format!("Exception thrown while loading mod {MOD_NAME}"))?;
    for line in splitlines(&text[at..]).into_iter().skip(1).take(11) {
        let line = strip(line);
        if !line.is_empty() && !line.starts_with("at ") {
            return Some(line.to_string());
        }
    }
    Some("the game log does not say why".to_string())
}

/// Build the mod against the installed game and install it. True on success.
pub(super) fn rebuild_mod() -> bool {
    stand_in!(rebuild_mod());
    let script = INSTALL_SCRIPT();
    if !script.exists() {
        log_error!(log, "cannot rebuild the bridge mod: {} is missing", script.display());
        return false;
    }
    log_warning!(log, "rebuilding the bridge mod against the current game files");
    let fingerprint = game_fingerprint();
    let done = match run(&["bash".to_string(), script.to_string_lossy().into_owned()], Some(900.0)) {
        Ok(done) => done,
        Err(e) => {
            log_error!(log, "rebuilding the bridge mod failed: {}", e);
            return false;
        }
    };
    if done.returncode != 0 {
        let text = format!("{}\n{}", done.stdout, done.stderr);
        let output = splitlines(&text);
        let tail = crate::re!(r"\s*\[/.*?\]$");
        let mut errors: Vec<String> = output.iter().filter(|ln| ln.to_lowercase().contains("error")).map(|ln| tail.replace_all(strip(ln), "").into_owned()).collect();
        errors.sort();
        errors.dedup();
        let shown: Vec<String> = if errors.is_empty() { output[output.len().saturating_sub(15)..].iter().map(|s| s.to_string()).collect() } else { errors };
        log_error!(log, "the bridge mod does not build against this game version; scripts/mod_patches needs a fix for the game's changed code. Compiler said:\n  {}", shown.iter().take(15).cloned().collect::<Vec<_>>().join("\n  "));
        return false;
    }
    if let Some(fingerprint) = fingerprint.filter(|f| !f.is_empty()) {
        let stamp = MOD_STAMP();
        let made = match stamp.parent() {
            Some(parent) => std::fs::create_dir_all(parent).map_err(|e| os_error(&e, &parent.to_string_lossy())),
            None => Ok(()),
        };
        let wrote = made.and_then(|_| std::fs::write(&stamp, format!("{fingerprint}\n")).map_err(|e| os_error(&e, &stamp.to_string_lossy())));
        if let Err(e) = wrote {
            log_debug!(log, "could not record the mod build: {}", e);
        }
    }
    log_info!(log, "bridge mod rebuilt and installed");
    true
}

/// Start the game binary directly when we can find it, else go through Steam.
pub(crate) fn default_launch() -> String {
    let exe = game_dir().join(platform().game_exe());
    if executable(&exe) {
        shlex_quote(&exe.to_string_lossy())
    } else {
        platform().steam_launch().to_string()
    }
}

/// The launch command when none is given: (the original's module constant, `default_launch()` at import: here as things were
/// when it was first asked for.)
pub fn DEFAULT_LAUNCH() -> String {
    static REAL: LazyLock<String> = LazyLock::new(|| {
        let saved = SEAMS.with(|s| s.borrow_mut().environ.take());
        let found = default_launch();
        SEAMS.with(|s| s.borrow_mut().environ = saved);
        found
    });
    SEAMS.with(|s| s.borrow().DEFAULT_LAUNCH.clone()).unwrap_or_else(|| REAL.clone())
}

/// True if a live game process exists.
pub fn game_running() -> anyhow::Result<bool> {
    if let Some(f) = seam!(game_running) {
        return Ok((f.borrow_mut())());
    }
    _reap();
    _process_running(platform().process_name())
}

/// True if a live (not zombie) process of that name exists.
pub(super) fn _process_running(name: &str) -> anyhow::Result<bool> {
    if let Some(f) = seam!(_process_running) {
        return Ok((f.borrow_mut())(name));
    }
    let out = match platform() {
        Platform::Linux => ran(&["ps", "-C", name, "-o", "stat="])?.stdout,
        // (macOS's ps has no -C and no way to match a name: pgrep finds the processes, then ps says how each is doing)
        Platform::MacOs => {
            let found = ran(&["pgrep", "-x", name])?.stdout;
            let pids: Vec<&str> = splitlines(&found).into_iter().map(strip).filter(|pid| !pid.is_empty()).collect();
            if pids.is_empty() {
                return Ok(false);
            }
            ran(&["ps", "-o", "stat=", "-p", &pids.join(",")])?.stdout
        }
    };
    Ok(splitlines(&out).iter().any(|line| !strip(line).is_empty() && !strip(line).starts_with('Z')))
}

/// The mod refused the action.
pub(super) fn _failed(result: &Value) -> bool {
    result["status"] == "error" || result.has("error")
}

/// Kill the game: politely, then after `grace` seconds by force. (the original's default: `grace=10.0`.)
pub fn kill_game(grace: f64) -> Result<(), BotError> {
    stand_in!(kill_game(grace) => Ok(()));
    let name = platform().process_name();
    ran(&["pkill", "-x", name])?;
    let deadline = monotonic() + grace;
    while monotonic() < deadline && game_running()? {
        sleep(0.5)?;
    }
    if game_running()? {
        ran(&["pkill", "-9", "-x", name])?;
        sleep(1.0)?;
    }
    Ok(())
}

/// The animation speeds the mod knows, fastest first.
pub const FAST_MODES: [&str; 3] = ["instant", "fast", "normal"];

/// Ask the game for an animation speed through the mod, until it exits (Steam cloud sync restores an edited prefs.save).
pub fn set_fast_mode(client: &mut dyn Game, mode: &str) -> Result<bool, BotError> {
    let mut result = client.act("set_fast_mode", &json!({"mode": mode}))?;
    // Straight after a launch the game has not read its preferences yet; it is ready a few seconds later.
    for _ in 0..20 {
        if !result["error"].text().contains("not loaded") {
            break;
        }
        sleep(1.0)?;
        result = client.act("set_fast_mode", &json!({"mode": mode}))?;
    }
    if _failed(&result) {
        log_warning!(log, "could not set fast mode {} ({}); re-run scripts/install_mod.sh to update the mod", base::str_repr(mode), base::str_of(&result["error"]));
        return Ok(false);
    }
    log_info!(log, "fast mode: {}", mode);
    Ok(true)
}

crate::defaults! {
    /// `set_light_graphics`'s keyword arguments, with the original's defaults.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(crate) struct SetLightGraphicsArgs { pub(crate) width: i64 = 960, pub(crate) height: i64 = 540, pub(crate) maximize: bool = true, pub(crate) fullscreen: bool }
}

/// Full screen (or a maximised or `width` x `height` window), no anti-aliasing, uncapped frame rate, for this session (cheaper frames, faster answers).
pub(crate) fn set_light_graphics(client: &mut dyn Game, args: SetLightGraphicsArgs) -> Result<bool, BotError> {
    let SetLightGraphicsArgs { width, height, maximize, fullscreen } = args;
    let result = client.act("set_light_graphics", &json!({"width": width, "height": height, "maximize": maximize, "fullscreen": fullscreen}))?;
    if _failed(&result) {
        log_warning!(log, "could not switch to light graphics ({}); re-run scripts/install_mod.sh", base::str_of(&result["error"]));
        return Ok(false);
    }
    if fullscreen && !result["fullscreen"].truthy() {
        log_warning!(log, "the installed mod cannot go full screen; re-run scripts/install_mod.sh");
    } else if maximize && !result["maximized"].truthy() {
        log_warning!(log, "the installed mod cannot maximise the window; re-run scripts/install_mod.sh");
    }
    let size = if fullscreen && result["fullscreen"].truthy() {
        "full screen".to_string()
    } else if maximize {
        "maximised window".to_string()
    } else {
        format!("{width}x{height}")
    };
    log_info!(log, "light graphics: {} (was {:.0} fps)", size, result["fps_before"].float());
    Ok(true)
}

/// Run the game's own clock (its timers between moves, rooms and rewards) `scale` times faster, for this session.
pub fn set_time_scale(client: &mut dyn Game, scale: f64) -> Result<bool, BotError> {
    let result = client.act("set_time_scale", &json!({"scale": scale}))?;
    if _failed(&result) {
        log_warning!(log, "could not set the time scale ({}); re-run scripts/install_mod.sh to update the mod", base::str_of(&result["error"]));
        return Ok(false);
    }
    log_info!(log, "time scale: x{}", base::float_g(scale));
    Ok(true)
}

/// Draw `fps` frames a second (negative: the screen's refresh rate) and only process the others (the mod's McpMod.Pace.cs): the
/// game steps several times between two pictures, so a fast clock stays smooth. For this session.
pub(super) fn set_render_fps(client: &mut dyn Game, fps: f64) -> Result<bool, BotError> {
    let result = client.act("set_render_fps", &json!({"fps": fps}))?;
    if _failed(&result) {
        log_warning!(log, "could not set the render rate ({}); re-run scripts/install_mod.sh to update the mod", base::str_of(&result["error"]));
        return Ok(false);
    }
    log_info!(log, "drawing {} frames a second{}", base::str_of(&result["render_fps"]), if fps < 0.0 { " (the screen's rate)" } else { "" });
    Ok(true)
}

/// Show, or not, the mod's mouse pointer (McpMod.Mouse.cs) clicking and dragging before each action, for this session.
fn set_mouse(client: &mut dyn Game, on: bool) -> Result<(), BotError> {
    let result = client.act("set_mouse", &json!({"on": on}))?;
    if !_failed(&result) {
        log_info!(log, "mouse pointer: {}", if on { "on" } else { "off" });
    } else if on {
        log_warning!(log, "could not show the mouse pointer ({}); re-run scripts/install_mod.sh to update the mod", base::str_of(&result["error"]));
    }
    Ok(())
}

/// Under systemd, Steam and the game get a scope of their own: restarting the bot's service leaves them running.
pub fn _detached(argv: &[String]) -> Vec<String> {
    if environ_or("INVOCATION_ID").is_some() && which("systemd-run").is_some_and(|w| !w.is_empty()) {
        let mut out: Vec<String> = ["systemd-run", "--user", "--scope", "--quiet", "--collect", "--"].iter().map(|w| w.to_string()).collect();
        out.extend(argv.iter().cloned());
        return out;
    }
    argv.to_vec()
}

/// Start a process of its own (Steam, the game) and remember it, to reap it when it dies.
/// (Its output goes nowhere unless the caller keeps it.)
pub fn _spawn(argv: &[String], kw: SpawnArgs) -> std::io::Result<()> {
    stand_in!(_spawn(argv, kw));
    let child = popen(&_detached(argv), &kw)?;
    _children(|children| children.push(child));
    Ok(())
}

/// Start the Steam client if it is not running and wait until it is ready (without it the game never loads the mod).
/// (the original's default: `timeout=180.0`.)
pub(super) fn ensure_steam(timeout: f64) -> Result<bool, BotError> {
    let (client, helper) = platform().steam_processes();
    if _process_running(client)? {
        return Ok(true);
    }
    // (on a Mac there is no `steam` command: the Steam app is opened, without bringing its window to the front)
    let (program, argv) = match platform() {
        Platform::Linux => {
            let Some(steam) = which("steam").filter(|s| !s.is_empty()) else {
                log_error!(log, "Steam is not running and no `steam` command was found to start it");
                return Ok(false);
            };
            (steam.clone(), vec![steam, "-silent".to_string()])
        }
        Platform::MacOs => ("open".to_string(), ["open", "-g", "-a", "Steam", "--args", "-silent"].iter().map(|w| w.to_string()).collect()),
    };
    log_info!(log, "Steam is not running; starting it");
    if let Err(e) = _spawn(&argv, SpawnArgs::default()) {
        log_error!(log, "could not start Steam: {}", os_error(&e, &program));
        return Ok(false);
    }
    let deadline = monotonic() + timeout;
    while monotonic() < deadline {
        if _process_running(client)? && _process_running(helper)? {
            // (its UI: up once Steam has updated itself)
            sleep(STEAM_SETTLE)?;
            log_info!(log, "Steam is up");
            return Ok(true);
        }
        sleep(2.0)?;
    }
    log_error!(log, "Steam did not come up within {:.0}s (is it logged in?)", timeout);
    Ok(false)
}

/// Settings files of every save profile the game may be using (Steam's and the offline default's).
fn settings_files(user_dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for profiles in ["steam", "default"] {
        let Ok(entries) = std::fs::read_dir(user_dir.join(profiles)) else { continue };
        let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        files.extend(dirs.into_iter().map(|d| d.join("settings.save")).filter(|f| f.is_file()));
    }
    files
}

/// Answers the game's first-start popups for the player, so that nothing waits on a click: the early access disclaimer
/// (`seen_ea_disclaimer`) and the "this game runs mods" dialog. Without the second the game logs "Skipping loading mod ... user has
/// not yet seen the mods warning" and the bot never gets an API. Sets both in each profile's `settings.save` (keeping the mods
/// it lists). The game must not be running (it rewrites the file when it quits). Returns the files changed.
pub(super) fn accept_game_prompts(user_dir: &Path) -> Vec<PathBuf> {
    let mut changed = Vec::new();
    for file in settings_files(user_dir) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Ok(mut settings) = serde_json::from_str::<Value>(&text) else { continue };
        let Some(object) = settings.as_object_mut() else { continue };
        let mut edited = false;
        if object.get("seen_ea_disclaimer").and_then(Value::as_bool) != Some(true) {
            object.insert("seen_ea_disclaimer".to_string(), json!(true));
            edited = true;
        }
        match object.get_mut("mod_settings") {
            Some(Value::Object(mods)) => {
                if mods.get("mods_enabled").and_then(Value::as_bool) != Some(true) {
                    mods.insert("mods_enabled".to_string(), json!(true));
                    edited = true;
                }
            }
            _ => {
                object.insert("mod_settings".to_string(), json!({"mods_enabled": true, "mod_list": []}));
                edited = true;
            }
        }
        if !edited {
            continue;
        }
        let Ok(out) = serde_json::to_string_pretty(&settings) else { continue };
        let tmp = file.with_extension("save.tmp");
        match std::fs::write(&tmp, out).and_then(|()| std::fs::rename(&tmp, &file)) {
            Ok(()) => {
                log_info!(log, "accepted the game's early access and mod-loading popups in {}", file.display());
                changed.push(file);
            }
            Err(e) => log_warning!(log, "could not accept the game's popups in {}: {}", file.display(), e),
        }
    }
    changed
}

/// Start the game with `cmd` (Steam first, when the game is started directly).
/// Err (`BotError::System`) for a launch command that cannot be read or a program that cannot be started.
pub fn launch_game(cmd: &str) -> Result<(), BotError> {
    stand_in!(launch_game(cmd) => Ok(()));
    let argv = shlex_split(cmd)?;
    let Some(first) = argv.first() else { return Err(anyhow::anyhow!("the launch command is empty").into()) };
    // (the game among the words, where a wrapper such as --headless's gamescope comes first)
    let name = platform().process_name();
    let exe = PathBuf::from(argv.iter().find(|a| Path::new(a).file_name().is_some_and(|n| n == name)).unwrap_or(first));
    if exe.file_name().is_some_and(|n| n == name) {
        ensure_steam(180.0)?; // `steam -applaunch ...` starts Steam by itself
    }
    accept_game_prompts(&platform().user_dir());
    log_info!(log, "launching game: {}", cmd);
    let mut env = environ();
    for (k, v) in GAME_ENV {
        env.insert(k.to_string(), v.to_string());
    }
    env.shift_remove("STS2_DEV_SKIP");
    let cwd = exe.parent().filter(|p| exe.is_absolute() && p.is_dir()).map(|p| p.to_path_buf());
    _spawn(&argv, SpawnArgs { cwd, env: Some(env), out: None }).map_err(|e| anyhow::anyhow!(os_error(&e, first)))?;
    Ok(())
}

/// What the supervisor needs to know about Slay the Spire 2 (calls look the module's functions up, so tests can replace them).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Sts2Host;

impl Host for Sts2Host {
    fn name(&self) -> &'static str {
        "Slay the Spire 2"
    }

    fn heals_mod(&self) -> bool {
        true // the bridge mod can be rebuilt by the supervisor
    }

    fn running(&self) -> Result<bool, BotError> {
        Ok(game_running()?)
    }

    fn launch(&self, cmd: &str) -> Result<(), BotError> {
        launch_game(cmd)
    }

    fn kill(&self) -> Result<(), BotError> {
        kill_game(10.0)
    }

    fn mod_is_stale(&self) -> bool {
        mod_is_stale()
    }

    fn rebuild_mod(&self) -> bool {
        rebuild_mod()
    }

    fn mod_load_error(&self, since: f64) -> Option<String> {
        mod_load_error(since)
    }

    /// True if the game came up without the Steam client it needs (its log says so).
    /// (A `ps` that cannot be run counts as Steam running: this only chooses a hint.)
    fn missing_steam(&self, since: f64) -> bool {
        !_process_running(platform().steam_processes().0).unwrap_or(true) && _game_log(since).contains("Steam is probably not running")
    }

    fn no_api_hint(&self) -> String {
        "Is the STS2_MCP mod installed and are mods enabled in the game's settings?".to_string()
    }

    /// Session settings, sent each time the bot (re)connects.
    fn configure(&self, sup: &mut Supervisor) -> Result<(), BotError> {
        let client = Rc::clone(&sup.client);
        if let Some(mode) = sup.fast_mode.clone().filter(|m| !m.is_empty()) {
            set_fast_mode(&mut *client.borrow_mut(), &mode)?;
        }
        if sup.light_graphics {
            set_light_graphics(&mut *client.borrow_mut(), SetLightGraphicsArgs { maximize: !sup.small_window, fullscreen: sup.fullscreen && !sup.small_window, ..Default::default() })?;
        }
        if let Some(on) = sup.mouse {
            set_mouse(&mut *client.borrow_mut(), on)?;
        }
        // (with the pointer the clock is set even to 1: an earlier session of this game may have left it fast)
        if sup.time_scale != 0.0 && (sup.time_scale != 1.0 || sup.mouse == Some(true)) && set_time_scale(&mut *client.borrow_mut(), sup.time_scale)? {
            sup.bot.time_scale = sup.time_scale; // the bot keeps it set: the game resets it
        }
        if sup.render_fps != 0.0 {
            set_render_fps(&mut *client.borrow_mut(), sup.render_fps)?;
        }
        Ok(())
    }
}
