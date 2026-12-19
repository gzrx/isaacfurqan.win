//! Logging: what the server prints while it runs.
//!
//! We use `tracing`, the logging library of the Tokio project. Code anywhere in
//! the program (ours, axum's, tower-http's) *emits* events with macros such as
//! `info!("...")`. A *subscriber*, set up once at startup, decides which events
//! to keep and how to print them. Ours keeps INFO and above and prints them as
//! text on stdout. On the server, systemd sends stdout to the journal, where
//! `journalctl -u portfolio` shows it.

use std::io::IsTerminal;

use tracing::Level;

/// Sets up logging for the whole program. Call it once, first thing in `main`.
pub fn init() {
    let builder = tracing_subscriber::fmt()
        // Keep INFO, WARN and ERROR; drop the chattier DEBUG and TRACE.
        .with_max_level(Level::INFO)
        // Don't print which module logged the line: the message says enough.
        .with_target(false);

    // Is a person watching? `cargo run` in a terminal: yes. Under systemd,
    // stdout goes to the journal, which is not a terminal.
    //
    // - A person gets colours and a timestamp on each line.
    // - The journal stamps every line with the time itself, so ours would be
    //   printed twice, and colour codes would show up as junk like `\x1b[32m`.
    //
    // Why `.init()` in each branch: `without_time()` returns a builder of a
    // different *type* (one with no clock in it). A variable has exactly one
    // type, so "with or without time" can't live in one variable; each branch
    // finishes its own builder instead.
    if std::io::stdout().is_terminal() {
        builder.with_ansi(true).init();
    } else {
        builder.with_ansi(false).without_time().init();
    }
}
