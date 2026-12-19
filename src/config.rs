//! Settings that differ between the laptop and the server.
//!
//! They come from environment variables, so the same binary runs in both
//! places: on the VPS the systemd unit sets them, on the laptop the defaults
//! below just work.

use std::{env, net::SocketAddr, path::PathBuf};

/// Everything the app needs to know at startup.
pub struct Config {
    /// Where to listen. `PORTFOLIO_ADDR`, default `127.0.0.1:8080`.
    pub addr: SocketAddr,
    /// Folder with content that isn't in git, such as the resume PDF.
    /// `PORTFOLIO_CONTENT_DIR`, default `content` (relative to where the app is started).
    pub content_dir: PathBuf,
}

impl Config {
    /// Reads the settings from the environment.
    ///
    /// Returns `Err` with a readable message if a value is set but invalid,
    /// so a typo in the systemd unit stops the app at startup with a clear
    /// error instead of misbehaving later.
    pub fn from_env() -> Result<Config, String> {
        // `env::var` returns a `Result`: `Ok(text)` if the variable is set,
        // `Err` if not. `unwrap_or_else` turns the `Err` case into the default.
        let addr_text =
            env::var("PORTFOLIO_ADDR").unwrap_or_else(|_| String::from("127.0.0.1:8080"));

        // `.parse()` turns text into a `SocketAddr`. It can fail, so it returns a
        // `Result` too. `map_err` swaps the library's error for our own message,
        // and `?` returns early from this function if it's an `Err`.
        let addr = addr_text.parse().map_err(|err| {
            format!("PORTFOLIO_ADDR is not an ip:port address ({addr_text}): {err}")
        })?;

        // `var_os` (not `var`) because a path doesn't have to be valid UTF-8.
        // It returns an `Option`: `Some(value)` or `None` if unset.
        let content_dir = env::var_os("PORTFOLIO_CONTENT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("content"));

        Ok(Config { addr, content_dir })
    }
}
