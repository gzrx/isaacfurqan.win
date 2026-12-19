//! Stopping cleanly.
//!
//! systemd stops a service by sending it the SIGTERM signal, on every restart
//! and deploy too. Ctrl+C in a terminal sends SIGINT. Without a handler, either
//! one kills the program on the spot, cutting off any visitor whose page is
//! half sent. With one, the server stops taking new connections, finishes the
//! requests it's working on, and exits with status 0 ("all good"), which
//! systemd records as a clean stop.

use std::io;

use tokio::signal::unix::{SignalKind, signal};
use tracing::info;

/// Starts listening for SIGTERM and SIGINT, and returns a future that finishes
/// when either one arrives.
///
/// The listening starts *now*, when this function is called, not when the
/// future is first awaited. So a problem shows up at startup, as an error from
/// `main`. (axum awaits this future in a background task, where a failure
/// could go unnoticed and the server would never stop cleanly.)
///
/// `impl Future<Output = ()>` means "some future that produces nothing". Every
/// `async` block has its own unnamed type, so we can only describe it.
pub fn on_stop_signal() -> io::Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;

    // `async move`: async code that takes ownership of the two listeners
    // (`move`), so it can keep using them after this function has returned.
    Ok(async move {
        // `select!` waits on both at once and goes on with whichever comes
        // first. Each branch's value becomes `name`.
        let name = tokio::select! {
            _ = terminate.recv() => "SIGTERM",
            _ = interrupt.recv() => "SIGINT (Ctrl+C)",
        };
        info!("{name} received: finishing requests in flight, then stopping");
    })
}
