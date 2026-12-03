//! Enemies: a move table per monster and the rule that picks the next move.
//!
//! A move is damage (times hits), Block, and a list of effects (`fx`), each a word the engine knows
//! (effects::do_) and its arguments: ("str", 3) Strength for itself, ("weak", 2) Weak on us,
//! ("status", "WOUND", 2, "discard") cards into one of our piles, ("summon", "TORCH_HEAD", 2) and so on. A pattern
//! is a function of the fight and the monster's place in it that names the next move; the helpers below cover
//! the usual ones.
//!
//! # How this differs from the original (the engine and the games' monster tables build on it)
//!
//! **The fight is a type parameter.** In the original a monster's rules are functions of the fight (`hooks`:
//! `fn(fight, foe, ...)`; a move's `("call", fn)`: `fn(fight, foe)`) and its pattern a function `(foe, rng)` that reaches
//! the fight through `foe.mem["fight"]`. Here `Move<F>`, `Spec<F>`, `Foe<F>` are generic over the fight `F`, and
//! every rule takes the fight and the INDEX of the monster in the fight's list of foes (the list only grows, so
//! the index is the monster's identity: the original's `x is not foe` is `n != i`):
//!
//! ```ignore
//! pub type Pattern<F> = Rc<dyn Fn(&mut F, usize) -> String>;           // (fight, foe index) -> move name
//! pub type Hook<F>    = Rc<dyn Fn(&mut F, usize, i64, bool) -> bool>;  // (fight, foe index, amount, attack) -> truth
//! pub type Call<F>    = Rc<dyn Fn(&mut F, usize)>;                     // a move's ("call", fn)
//! ```
//!
//! sim/engine.rs is expected to say `pub type Foe = monsters::Foe<Fight>;` (and the same for `Spec`, `Move`, `Fx`)
//! and to implement [`FightLike`] for its `Fight`: one method, `with_foe`, that lends a monster and the fight's
//! random generator together. That is all this module asks of a fight (the helpers `cycle`, `opening`, `weighted`
//! and `choose` need a monster's memory, its history and the generator at once).
//!
//! - `Foe.choose(rng)` is the free function `choose(fight, i)` (a pattern may look at the whole fight).
//!   A pattern written out in a monster table takes `(f, i)`; where the original calls a helper inline,
//!   `weighted({...}, {...})(foe, rng)`, call `weighted_pick(foe, rng, &[...], &[...])` (the same draw), or build the
//!   pattern and call it: `weighted(&[...], &[...])(f, i)`; `cycle(&[...], 0)(f, i)` built inline starts from a new
//!   count every time, as it does in the original (the Slime Boss's `cycle("goop", "prep", "slam")(f, r)`).
//! - A hook is called with `(fight, i, amount, attack)`; the events that pass no amount ("start", "death", "end",
//!   "acted", "wake", "grounded") get `0, false`. It returns the original's truth of what the function returned (only
//!   "death" is asked: true, it is not gone); an original hook returning None returns false.
//! - `foe.mem["fight"] = f` has nothing to keep; the monster tables that ask `if fight` (sts2/foes.rs `_holds`) can set the
//!   flag `foe.mem.set("fight", 1)` where the original stored the fight.
//!
//! **`Foe.mem`** is a dict of mixed keys and values in the original; here [`Mem`] keeps them by type: `ints` (counts, and
//! flags as 0/1: `mem.get("shell", 0)`, `mem.truthy("awake")`, `mem.add("slept", 1)`), `strs` ("state", "force"),
//! `dmg` and `hits` for the keys `("dmg", move)` and `("hits", move)`, `lists` (the slimes' "split_into").
//! The patterns' own keys (the original's `key = object()`) are names no table uses, from `_key`.
//!
//! **A move's effects** are [`Fx`]: a word and its arguments ([`Arg`]: an int, a string or a function).
//! `Spec.moves` holds `Rc<Move>` so that `foe.r#move()` hands out the move without borrowing the monster.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use indexmap::IndexMap;

use crate::base::{self, Random};

/// What this module asks of a fight: its `i`-th monster and its random generator, lent together.
pub trait FightLike: Sized + 'static {
    /// Runs `body` with the fight's `i`-th monster and its random generator.
    fn with_foe<R>(&mut self, i: usize, body: impl FnOnce(&mut Foe<Self>, &mut Random) -> R) -> R;
}

/// (fight, the monster's index) -> the name of its next move.
pub type Pattern<F> = Rc<dyn Fn(&mut F, usize) -> String>;
/// A monster's own rule for an event: (fight, the monster's index, amount, attack) -> the truth of what the original returned.
pub type Hook<F> = Rc<dyn Fn(&mut F, usize, i64, bool) -> bool>;
/// What a move's `("call", fn)` does: (fight, the monster's index).
pub type Call<F> = Rc<dyn Fn(&mut F, usize)>;

/// An argument of a move's effect.
pub enum Arg<F> {
    /// A number: an amount, a count.
    Int(i64),
    /// A name: a card, a monster, a power, a pile.
    Str(String),
    /// A rule to run (`("call", fn)`).
    Call(Call<F>),
}

impl<F> Clone for Arg<F> {
    fn clone(&self) -> Self {
        match self {
            Arg::Int(n) => Arg::Int(*n),
            Arg::Str(s) => Arg::Str(s.clone()),
            Arg::Call(c) => Arg::Call(c.clone()),
        }
    }
}

impl<F> fmt::Debug for Arg<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Arg::Int(n) => write!(f, "{n}"),
            Arg::Str(s) => write!(f, "{s:?}"),
            Arg::Call(_) => write!(f, "<function>"),
        }
    }
}

/// (Functions are equal when they are the same one, as in the original.)
impl<F> PartialEq for Arg<F> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Arg::Int(a), Arg::Int(b)) => a == b,
            (Arg::Str(a), Arg::Str(b)) => a == b,
            (Arg::Call(a), Arg::Call(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl<F> From<i64> for Arg<F> {
    fn from(n: i64) -> Self {
        Arg::Int(n)
    }
}

impl<F> From<&str> for Arg<F> {
    fn from(s: &str) -> Self {
        Arg::Str(s.to_string())
    }
}

impl<F> From<String> for Arg<F> {
    fn from(s: String) -> Self {
        Arg::Str(s)
    }
}

/// One effect of a move: the original's tuple `(word, *args)`.
pub struct Fx<F> {
    /// What it does: one of the words `effects` knows ("str", "weak", "status", "summon", "call" ...).
    pub word: String,
    /// Its arguments, in the original's order.
    pub args: Vec<Arg<F>>,
}

impl<F> Fx<F> {
    /// `(word, *args)`: `Fx::new("status", ["WOUND".into(), 2.into(), "discard".into()])`.
    pub fn new(word: &str, args: impl IntoIterator<Item = Arg<F>>) -> Fx<F> {
        Fx { word: word.to_string(), args: args.into_iter().collect() }
    }

    /// `(word,)`: ("entangle",).
    pub fn of(word: &str) -> Fx<F> {
        Fx::new(word, [])
    }

    /// `(word, n)`: ("str", 3).
    pub fn n(word: &str, n: i64) -> Fx<F> {
        Fx::new(word, [Arg::Int(n)])
    }

    /// `(word, name, n)`: ("summon", "TORCH_HEAD", 2), ("power", "RITUAL", 1).
    pub fn named(word: &str, name: &str, n: i64) -> Fx<F> {
        Fx::new(word, [Arg::Str(name.to_string()), Arg::Int(n)])
    }

    /// `("status", key, count, pile)`.
    pub fn status(key: &str, count: i64, pile: &str) -> Fx<F> {
        Fx::new("status", [Arg::Str(key.to_string()), Arg::Int(count), Arg::Str(pile.to_string())])
    }

    /// `("call", fn)`.
    pub fn call(rule: impl Fn(&mut F, usize) + 'static) -> Fx<F> {
        Fx::new("call", [Arg::Call(Rc::new(rule))])
    }

    /// `args[i]` as an int (0 when it is missing or not one: the engine's `n = args[0] if args else 0`).
    pub fn int(&self, i: usize) -> i64 {
        match self.args.get(i) {
            Some(Arg::Int(n)) => *n,
            _ => 0,
        }
    }

    /// `args[i]` when it is a string.
    pub fn str(&self, i: usize) -> Option<&str> {
        match self.args.get(i) {
            Some(Arg::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// `args[i]` when it is a function.
    pub fn fun(&self, i: usize) -> Option<Call<F>> {
        match self.args.get(i) {
            Some(Arg::Call(c)) => Some(c.clone()),
            _ => None,
        }
    }
}

impl<F> Clone for Fx<F> {
    fn clone(&self) -> Self {
        Fx { word: self.word.clone(), args: self.args.clone() }
    }
}

impl<F> fmt::Debug for Fx<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({:?}", self.word)?;
        for a in &self.args {
            write!(f, ", {a:?}")?;
        }
        write!(f, ")")
    }
}

impl<F> PartialEq for Fx<F> {
    fn eq(&self, other: &Self) -> bool {
        self.word == other.word && self.args == other.args
    }
}

/// One move of a monster's table.
pub struct Move<F> {
    /// Damage a hit, before Strength (0: no attack).
    pub dmg: i64,
    /// Hits of `dmg`.
    pub hits: i64,
    /// Block it gains.
    pub block: i64,
    /// Its other effects, in order.
    pub fx: Vec<Fx<F>>,
    /// An intent type the move shows instead of the one worked out (Sleep, Stun, Escape, Unknown); empty for none.
    pub kind: String,
}

impl<F> Move<F> {
    /// `Move(dmg, hits, block, fx, kind)`.
    pub fn new(dmg: i64, hits: i64, block: i64, fx: Vec<Fx<F>>, kind: &str) -> Move<F> {
        Move { dmg, hits, block, fx, kind: kind.to_string() }
    }
}

impl<F> Default for Move<F> {
    fn default() -> Self {
        Move { dmg: 0, hits: 1, block: 0, fx: Vec::new(), kind: String::new() }
    }
}

impl<F> Clone for Move<F> {
    fn clone(&self) -> Self {
        Move { dmg: self.dmg, hits: self.hits, block: self.block, fx: self.fx.clone(), kind: self.kind.clone() }
    }
}

impl<F> fmt::Debug for Move<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Move").field("dmg", &self.dmg).field("hits", &self.hits).field("block", &self.block).field("fx", &self.fx).field("kind", &self.kind).finish()
    }
}

impl<F> PartialEq for Move<F> {
    fn eq(&self, other: &Self) -> bool {
        self.dmg == other.dmg && self.hits == other.hits && self.block == other.block && self.fx == other.fx && self.kind == other.kind
    }
}

/// A monster's table: who it is, its HP range, its moves and the rules that pick and add to them.
pub struct Spec<F> {
    /// The tables' key, also the start of its entity id: JAW_WORM.
    pub key: String,
    /// Its name as the game shows it.
    pub name: String,
    /// Its HP, lowest and highest.
    pub hp: (i64, i64),
    /// Its moves by name; the first stands in for a name the table lacks.
    pub moves: IndexMap<String, Rc<Move<F>>>,
    /// The rule that names its next move.
    pub pattern: Pattern<F>,
    /// Powers it starts the fight with.
    pub powers: IndexMap<String, i64>,
    /// Block it starts the fight with.
    pub block: i64,
    /// A minion: the fight is won without killing it.
    pub minion: bool,
    /// Its own rules by event: "start", "hit", "death", "end", "acted", "wake", "grounded".
    pub hooks: IndexMap<String, Hook<F>>,
}

impl<F> Spec<F> {
    /// `Spec(key, name, hp, moves, pattern)`: no powers, no Block, not a minion, no hooks (set the fields for those:
    /// `Spec { minion: true, ..Spec::new(...) }`).
    pub fn new(key: &str, name: &str, hp: (i64, i64), moves: impl IntoIterator<Item = (String, Move<F>)>, pattern: Pattern<F>) -> Spec<F> {
        Spec { key: key.to_string(), name: name.to_string(), hp, moves: moves.into_iter().map(|(k, m)| (k, Rc::new(m))).collect(), pattern, powers: IndexMap::new(), block: 0, minion: false, hooks: IndexMap::new() }
    }

    /// `spec.hooks.get(event)`.
    pub(crate) fn hook(&self, event: &str) -> Option<Hook<F>> {
        self.hooks.get(event).cloned()
    }
}

impl<F> Clone for Spec<F> {
    fn clone(&self) -> Self {
        Spec { key: self.key.clone(), name: self.name.clone(), hp: self.hp, moves: self.moves.clone(), pattern: self.pattern.clone(), powers: self.powers.clone(), block: self.block, minion: self.minion, hooks: self.hooks.clone() }
    }
}

impl<F> fmt::Debug for Spec<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Spec")
            .field("key", &self.key)
            .field("name", &self.name)
            .field("hp", &self.hp)
            .field("moves", &self.moves)
            .field("powers", &self.powers)
            .field("block", &self.block)
            .field("minion", &self.minion)
            .field("hooks", &self.hooks.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// (The pattern and the hooks are equal when they are the same functions, as in the original.)
impl<F> PartialEq for Spec<F> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.name == other.name
            && self.hp == other.hp
            && self.moves == other.moves
            && Rc::ptr_eq(&self.pattern, &other.pattern)
            && self.powers == other.powers
            && self.block == other.block
            && self.minion == other.minion
            && self.hooks.len() == other.hooks.len()
            && self.hooks.iter().all(|(k, h)| other.hooks.get(k).is_some_and(|o| Rc::ptr_eq(h, o)))
    }
}

/// A monster's memory (the original's `Foe.mem`, a dict), by the type of what is kept.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mem {
    /// Counts, and flags as 0 and 1.
    pub ints: HashMap<String, i64>,
    /// "state", "force": names of moves and states.
    pub strs: HashMap<String, String>,
    /// `mem[("dmg", move)]`: a move's damage where it is not the table's.
    pub dmg: HashMap<String, i64>,
    /// `mem[("hits", move)]`.
    pub hits: HashMap<String, i64>,
    /// Lists of names ("split_into": the monsters a slime splits into).
    pub lists: HashMap<String, Vec<String>>,
}

impl Mem {
    /// `mem.get(key, default)`.
    pub fn get(&self, key: &str, default: i64) -> i64 {
        self.ints.get(key).copied().unwrap_or(default)
    }

    /// `bool(mem.get(key))`.
    pub fn truthy(&self, key: &str) -> bool {
        self.ints.get(key).is_some_and(|v| *v != 0)
    }

    /// `key in mem` (among the ints).
    pub fn has(&self, key: &str) -> bool {
        self.ints.contains_key(key)
    }

    /// `mem[key] = value`.
    pub fn set(&mut self, key: &str, value: i64) {
        match self.ints.get_mut(key) {
            Some(v) => *v = value,
            None => {
                self.ints.insert(key.to_string(), value);
            }
        }
    }

    /// `mem[key] = True` or `False`.
    pub fn set_flag(&mut self, key: &str, value: bool) {
        self.set(key, value as i64);
    }

    /// `effects.add(mem, key, n)`: `mem[key] += n` (from 0); the new value.
    pub fn add(&mut self, key: &str, n: i64) -> i64 {
        let v = self.get(key, 0) + n;
        self.set(key, v);
        v
    }

    /// `mem.pop(key, default)`.
    pub fn pop(&mut self, key: &str, default: i64) -> i64 {
        self.ints.remove(key).unwrap_or(default)
    }

    /// `mem.setdefault(key, default)`.
    pub fn setdefault(&mut self, key: &str, default: i64) -> i64 {
        if let Some(v) = self.ints.get(key) {
            return *v;
        }
        self.ints.insert(key.to_string(), default);
        default
    }

    /// `mem.get(key)` for a name ("state", "force").
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.strs.get(key).map(|s| s.as_str())
    }

    /// `mem[key] = value` for a name.
    pub fn set_str(&mut self, key: &str, value: &str) {
        self.strs.insert(key.to_string(), value.to_string());
    }

    /// `mem.pop(key, None)` for a name.
    pub fn pop_str(&mut self, key: &str) -> Option<String> {
        self.strs.remove(key)
    }
}

/// A monster in a fight.
pub struct Foe<F> {
    /// Its table.
    pub spec: Rc<Spec<F>>,
    /// The table's key.
    pub key: String,
    /// Its name as the game shows it.
    pub name: String,
    /// Its entity id: the key and its place in the encounter (JAW_WORM_0).
    pub eid: String,
    /// Its most HP.
    pub max_hp: i64,
    /// Its HP.
    pub hp: i64,
    /// Its Block.
    pub block: i64,
    /// Its powers by id.
    pub powers: IndexMap<String, i64>,
    /// A minion: the fight is won without killing it.
    pub minion: bool,
    /// The moves it has made, oldest first.
    pub history: Vec<String>,
    /// The move it will make next (its intent).
    pub move_name: String,
    /// What its rules remember.
    pub mem: Mem,
    /// Dead, escaped or eaten.
    pub gone: bool,
    /// Darklings, the Awakened One between forms: on the field, not hurt by anything.
    pub half_dead: bool,
}

impl<F> Foe<F> {
    /// The monster of `spec` at place `n` of its encounter, with `hp` times `hp_mult` HP (rounded, at least 1).
    pub fn new(spec: &Rc<Spec<F>>, n: i64, hp: i64, hp_mult: f64) -> Foe<F> {
        let hp = base::round(hp as f64 * hp_mult).max(1);
        Foe {
            spec: spec.clone(),
            key: spec.key.clone(),
            name: spec.name.clone(),
            eid: format!("{}_{}", spec.key, n),
            max_hp: hp,
            hp,
            block: spec.block,
            powers: spec.powers.clone(),
            minion: spec.minion,
            history: Vec::new(),
            move_name: String::new(),
            mem: Mem::default(),
            gone: false,
            half_dead: false,
        }
    }

    /// On the field and neither gone nor half dead.
    pub fn alive(&self) -> bool {
        !self.gone && !self.half_dead
    }

    /// The move it is about to make. A state machine that names a move the table lacks gets its first move instead (and
    /// is set to it); a table with no moves makes one that does nothing.
    pub fn r#move(&mut self) -> Rc<Move<F>> {
        if let Some(m) = self.spec.moves.get(&self.move_name) {
            return m.clone();
        }
        let Some((name, m)) = self.spec.moves.first() else { return Rc::default() };
        self.move_name = name.clone();
        m.clone()
    }

    /// `history[-n:]`.
    pub(crate) fn last(&self, n: usize) -> &[String] {
        &self.history[self.history.len() - if n == 0 { self.history.len() } else { n.min(self.history.len()) }..]
    }

    /// Its next move is its Stun move, if it has one.
    pub(crate) fn stun(&mut self) {
        if let Some((name, _)) = self.spec.moves.iter().find(|(_, mv)| mv.kind == "Stun") {
            self.move_name = name.clone();
        }
    }
}

impl<F> Clone for Foe<F> {
    fn clone(&self) -> Self {
        Foe {
            spec: self.spec.clone(),
            key: self.key.clone(),
            name: self.name.clone(),
            eid: self.eid.clone(),
            max_hp: self.max_hp,
            hp: self.hp,
            block: self.block,
            powers: self.powers.clone(),
            minion: self.minion,
            history: self.history.clone(),
            move_name: self.move_name.clone(),
            mem: self.mem.clone(),
            gone: self.gone,
            half_dead: self.half_dead,
        }
    }
}

impl<F> fmt::Debug for Foe<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Foe")
            .field("eid", &self.eid)
            .field("name", &self.name)
            .field("hp", &self.hp)
            .field("max_hp", &self.max_hp)
            .field("block", &self.block)
            .field("powers", &self.powers)
            .field("minion", &self.minion)
            .field("history", &self.history)
            .field("move_name", &self.move_name)
            .field("mem", &self.mem)
            .field("gone", &self.gone)
            .field("half_dead", &self.half_dead)
            .finish()
    }
}

/// `foe.choose(rng)`: the fight's `i`-th monster picks its next move (the generator is the fight's).
pub(crate) fn choose<F: FightLike>(f: &mut F, i: usize) {
    let pattern = f.with_foe(i, |foe, _| foe.spec.pattern.clone());
    let name = pattern(f, i);
    f.with_foe(i, |foe, _| foe.move_name = name);
}

// ----------------------------------------------------------------- patterns

thread_local! {
    static KEYS: Cell<u64> = const { Cell::new(0) };
}

/// A key for a pattern's own count in a monster's memory that nothing else uses (the original's `key = object()`).
fn _key() -> String {
    KEYS.with(|k| {
        k.set(k.get() + 1);
        format!("<object {}>", k.get())
    })
}

/// A count kept in the monster's memory: its value before this call adds one.
pub(crate) fn counter<F>(f: &mut Foe<F>, key: &str, start: i64) -> i64 {
    let i = f.mem.get(key, start);
    f.mem.set(key, i + 1);
    i
}

/// The moves in turn, round and round.
pub(crate) fn cycle<F: FightLike>(names: &[&str], start: i64) -> Pattern<F> {
    let key = _key();
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    Rc::new(move |f, i| f.with_foe(i, |foe, _| names[base::modulo(counter(foe, &key, start), names.len() as i64) as usize].clone()))
}

/// These moves first, in order, then the pattern `then`.
pub(crate) fn opening<F: FightLike>(names: &[&str], then: Pattern<F>) -> Pattern<F> {
    let key = _key();
    let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    Rc::new(move |f, i| {
        let first = f.with_foe(i, |foe, _| {
            let n = foe.mem.get(&key, 0);
            if n < names.len() as i64 {
                foe.mem.set(&key, n + 1);
                return Some(names[n as usize].clone());
            }
            None
        });
        match first {
            Some(name) => name,
            None => then(f, i),
        }
    })
}

/// A move at random by weight, never more than `most[move]` times in a row (default: no limit).
pub(crate) fn weighted<F: FightLike>(weights: &[(&str, f64)], most: &[(&str, i64)]) -> Pattern<F> {
    let weights: Vec<(String, f64)> = weights.iter().map(|(m, w)| (m.to_string(), *w)).collect();
    let most: Vec<(String, i64)> = most.iter().map(|(m, n)| (m.to_string(), *n)).collect();
    Rc::new(move |f, i| f.with_foe(i, |foe, rng| weighted_pick(foe, rng, &weights, &most)))
}

/// What the pattern `weighted(weights, most)` picks for this monster: the original's `weighted(weights, most)(foe, rng)`.
pub(crate) fn weighted_pick<F, S: AsRef<str>, T: AsRef<str>>(f: &Foe<F>, rng: &mut Random, weights: &[(S, f64)], most: &[(T, i64)]) -> String {
    let limit = |m: &str| most.iter().find(|(k, _)| k.as_ref() == m).map(|(_, n)| *n).unwrap_or(99);
    let ok: Vec<(&str, f64)> = weights.iter().map(|(m, w)| (m.as_ref(), *w)).filter(|(m, _)| limit(m) > _run_length(&f.history, m)).collect();
    let options: Vec<(&str, f64)> = if ok.is_empty() { weights.iter().map(|(m, w)| (m.as_ref(), *w)).collect() } else { ok };
    let mut r = rng.random() * base::fsum(options.iter().map(|(_, w)| *w));
    for (m, w) in &options {
        r -= w;
        if r <= 0.0 {
            return m.to_string();
        }
    }
    // (no moves to pick from: no name, so `Foe::move` falls back on the table's first move)
    options.first().map_or_else(String::new, |(m, _)| m.to_string())
}

/// How many of the last moves in `history` were `move`, in a row.
fn _run_length(history: &[String], r#move: &str) -> i64 {
    history.iter().rev().position(|m| m != r#move).unwrap_or(history.len()) as i64
}

#[cfg(test)]
mod tests;
