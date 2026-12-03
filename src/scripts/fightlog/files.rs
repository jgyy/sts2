//! Where the bot's logs are and how the scripts read them (shared with decklog, relearn and the audits).

use std::cell::RefCell;
use std::path::PathBuf;

use anyhow::{anyhow, Result};
use serde_json::Value;

use crate::base;

thread_local! {
    static STATE_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Puts the earlier directory back when dropped.
#[cfg(test)]
pub(crate) struct StateGuard(Option<PathBuf>);

#[cfg(test)]
impl Drop for StateGuard {
    fn drop(&mut self) {
        STATE_DIR.with(|s| *s.borrow_mut() = self.0.take());
    }
}

/// On this thread, the bot's state directory is `dir` whatever `STS2BOT_STATE` and the home directory say (tests).
#[cfg(test)]
pub(crate) fn with_state(dir: impl Into<PathBuf>) -> StateGuard {
    StateGuard(STATE_DIR.with(|s| s.replace(Some(dir.into()))))
}

/// `os.path.expanduser(path)` ("~" and "~/..."; another user's "~name" is left as it is).
fn expanduser(path: &str) -> String {
    if path == "~" || path.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            let home = home.to_string_lossy();
            let home = if home.len() > 1 { home.trim_end_matches('/') } else { &home };
            return format!("{}{}", home, &path[1..]);
        }
    }
    path.to_string()
}

/// `Path.home() / ".local/state/sts2bot"`: where the scripts that take no `STS2BOT_STATE` look.
pub(crate) fn state_home() -> PathBuf {
    match STATE_DIR.with(|s| s.borrow().clone()) {
        Some(dir) => dir,
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state/sts2bot"),
    }
}

/// The original's `LOGS`: `STS2BOT_STATE`, or ~/.local/state/sts2bot/.
pub(super) fn LOGS() -> String {
    match STATE_DIR.with(|s| s.borrow().clone()) {
        Some(dir) => dir.to_string_lossy().into_owned(),
        None => expanduser(&std::env::var("STS2BOT_STATE").unwrap_or_else(|_| "~/.local/state/sts2bot/".to_string())),
    }
}

/// `os.path.join(a, b)`.
pub(super) fn join(a: &str, b: &str) -> String {
    if b.starts_with('/') {
        b.to_string()
    } else if a.is_empty() || a.ends_with('/') {
        format!("{a}{b}")
    } else {
        format!("{a}/{b}")
    }
}

/// `os.path.join(LOGS, name)`.
pub(crate) fn log_path(name: &str) -> String {
    join(&LOGS(), name)
}

/// What the original's exception said, for a file that could not be read.
pub(crate) fn io_error(e: &std::io::Error, path: &str) -> anyhow::Error {
    let kind = match e.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    };
    anyhow!("{kind}: {}: {}", crate::client::os_error_text(e), base::str_repr(path))
}

/// A text file as the original reads it with `errors="replace"`: bytes that are no UTF-8 replaced, every line end a "\n".
pub(crate) fn read_text(path: &str) -> Result<String> {
    let raw = std::fs::read(path).map_err(|e| io_error(&e, path))?;
    let text = String::from_utf8_lossy(&raw);
    Ok(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.into_owned() })
}

/// `for line in f: line.rstrip("\n")` over a text read with [`read_text`].
pub(super) fn file_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    lines
}

/// `[json.loads(line) for line in f]`.
pub(crate) fn read_jsonl(path: &str) -> Result<Vec<Value>> {
    let text = read_text(path)?;
    file_lines(&text).into_iter().map(|line| serde_json::from_str(line).map_err(|e| anyhow!("json.decoder.JSONDecodeError: {e}"))).collect()
}
