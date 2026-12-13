//! `sts2bot`: the bot, which plays Slay the Spire 2, and its subcommand `service`. The command line is read in `sts2bot::cli`.
#![deny(missing_docs)]

fn main() {
    std::process::exit(sts2bot::cli::main(std::env::args().skip(1).collect()));
}
