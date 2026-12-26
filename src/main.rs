//! The portfolio website served at https://isaacfurqan.win.
//!
//! `main.rs` reads the command line, then starts the server or checks a
//! content folder. The rest lives in modules:
//! - `config`: settings from environment variables
//! - `logging`: what the server prints while it runs
//! - `routes`: which URL runs which code
//! - `layers`: middleware that runs around every request
//! - `rate_limit`: how many requests a visitor may send
//! - `client_ip`: the visitor's IP address, as Cloudflare passes it on
//! - `shutdown`: stopping cleanly on SIGTERM or Ctrl+C
//! - `content`: reading content files from a folder
//! - `markdown`: turning a post's Markdown into HTML
//! - `pages`: the HTML
//! - `assets`: the stylesheet and its fingerprinted address
//! - `feed`: the blog's Atom feed
//! - `posts`: the blog posts, read from the content folder at startup
//! - `projects`: the projects, read the same way
//! - `resume`: the resume page, read from its file on every request

// `mod x;` tells the compiler "there is a module in src/x.rs". Without
// this line the file isn't part of the program at all.
mod assets;
mod client_ip;
mod config;
mod content;
mod feed;
mod layers;
mod logging;
mod markdown;
mod pages;
mod posts;
mod projects;
mod rate_limit;
mod resume;
mod routes;
mod shutdown;

use std::{env, error::Error, net::SocketAddr, path::Path, process::ExitCode, sync::Arc};

use tokio::net::TcpListener;
use tracing::info;

use crate::{
    config::Config,
    posts::{Blog, Post},
    projects::{Project, Projects},
    rate_limit::RateLimiter,
    routes::AppState,
};

/// How to run the program, printed when the arguments don't fit.
const USAGE: &str = "usage: portfolio                         serve the website
       portfolio check-content <folder>   check the posts and projects in <folder>";

/// Picks what to do from the command-line arguments.
///
/// `ExitCode` is what the program reports to whoever started it: 0 for
/// success, anything else for a failure. Scripts and systemd read it.
fn main() -> ExitCode {
    // `env::args()` gives the program's own name first, then each argument.
    // `skip(1)` drops the name. (It panics on an argument that isn't valid
    // UTF-8; `env::args_os` wouldn't, but ours are plain words and paths.)
    let args: Vec<String> = env::args().skip(1).collect();

    // A *slice pattern* matches the list by its shape: `[]` is no arguments,
    // `[command, folder]` exactly two. The `if` after it (a *match guard*)
    // adds a condition the pattern alone can't express.
    let result = match args.as_slice() {
        [] => serve(),
        [command, folder] if command == "check-content" => check_content(Path::new(folder)),
        // Anything else is a mistake, including arguments the app used to
        // ignore. Better to stop than to start a server nobody asked for.
        // Exit code 2 is the usual one for "used wrongly".
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            // `eprintln!` prints to stderr, where error messages belong, so
            // they never mix with what a command prints on stdout.
            eprintln!("portfolio: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Every post and every project in the content folder `folder`, drafts
/// included. A broken file is an error that names it.
///
/// The website and `check-content` both call this. So a folder that passes
/// the check is one the website can start with.
///
/// It returns a *tuple*: two values of different types, without having to
/// define a struct for a pair that's taken apart right away.
fn load_content(folder: &Path) -> Result<(Vec<Post>, Vec<Project>), String> {
    // `join` adds a name to a path.
    let posts = posts::load_dir(&folder.join("posts"))?;
    let projects = projects::load_dir(&folder.join("projects"))?;
    Ok((posts, projects))
}

/// `portfolio check-content <folder>`: reads the content in `folder` with the
/// code the site runs at startup, and fails if a file is broken.
///
/// Publishing runs it before new content replaces the old. It prints for two
/// readers:
/// - stdout: each post and project the live site would show, one per line, as
///   `posts/<slug>` or `projects/<slug>`, so a script can check afterwards that
///   the site lists them;
/// - stderr: a summary for the person running it.
fn check_content(folder: &Path) -> Result<(), Box<dyn Error>> {
    let (posts, projects) = load_content(folder)?;
    let checked = posts.len() + projects.len();
    // The same filters the live site uses: drafts hidden.
    let blog = Blog::new(posts, false);
    let projects = Projects::new(projects, false);
    for post in blog.posts() {
        println!("posts/{}", post.slug);
    }
    for project in projects.all() {
        println!("projects/{}", project.slug);
    }
    let (blog, projects) = (blog.posts().len(), projects.all().len());
    eprintln!(
        "{}: {checked} file(s) checked, {blog} post(s) and {projects} project(s) shown, {} draft(s) hidden",
        folder.display(),
        checked - blog - projects
    );
    Ok(())
}

/// Runs the website until SIGTERM or Ctrl+C.
///
/// `#[tokio::main]` turns this `async fn` into a normal function that starts
/// the Tokio runtime (the engine that runs async code) and runs our code on
/// it. It works on any function, not just `main`, so `check-content` never
/// starts a runtime it doesn't need.
///
/// `Result<(), Box<dyn Error>>` means: "returns nothing on success, or any
/// kind of error". Together with `?` below, a failure (e.g. the port is
/// already taken) ends up in `main`, which prints it and exits with 1.
#[tokio::main]
async fn serve() -> Result<(), Box<dyn Error>> {
    // First, so that everything after this can log.
    logging::init();

    // `from_env` returns `Result<Config, String>`. `?` converts the `String`
    // error into the `Box<dyn Error>` that `main` returns.
    let config = Config::from_env()?;
    // Read every blog post and project now: a broken file stops the app here,
    // with a message that names it. `Arc` lets every request share them.
    let (posts, projects) = load_content(&config.content_dir)?;
    let state = AppState {
        blog: Arc::new(Blog::new(posts, config.show_drafts)),
        projects: Arc::new(Projects::new(projects, config.show_drafts)),
    };
    // Catch SIGTERM and Ctrl+C from here on (see shutdown.rs), before the
    // "listening" line below tells anyone we're ready.
    let stop = shutdown::on_stop_signal()?;
    let limiter = RateLimiter::default();
    // `tokio::spawn` starts a *task*: async code that runs in the background,
    // next to the server, for as long as the program runs. This one keeps the
    // rate limiter's memory small. `clone()` copies only the `Arc` pointer
    // inside, so the task and the middleware share the same buckets.
    tokio::spawn(limiter.clone().forget_idle_visitors());
    // `state.clone()` copies the two `Arc` pointers inside, not the posts and
    // projects, so we can still count them below.
    let app = layers::wrap(routes::router(&config, state.clone()), limiter);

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
        "{} blog posts and {} projects shown, drafts {}",
        state.blog.posts().len(),
        state.projects.all().len(),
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
