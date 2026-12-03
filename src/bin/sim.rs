//! `sim`: model runs of either game played by the bot's own code (`sim run|trace|report|prior ...`, read in
//! `sts2bot::sim::cli`).
#![deny(missing_docs)]

fn main() {
    // Output cut short by `| head` ends the program quietly.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    std::process::exit(sts2bot::sim::cli::main(std::env::args().skip(1).collect()));
}
