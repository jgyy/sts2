//! `scripts`: the analysis scripts as one program (`scripts NAME ARGS...`, read in `sts2bot::scripts`).
#![deny(missing_docs)]

fn main() {
    // Output cut short by `| head` ends the program quietly.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    std::process::exit(sts2bot::scripts::main(std::env::args().skip(1).collect()));
}
