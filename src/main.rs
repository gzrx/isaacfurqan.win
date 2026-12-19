//! The portfolio website served at https://isaacfurqan.win.
//!
//! The smallest useful web server: one route, `/healthz`, that answers "ok".
//! The deploy script and monitoring use it to ask "is the app up?".

use axum::{Router, routing::get};
use tokio::net::TcpListener;

// `#[tokio::main]` turns `async fn main` into a normal `fn main` that starts the
// Tokio runtime (the engine that runs async code) and runs our code on it.
//
// `Result<(), Box<dyn std::error::Error>>` means: "returns nothing on success, or
// any kind of error". Together with `?` below, a failure (e.g. the port is
// already taken) ends the program with an error message instead of a panic.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // A Router maps paths to handler functions. `get(...)` = only for GET
    // (and HEAD) requests; other methods get "405 Method Not Allowed".
    let app = Router::new().route("/healthz", get(healthz));

    // 127.0.0.1 is the loopback address: only programs on the same machine
    // can connect. On the VPS the Cloudflare tunnel is the only one that will.
    let listener = TcpListener::bind("127.0.0.1:8080").await?;
    println!("listening on http://{}", listener.local_addr()?);

    // Serve requests until the process is stopped.
    axum::serve(listener, app).await?;
    Ok(())
}

/// Handler for `GET /healthz`.
///
/// A handler is an async function whose return value axum knows how to turn
/// into an HTTP response. A `&'static str` (text that lives for the whole
/// program) becomes `200 OK` with a `text/plain` body.
async fn healthz() -> &'static str {
    "ok"
}
