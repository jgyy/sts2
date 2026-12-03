//! The original's strings, counters and dates, and the settings' values (JSON) as dict keys, as the reports use them.

use std::cmp::Ordering;

use anyhow::{anyhow, Result};
use indexmap::IndexMap;
use serde_json::Value;

use crate::base;
use crate::re;

/// `s[:n]`, by code points.
pub(crate) fn upto(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// `s[n:]`, by code points.
pub(super) fn from(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((i, _)) => &s[i..],
        None => "",
    }
}

/// `s[a:b]`, by code points.
pub(super) fn slice(s: &str, a: usize, b: usize) -> &str {
    upto(from(s, a), b.saturating_sub(a))
}

/// `collections.Counter`, in the order its keys were first counted.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Counter(pub(super) IndexMap<String, i64>);

impl Counter {
    /// Counts `key` once more.
    pub(crate) fn add(&mut self, key: &str) {
        *self.0.entry(key.to_string()).or_insert(0) += 1;
    }

    /// The count of `key` (0 when never counted).
    pub(crate) fn get(&self, key: &str) -> i64 {
        self.0.get(key).copied().unwrap_or(0)
    }

    /// `most_common(n)`: the highest counts first, equal counts in the order first counted.
    pub(crate) fn most_common(&self, n: Option<usize>) -> Vec<(String, i64)> {
        let mut items: Vec<(String, i64)> = self.0.iter().map(|(k, v)| (k.clone(), *v)).collect();
        items.sort_by_key(|item| std::cmp::Reverse(item.1));
        if let Some(n) = n {
            items.truncate(n);
        }
        items
    }
}

/// Days from 1970-01-01 to a date of the (proleptic Gregorian) calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = base::floordiv(y, 400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// (year, month, day) of a number of days from 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = base::floordiv(z, 146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `datetime.datetime.strptime(text, "%Y-%m-%d %H:%M:%S")`, as seconds on a clock with no zone.
pub(super) fn strptime(text: &str) -> Result<i64> {
    let bad = || anyhow!("ValueError: time data {} does not match format '%Y-%m-%d %H:%M:%S'", base::str_repr(text));
    let m = re!(r"^(\d{4})-(\d{1,2})-(\d{1,2}) (\d{1,2}):(\d{1,2}):(\d{1,2})$").captures(text).ok_or_else(bad)?;
    let n = |i: usize| m[i].parse::<i64>().map_err(|_| bad());
    let (y, mo, d, h, mi, s) = (n(1)?, n(2)?, n(3)?, n(4)?, n(5)?, n(6)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&mo) || d < 1 || d > days[(mo - 1) as usize] || h > 23 || mi > 59 || s > 61 || y < 1 {
        return Err(bad());
    }
    Ok(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + s)
}

/// `.strftime("%Y-%m-%d %H:%M:%S")` of such a time.
pub(super) fn strftime(seconds: i64) -> String {
    let (days, rest) = (base::floordiv(seconds, 86400), base::modulo(seconds, 86400));
    let (y, m, d) = civil_from_days(days);
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", y, m, d, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// A number of the settings (a JSON value) as a dict key: 1 and 1.0 are one key.
pub(super) fn same_value(a: &Value, b: &Value) -> bool {
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x == y,
        (None, None) => a == b,
        _ => false,
    }
}

/// A bool or a number as the original adds it; None for anything else.
fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// The order `sorted` puts two such keys in.
pub(super) fn value_cmp(a: &Value, b: &Value) -> Ordering {
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
        _ => base::str_of(a).cmp(&base::str_of(b)),
    }
}

/// `f"{value:{width}}"` of a setting's value: a number to the right, a string to the left.
pub(super) fn fmt_value(v: &Value, width: usize) -> String {
    match v {
        Value::String(s) => format!("{s:width$}"),
        Value::Bool(b) => format!("{:>width$}", *b as i64),
        other => format!("{:>width$}", base::str_of(other)),
    }
}

/// `table[key].append(item)` for a `defaultdict(list)` keyed by a setting's value.
pub(super) fn push_by_value<T>(table: &mut Vec<(Value, Vec<T>)>, key: &Value, item: T) {
    match table.iter_mut().find(|(k, _)| same_value(k, key)) {
        Some((_, list)) => list.push(item),
        None => table.push((key.clone(), vec![item])),
    }
}

/// `sum(items) / n` of ints.
pub(super) fn mean_i(items: impl Iterator<Item = i64>, n: usize) -> f64 {
    items.sum::<i64>() as f64 / n as f64
}

/// `sum(items) / n` of floats, added as the original adds them.
pub(super) fn mean_f(items: impl Iterator<Item = f64>, n: usize) -> f64 {
    base::fsum(items) / n as f64
}
