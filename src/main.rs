//! The portfolio website served at https://isaacfurqan.win.
//!
//! `main.rs` only starts the server. The rest lives in modules:
//! - `routes`: which URL runs which code
//! - `pages`: the HTML

// `mod x;` tells the compiler "there is a module in src/x.rs". Without
// this line the file isn't part of the program at all.
mod pages;
mod routes;

use tokio::net::TcpListener;

// `#[tokio::main]` turns `async fn main` into a normal `fn main` that starts the
// Tokio runtime (the engine that runs async code) and runs our code on it.
//
// `Result<(), Box<dyn std::error::Error>>` means: "returns nothing on success, or
// any kind of error". Together with `?` below, a failure (e.g. the port is
// already taken) ends the program with an error message instead of a panic.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = routes::router();

    // 127.0.0.1 is the loopback address: only programs on the same machine
    // can connect. On the VPS the Cloudflare tunnel is the only one that will.
    let listener = TcpListener::bind("127.0.0.1:8080").await?;
    println!("listening on http://{}", listener.local_addr()?);

    // Serve requests until the process is stopped.
    axum::serve(listener, app).await?;
    Ok(())
}
