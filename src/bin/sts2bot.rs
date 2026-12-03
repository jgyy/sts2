//! `sts2bot`: the bot, which plays Slay the Spire 2, the first Slay the Spire (`--game sts1`) or both at once
//! (`--game both`), and its subcommands `service`, `sts1-setup` and `relay`. The command line is read in `sts2bot::cli`.
#![deny(missing_docs)]

fn main() {
    std::process::exit(sts2bot::cli::main(std::env::args().skip(1).collect()));
}
