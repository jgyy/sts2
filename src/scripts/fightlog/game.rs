//! The reports on the game's own things: powers the bot never names, events and their options, the Ancients' relics, and
//! the wiki dump of every discovered card and relic.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};
use indexmap::IndexMap;
use serde_json::{Map, Value};

use super::files::{io_error, log_path};
use super::parse::lines;
use super::values::{upto, Counter};
use crate::base::{self, JsonExt};
use crate::re;
use crate::scripts::modelfight::{out, Datum};

/// The bot's own sources, the tests left out (a module's own `mod tests`, and its tests.rs and testing.rs): what the original
/// read from the sts2bot/ directory beside the script.
fn bot_sources() -> Result<String> {
    fn walk(dir: &Path, top: bool, code: &mut String) -> Result<()> {
        let shown = dir.to_string_lossy().into_owned();
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| io_error(&e, &shown))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for path in entries {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if path.is_dir() {
                if !(top && matches!(name.as_str(), "sim" | "scripts")) {
                    walk(&path, false, code)?;
                }
            } else if name.ends_with(".rs") && !matches!(name.as_str(), "tests.rs" | "testing.rs") {
                let text = std::fs::read_to_string(&path).map_err(|e| io_error(&e, &path.to_string_lossy()))?;
                code.push_str(re!(r"\n#\[cfg\(test\)\]\n(?:pub(?:\(crate\))? )?mod tests \{").split(&text).next().unwrap_or(""));
            }
        }
        Ok(())
    }
    let mut code = String::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), true, &mut code)?;
    Ok(code)
}

/// Powers no module of the bot names (as `"NAME"` in its sources), with their rules text, ours first.
pub(super) fn powers() -> Result<()> {
    let code = bot_sources()?;
    let mut seen: IndexMap<(bool, String), (String, String)> = IndexMap::new();
    for line in lines()? {
        let line = line?;
        if let Some(m) = re!(r" INFO power (\w+?)(?:_POWER)? \(on (.+?)\): (.*)$").captures(&line) {
            if !code.contains(&format!("\"{}\"", &m[1])) {
                let ours = m[2].starts_with("The ") && m[2].split_whitespace().last().is_some_and(|w| ["Ironclad", "Silent", "Regent", "Necrobinder", "Defect", "Fool"].contains(&w));
                seen.entry((ours, m[1].to_string())).or_insert_with(|| (m[2].to_string(), m[3].to_string()));
            }
        }
    }
    seen.sort_keys();
    for ((ours, name), (who, text)) in seen {
        out!("{} {:28} {:22} {}", if ours { "on us    " } else { "on enemy " }, name, upto(&who, 22), upto(&text, 150));
    }
    Ok(())
}

/// Every event met: how often each option was taken, with the last scores the bot gave them; the most met first.
pub(super) fn events() -> Result<()> {
    let mut met: IndexMap<String, (Counter, String)> = IndexMap::new();
    let mut last: Option<(String, String)> = None;
    for line in lines()? {
        let line = line?;
        if let Some(m) = re!(r" DEBUG event (\w+): (.*)$").captures(&line) {
            last = Some((m[1].to_string(), m[2].to_string()));
        } else if let Some(m) = re!(r"Choosing event option: (.*)$").captures(&line) {
            if m[1].trim() != "Proceed" {
                if let Some((name, text)) = last.take() {
                    let entry = met.entry(name).or_default();
                    entry.0.add(upto(m[1].trim(), 40));
                    entry.1 = text;
                }
            }
        }
    }
    let mut rows: Vec<(String, (Counter, String))> = met.into_iter().collect();
    base::sort_by_key(&mut rows, |(_, (taken, _))| -taken.0.values().sum::<i64>());
    for (name, (taken, text)) in rows {
        out!("{:28} {}\n      {}", name, Datum::Dict(taken.0.iter().map(|(k, n)| (Datum::str(k), Datum::Int(*n))).collect()).repr(), upto(&text, 400));
    }
    Ok(())
}

/// `wiki` from the mod listening on this port of localhost (the game's is 15526): the game's text for every discovered card
/// and relic, written to wiki.json in the state directory.
pub(super) fn wiki_at(port: u16) -> Result<()> {
    let client = crate::client::Client::new("localhost", port, 20.0);
    // (urllib raised on an HTTP error; the bot's client hands the error's JSON back: it has no "results" and nothing is kept)
    let get = |path: &str| -> Result<Value> { client._request(&format!("http://localhost:{port}/api/v1{path}"), None).map_err(|e| anyhow!("urllib.error.URLError: {e}")) };

    let profile = get("/profile")?;
    let mut found_all: IndexMap<&str, Map<String, Value>> = IndexMap::from([("cards", Map::new()), ("relics", Map::new())]);
    for kind in ["card", "relic"] {
        for item in profile[format!("discovered_{kind}s")].list() {
            let key = if item.is_string() { item.clone() } else { item["id"].clone() };
            let found = get(&format!("/wiki?q={}&type={}", base::url_quote(&base::str_of(&key)), kind))?;
            for hit in found["results"].list() {
                if hit["id"] == key {
                    found_all[format!("{kind}s").as_str()].insert(base::str_of(&key), hit.clone());
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50)); // one request at a time: a pool of them stalls the game while the bot plays
        }
    }
    let path = log_path("wiki.json");
    let (cards, relics) = (found_all["cards"].len(), found_all["relics"].len());
    let data = Value::Object(found_all.into_iter().map(|(k, v)| (k.to_string(), Value::Object(v))).collect());
    std::fs::write(&path, base::json_dumps(&data)).map_err(|e| io_error(&e, &path))?;
    out!("{} cards and {} relics in {}", cards, relics, path);
    Ok(())
}

/// The Ancients' relics by pool: rating, the record's shift, and how the runs that held them went.
pub(super) fn ancients() -> Result<()> {
    use crate::run::events as ev;
    use crate::run::relics;

    relics::load(Some(Path::new(&log_path("runs.jsonl"))), ev::_ANCIENT.keys());
    let rec = relics::record();
    let later = |k: &str| relics::ACT2.contains(k) || relics::ACT3.contains(k) || relics::DARV.contains(k);
    let pools: [(&str, Option<&HashSet<&'static str>>); 4] = [("Neow (floor 1)", None), ("act 2: Orobas, Pael, Tezcatara", Some(&relics::ACT2)), ("Darv (act 2 or 3)", Some(&relics::DARV)), ("act 3: Nonupeipe, Tanx, Vakuu", Some(&relics::ACT3))];
    for (title, pool) in pools {
        out!("{title}");
        let mut names: Vec<&str> = ev::_ANCIENT.keys().copied().filter(|k| pool.map_or_else(|| !later(k), |p| p.contains(k))).collect();
        base::sort_by_key(&mut names, |k| -(ev::_ANCIENT[*k] + relics::shift(k)));
        for k in names {
            let (n, gain) = rec.get(k).copied().unwrap_or((0, 0.0));
            let rated = ev::_ANCIENT[k];
            let held = if n != 0 { format!("  {:+5.1} floors a run", gain) } else { String::new() };
            out!("   {:20} {:5.1} {:+5.1} = {:5.1}   held {:3}{}", k, rated, relics::shift(k), rated + relics::shift(k), n, held);
        }
    }
    Ok(())
}
