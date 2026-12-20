//! The portfolio website served at https://isaacfurqan.win.
//!
//! `main.rs` only starts the server. The rest lives in modules:
//! - `config`: settings from environment variables
//! - `logging`: what the server prints while it runs
//! - `routes`: which URL runs which code
//! - `layers`: middleware that runs around every request
//! - `rate_limit`: how many requests a visitor may send
//! - `client_ip`: the visitor's IP address, as Cloudflare passes it on
//! - `shutdown`: stopping cleanly on SIGTERM or Ctrl+C
//! - `markdown`: turning a post's Markdown into HTML
//! - `pages`: the HTML
//! - `assets`: the stylesheet and its fingerprinted address
//! - `feed`: the blog's Atom feed
//! - `posts`: the blog posts, read from the content folder at startup

// `mod x;` tells the compiler "there is a module in src/x.rs". Without
// this line the file isn't part of the program at all.
mod assets;
mod client_ip;
mod config;
mod feed;
mod layers;
mod logging;
mod markdown;
mod pages;
mod posts;
mod rate_limit;
mod routes;
mod shutdown;

use std::{net::SocketAddr, sync::Arc};

use tokio::net::TcpListener;
use tracing::info;

use crate::{config::Config, posts::Blog, rate_limit::RateLimiter};

// `#[tokio::main]` turns `async fn main` into a normal `fn main` that starts the
// Tokio runtime (the engine that runs async code) and runs our code on it.
//
// `Result<(), Box<dyn std::error::Error>>` means: "returns nothing on success, or
// any kind of error". Together with `?` below, a failure (e.g. the port is
// already taken) ends the program with an error message instead of a panic.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // First, so that everything after this can log.
    logging::init();

    // `from_env` returns `Result<Config, String>`. `?` converts the `String`
    // error into the `Box<dyn Error>` that `main` returns.
    let config = Config::from_env()?;
    // Read every blog post now, from the `posts` folder in the content
    // folder: a broken one stops the app here, with a message that names the
    // file. `join` adds a name to a path. `Arc` lets every request share them.
    let posts = posts::load_dir(&config.content_dir.join("posts"))?;
    let blog = Arc::new(Blog::new(posts, config.show_drafts));
    // Catch SIGTERM and Ctrl+C from here on (see shutdown.rs), before the
    // "listening" line below tells anyone we're ready.
    let stop = shutdown::on_stop_signal()?;
    let limiter = RateLimiter::default();
    // `tokio::spawn` starts a *task*: async code that runs in the background,
    // next to the server, for as long as the program runs. This one keeps the
    // rate limiter's memory small. `clone()` copies only the `Arc` pointer
    // inside, so the task and the middleware share the same buckets.
    tokio::spawn(limiter.clone().forget_idle_visitors());
    // `Arc::clone` makes a second pointer to the same posts, so `main` can
    // still count them below.
    let app = layers::wrap(routes::router(&config, Arc::clone(&blog)), limiter);

    // The default address, 127.0.0.1, is loopback: only programs on the same
    // machine can connect. On the VPS the Cloudflare tunnel is the only one that will.
    let listener = TcpListener::bind(config.addr).await?;
    // `info!` works like `println!`, but goes through the logger: the line gets
    // a level (INFO), and a timestamp when it isn't going to the journal.
    //
    // `env!` is filled in by the compiler, not when the program runs: Cargo
    // passes the `version` from Cargo.toml as CARGO_PKG_VERSION. So the journal
    // says which version started, which helps after a deploy or a rollback.
    info!(
        "portfolio {} listening on http://{}, content from {}",
        env!("CARGO_PKG_VERSION"),
        listener.local_addr()?,
        config.content_dir.display()
    );
    // After the "listening" line, which the tests and the deploy expect first.
    info!(
        "{} blog posts shown, drafts {}",
        blog.posts().len(),
        if config.show_drafts {
            "included"
        } else {
            "hidden"
        }
    );

    // Serve requests until a stop signal arrives.
    // `into_make_service_with_connect_info` attaches each connection's address
    // to its requests (`ConnectInfo`). The rate limiter uses it when there's no
    // Cloudflare header (see client_ip.rs).
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    // Once `stop` finishes: stop accepting connections, let the requests in
    // flight finish, then return here.
    .with_graceful_shutdown(stop)
    .await?;

    info!("stopped");
    Ok(())
}
