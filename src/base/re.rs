//! Regular expressions the way the original code used them: compiled once and kept.
//!
//! `re!(r"(?i)gain\s+(\d+)")` is a `&'static regex::Regex` compiled on first use; `fre!` the same from `fancy_regex`
//! (for look-around and back-references, which `regex` lacks). [`cached`] keeps patterns built at run time.
//! the original's `re.I` is `(?i)` at the front; `re.match` needs `^`, `re.fullmatch` `^(?:...)$`; in a replacement
//! `\1` is `${1}`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A literal pattern as a `&'static regex::Regex`, compiled on first use (through [`compile`](crate::base::re::compile)).
#[macro_export]
macro_rules! re {
    ($pattern:expr) => {{
        static RE: ::std::sync::OnceLock<::regex::Regex> = ::std::sync::OnceLock::new();
        RE.get_or_init(|| $crate::base::re::compile($pattern))
    }};
}

/// [`re!`] for a pattern that needs look-around or back-references: a `&'static fancy_regex::Regex`.
#[macro_export]
macro_rules! fre {
    ($pattern:expr) => {{
        static RE: ::std::sync::OnceLock<::fancy_regex::Regex> = ::std::sync::OnceLock::new();
        RE.get_or_init(|| $crate::base::re::compile($pattern))
    }};
}

/// A regex type [`compile`] can build: `regex::Regex` or `fancy_regex::Regex`.
pub trait Pattern: Sized {
    /// The type's own constructor.
    fn build(pattern: &str) -> Result<Self, impl std::fmt::Debug>;
}

impl Pattern for regex::Regex {
    fn build(pattern: &str) -> Result<Self, impl std::fmt::Debug> {
        regex::Regex::new(pattern)
    }
}

impl Pattern for fancy_regex::Regex {
    fn build(pattern: &str) -> Result<Self, impl std::fmt::Debug> {
        fancy_regex::Regex::new(pattern)
    }
}

/// Compiles a pattern the source spells out: a literal, or literal pieces around [`escape`]d names. Every regex in the
/// crate is compiled here (`re!`, `fre!`, [`cached`], [`cached_fancy`]).
#[allow(clippy::expect_used, reason = "every pattern is written in the source (names in it escaped) and the tests run each one: a bad pattern is a bug in the code, not an input")]
pub fn compile<R: Pattern>(pattern: &str) -> R {
    R::build(pattern).expect("a valid pattern")
}

thread_local! {
    static CACHE: RefCell<HashMap<String, Rc<regex::Regex>>> = RefCell::new(HashMap::new());
    static FANCY: RefCell<HashMap<String, Rc<fancy_regex::Regex>>> = RefCell::new(HashMap::new());
}

/// The compiled pattern from `cache`, compiled and kept there the first time.
fn kept<R: Pattern>(cache: &'static std::thread::LocalKey<RefCell<HashMap<String, Rc<R>>>>, pattern: &str) -> Rc<R> {
    cache.with(|c| {
        if let Some(r) = c.borrow().get(pattern) {
            return r.clone();
        }
        let r: Rc<R> = Rc::new(compile(pattern));
        c.borrow_mut().insert(pattern.to_string(), r.clone());
        r
    })
}

/// A pattern built at run time, compiled once per thread (`re.search(pattern, ...)` with a pattern passed in).
pub fn cached(pattern: &str) -> Rc<regex::Regex> {
    kept(&CACHE, pattern)
}

/// [`cached`], case-insensitive (`re.I`).
pub fn cached_i(pattern: &str) -> Rc<regex::Regex> {
    cached(&format!("(?i){pattern}"))
}

/// A run-time pattern that needs look-around or back-references.
pub fn cached_fancy(pattern: &str) -> Rc<fancy_regex::Regex> {
    kept(&FANCY, pattern)
}

/// `re.escape(s)`.
pub fn escape(s: &str) -> String {
    regex::escape(s)
}
