//! The tests, against a fake game: the bot loop, the planner, the model runs.

#![deny(missing_docs)]
#![allow(dead_code, unused_imports, non_snake_case, clippy::too_many_arguments)]

mod support;

mod bosses;
mod bot;
mod events;
mod fight;
mod run;

mod test_base;
mod test_fightrecord;
mod test_learn;
mod test_service;
mod test_sim;
mod test_size;
mod test_trace;
