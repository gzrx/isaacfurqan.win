//! The resume as a web page.
//!
//! The resume is content, like the posts: one Markdown file, `resume.md`, next
//! to the PDF in the content folder. Both are made from the same source, so
//! they always say the same.
//!
//! Unlike the posts, it isn't kept in memory. It's read again for every
//! request, the way `/resume.pdf` is, so a new resume is live as soon as the
//! file is replaced, with no restart.

use std::{
    io::{self, ErrorKind},
    path::Path,
};

use tokio::fs;

use crate::markdown;

/// Reads the resume and turns it into HTML, or gives `None` if there's no
/// such file.
///
/// The return type has two layers, because three things can happen:
/// - `Ok(Some(html))`: here it is;
/// - `Ok(None)`: no resume has been published. Nothing is broken;
/// - `Err(err)`: there is a file, but it can't be read.
///
/// The posts are read with `std::fs`, before the server starts. Here that
/// would be a mistake: it makes the whole thread wait for the disk, and one
/// thread serves many visitors. `tokio::fs` has the same functions, but
/// `async`. At the `.await`, the thread goes on with other requests until the
/// file has been read.
pub async fn load(file: &Path) -> io::Result<Option<String>> {
    // `match` can look inside the error too. The `if` after a pattern is a
    // *match guard*: that arm counts only if the condition holds as well.
    match fs::read_to_string(file).await {
        Ok(text) => Ok(Some(markdown::to_html(&text))),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file in `tests/fixtures/`.
    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[tokio::test]
    async fn the_resume_becomes_html() {
        let html = load(&fixture("content/resume.md")).await.unwrap().unwrap();
        assert!(html.starts_with("<h1>Test Person</h1>"), "{html}");
        assert!(html.contains("<li>Tested things.</li>"), "{html}");
    }

    #[tokio::test]
    async fn no_file_is_none_and_not_an_error() {
        assert_eq!(load(&fixture("no-such-file.md")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_an_error() {
        // The file isn't valid UTF-8, and a `String` always is.
        let error = load(&fixture("broken-resume/resume.md")).await.unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidData);
    }
}
