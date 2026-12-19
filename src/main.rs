//! The portfolio website served at https://isaacfurqan.win.
//!
//! `main.rs` only starts the server. The rest lives in modules:
//! - `config`: settings from environment variables
//! - `routes`: which URL runs which code
//! - `pages`: the HTML

// `mod x;` tells the compiler "there is a module in src/x.rs". Without
// this line the file isn't part of the program at all.
mod config;
mod pages;
mod routes;

use tokio::net::TcpListener;

use crate::config::Config;

// `#[tokio::main]` turns `async fn main` into a normal `fn main` that starts the
// Tokio runtime (the engine that runs async code) and runs our code on it.
//
// `Result<(), Box<dyn std::error::Error>>` means: "returns nothing on success, or
// any kind of error". Together with `?` below, a failure (e.g. the port is
// already taken) ends the program with an error message instead of a panic.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // `from_env` returns `Result<Config, String>`. `?` converts the `String`
    // error into the `Box<dyn Error>` that `main` returns.
    let config = Config::from_env()?;
    let app = routes::router(&config);

    // The default address, 127.0.0.1, is loopback: only programs on the same
    // machine can connect. On the VPS the Cloudflare tunnel is the only one that will.
    let listener = TcpListener::bind(config.addr).await?;
    println!(
        "listening on http://{}, content from {}",
        listener.local_addr()?,
        config.content_dir.display()
    );

    // Serve requests until the process is stopped.
    axum::serve(listener, app).await?;
    Ok(())
}
