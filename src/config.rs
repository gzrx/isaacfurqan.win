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
    /// Folder with content that isn't in git: the resume PDF, the blog posts
    /// in its `posts` folder and the projects in `projects`.
    /// `PORTFOLIO_CONTENT_DIR`, default `content` (relative to where the app is started).
    pub content_dir: PathBuf,
    /// Whether draft posts and projects are shown. `PORTFOLIO_SHOW_DRAFTS=1` on the
    /// laptop to preview one; never set on the server. Default: not shown.
    pub show_drafts: bool,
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

        // `.ok()` turns the `Result` into an `Option`: unset is `None`.
        let show_drafts = parse_show_drafts(env::var("PORTFOLIO_SHOW_DRAFTS").ok())?;

        Ok(Config {
            addr,
            content_dir,
            show_drafts,
        })
    }
}

/// `PORTFOLIO_SHOW_DRAFTS`: unset or `0` hides drafts, `1` shows them.
///
/// Anything else is an error rather than a guess: `true` or `yes` would be
/// easy to type, and quietly hiding the drafts would look like a bug.
///
/// A separate function so the tests can call it. Changing real environment
/// variables in a test would affect every test running at the same time.
fn parse_show_drafts(value: Option<String>) -> Result<bool, String> {
    // `as_deref` turns `Option<String>` into `Option<&str>`, so `match` can
    // compare it with text in quotes.
    match value.as_deref() {
        None | Some("0") => Ok(false),
        Some("1") => Ok(true),
        Some(other) => Err(format!(
            "PORTFOLIO_SHOW_DRAFTS must be 1 or 0, not {other:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_are_shown_only_with_1() {
        assert_eq!(parse_show_drafts(None), Ok(false));
        assert_eq!(parse_show_drafts(Some("0".to_string())), Ok(false));
        assert_eq!(parse_show_drafts(Some("1".to_string())), Ok(true));
        assert!(parse_show_drafts(Some("yes".to_string())).is_err());
    }
}
