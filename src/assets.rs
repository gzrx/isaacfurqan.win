//! The stylesheet, and the address it's served at.
//!
//! Browsers and Cloudflare keep a copy of the stylesheet so they don't fetch
//! it on every page. The longer they keep it, the faster the site, but then a
//! changed stylesheet takes that long to reach visitors. The usual way out is
//! *cache busting*: put a fingerprint of the file's contents in its address,
//! `/assets/style.3f2a9c1b0d4e5f67.css`. A changed file gets a new address,
//! which nobody has cached, so the old copy can be kept for a year: it's never
//! asked for again.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::LazyLock,
};

/// The stylesheet, copied into the binary at compile time by `include_str!`.
///
/// Code-like assets ship *inside* the program: a release is one file, and the
/// CSS can never be out of step with the HTML that uses it.
pub const STYLE_CSS: &str = include_str!("../assets/style.css");

/// The stylesheet's address, with a fingerprint of its contents.
///
/// A `static` is one value for the whole program, like a `const`, but a
/// `const` must be computed by the compiler, and `format!` can't run
/// there. `LazyLock` runs the closure the first time the value is used, once,
/// even if several threads ask at the same moment, and keeps the result.
pub static STYLE_PATH: LazyLock<String> =
    LazyLock::new(|| format!("/assets/style.{:016x}.css", fingerprint(STYLE_CSS)));

/// A 64-bit number that changes whenever `text` does.
///
/// `DefaultHasher` is the hash function Rust's `HashMap` uses (SipHash). It
/// isn't meant for security, and a new Rust version may give different
/// numbers. Neither matters here: all we need is a new address when the CSS
/// changes, and a new address after a Rust update only costs one download.
fn fingerprint(text: &str) -> u64 {
    // `Hash` is the trait for "can be fed to a hash function"; `Hasher`
    // is the hash function. `hash` feeds the text in, `finish` reads out
    // the number.
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_has_a_fingerprint_of_16_hex_digits() {
        let fingerprint = STYLE_PATH
            .strip_prefix("/assets/style.")
            .and_then(|rest| rest.strip_suffix(".css"))
            .unwrap();
        assert_eq!(fingerprint.len(), 16, "{}", *STYLE_PATH);
        assert!(fingerprint.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn the_fingerprint_changes_with_the_text_and_only_then() {
        assert_eq!(
            fingerprint("a { color: red }"),
            fingerprint("a { color: red }")
        );
        assert_ne!(
            fingerprint("a { color: red }"),
            fingerprint("a { color: blue }")
        );
    }
}
