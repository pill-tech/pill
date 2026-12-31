//! `pill-dictation-worker`: Parakeet's resident worker as a program of its
//! own (see the crate's own page), beside `pill-hub`, which starts it.
//!
//! The arguments are the hub's subcommand's, `--lib <path>` and
//! `--check-lib <path>`, with or without `dictation-worker` before them: the
//! hub starts either program the same way.

use std::process::ExitCode;

use pill_dictation_worker::{main as run, Libraries, SUBCOMMAND};

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("--version" | "-V")) {
        println!("pill-dictation-worker {}", env!("PILL_STAMPED_VERSION"));
        return ExitCode::SUCCESS;
    }
    if args.first().is_some_and(|arg| arg == SUBCOMMAND) {
        args.remove(0);
    }
    run(&args, Libraries::Pinned)
}
