//! Reading content files from a folder: the part that's the same whatever
//! the files hold.
//!
//! Content is Markdown files, one per item, each named `<slug>.md`. A file
//! starts with a few settings, the *front matter*, between two `+++` lines.
//! They're written in TOML, the same format as Cargo.toml. The Markdown
//! follows:
//!
//! ```text
//! +++
//! title = "A title"
//! +++
//!
//! The text, in Markdown.
//! ```
//!
//! This module finds the files, checks their names and splits them. Which
//! settings a file may have, and what becomes of it, is up to the module that
//! asks: `posts.rs` for blog posts, `projects.rs` for projects.

use std::{fs, path::Path};

use serde::de::DeserializeOwned;

/// Reads every `<slug>.md` file in the folder `dir`, in name order, and
/// hands each one's slug and text to `parse`.
///
/// This is a *generic* function: `T` stands for whatever type `parse` makes
/// out of a file. The compiler works out `T` from the `parse` it's given, and
/// builds a version of this function for each one, as if we had written them
/// by hand.
///
/// `impl Fn(&str, &str) -> Result<T, String>` reads: "anything that can be
/// called with two texts and gives back a `T` or an error message". That can
/// be a closure, or simply the name of a function.
///
/// The folder must exist. A missing folder is an error, not an empty list:
/// otherwise a typo in the settings, or content that was never published,
/// would quietly empty the site. An empty folder is fine.
///
/// Only `<slug>.md` files belong in the folder. Anything else is an error
/// that names it, rather than something skipped without a word: a file named
/// `My-Post.md` or `post.txt` would otherwise just never show up. Folders
/// and symlinks are errors too, because content is plain files, and a symlink
/// could point anywhere on the server.
pub fn load_dir<T>(
    dir: &Path,
    parse: impl Fn(&str, &str) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    // A path doesn't have to be valid UTF-8, so it can't go into a message
    // as it is. `display()` gives a printable version.
    let folder = dir.display();

    // `read_dir` lists the folder. It fails if the folder is missing or
    // can't be read, and `map_err` turns its `io::Error` into our message.
    // Each entry it lists can fail on its own too, hence the second `?`.
    let mut entries = Vec::new();
    for entry in
        fs::read_dir(dir).map_err(|err| format!("{folder}: can't read this folder: {err}"))?
    {
        entries.push(entry.map_err(|err| format!("{folder}: {err}"))?);
    }
    // The system lists a folder in no particular order. Sorting by name
    // means that with two bad files, the error is the same on every run.
    entries.sort_by_key(|entry| entry.file_name());

    let mut items = Vec::new();
    for entry in entries {
        let path = entry.path();
        // Every error from here on starts with the file's path.
        let file = path.display();
        // `into_string` gives the name as a `String`, or fails if it isn't
        // valid UTF-8 (`_` ignores what it gives back then).
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{file}: a file's name must be plain text"))?;
        // `let ... else`: if the pattern doesn't match (the name doesn't end
        // in ".md", so `strip_suffix` gives `None`), run the `else` block,
        // which has to leave the function. Otherwise `slug` is the name
        // without ".md".
        let Some(slug) = name.strip_suffix(".md") else {
            return Err(format!(
                "{file}: only <slug>.md files belong in this folder"
            ));
        };
        if !is_valid_slug(slug) {
            return Err(format!(
                "{file}: a file's name may only use a-z, 0-9 and -, then .md"
            ));
        }
        // `file_type` describes the entry itself: for a symlink, it says
        // "symlink" instead of following it to what it points at.
        let kind = entry.file_type().map_err(|err| format!("{file}: {err}"))?;
        if !kind.is_file() {
            return Err(format!(
                "{file}: not a plain file (folders and symlinks don't belong here)"
            ));
        }
        let text = fs::read_to_string(&path).map_err(|err| format!("{file}: {err}"))?;
        // `parse` doesn't know which file the text came from. We do, so we
        // put the path in front of its message.
        items.push(parse(slug, &text).map_err(|err| format!("{file}: {err}"))?);
    }
    Ok(items)
}

/// Splits a content file into its settings and its Markdown, and reads the
/// settings into an `S`.
///
/// `S` is generic too, with a condition. `S: DeserializeOwned` (a *trait
/// bound*) accepts only types that serde can fill, which is what
/// `#[derive(Deserialize)]` on a struct provides. "Owned" means the struct
/// keeps no references into `text`.
///
/// The Markdown is a *slice*, a view into `text`: nothing is copied.
pub fn split_settings<S: DeserializeOwned>(text: &str) -> Result<(S, &str), String> {
    // `ok_or_else` turns `None` into an `Err` with our message.
    let (front_matter, markdown) = split_front_matter(text).ok_or_else(|| {
        String::from("must start with a +++ line, then the settings, then another +++ line")
    })?;
    // `toml::from_str` can fill many types. It fills an `S` here, because
    // that's what this function promises to return. Its error message names
    // the line and the problem.
    let settings = toml::from_str(front_matter).map_err(|err| err.to_string())?;
    Ok((settings, markdown))
}

/// The text between the `+++` lines and the text after them, or `None` if
/// the file doesn't start with `+++` lines. A file may end right after its
/// settings, and the text after them is then empty.
///
/// No new text is made: both parts are slices of `text`. Rust works out that
/// they live as long as `text` does (lifetime elision).
fn split_front_matter(text: &str) -> Option<(&str, &str)> {
    // `?` works on `Option` too: if `strip_prefix` gives `None` (the text
    // doesn't start with "+++"), return `None` right away.
    let rest = text.strip_prefix("+++\n")?;
    rest.split_once("\n+++\n")
        // `or_else` runs only if that gave `None`: perhaps the file ends at
        // the closing `+++`, without a line break after it. Some editors save
        // files that way.
        .or_else(|| Some((rest.strip_suffix("\n+++")?, "")))
}

/// Slugs end up in URLs, so they stick to characters that never need escaping.
fn is_valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::symlink, path::PathBuf, process};

    use serde::Deserialize;

    use super::*;

    /// A new, empty folder for one test, removed when the test ends.
    ///
    /// A *tuple struct*: one unnamed field, read as `.0`.
    struct TempDir(PathBuf);

    impl TempDir {
        /// `name` keeps the tests apart, and the process id keeps two
        /// `cargo test` runs at the same time apart.
        fn new(name: &str) -> TempDir {
            let path = env::temp_dir().join(format!("portfolio-test-{}-{name}", process::id()));
            fs::create_dir_all(&path).unwrap();
            TempDir(path)
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.0.join(name), text).unwrap();
        }
    }

    // `Drop` runs when a `TempDir` goes away, at the end of the test, even
    // one that fails halfway.
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The simplest thing to make out of a file: its slug and its text, as a
    /// pair. So here `T` is `(String, String)`.
    fn keep(slug: &str, text: &str) -> Result<(String, String), String> {
        Ok((slug.to_string(), text.to_string()))
    }

    #[test]
    fn each_file_is_handed_over_with_its_slug_in_name_order() {
        let dir = TempDir::new("two-files");
        dir.write("b.md", "Second.");
        dir.write("a-1.md", "First.");
        let files = load_dir(&dir.0, keep).unwrap();
        assert_eq!(
            files,
            [
                ("a-1".to_string(), "First.".to_string()),
                ("b".to_string(), "Second.".to_string()),
            ]
        );
    }

    #[test]
    fn an_empty_folder_is_an_empty_list() {
        let dir = TempDir::new("empty");
        assert!(load_dir(&dir.0, keep).unwrap().is_empty());
    }

    #[test]
    fn a_missing_folder_is_an_error_that_names_it() {
        let dir = TempDir::new("missing");
        let missing = dir.0.join("posts");
        let error = load_dir(&missing, keep).unwrap_err();
        assert!(
            error.starts_with(&format!("{}: can't read this folder", missing.display())),
            "{error}"
        );
    }

    #[test]
    fn anything_but_a_slug_md_file_is_an_error_that_names_it() {
        // `enumerate` counts along, to give each case its own folder.
        for (i, name) in [
            "notes.txt",
            "no-extension",
            "README.md",
            "My-Post.md",
            ".hidden.md",
        ]
        .into_iter()
        .enumerate()
        {
            let dir = TempDir::new(&format!("bad-name-{i}"));
            dir.write(name, "Hello.");
            let error = load_dir(&dir.0, keep).unwrap_err();
            let file = dir.0.join(name);
            assert!(
                error.starts_with(&format!("{}: ", file.display())),
                "{name}: {error}"
            );
        }
    }

    #[test]
    fn folders_and_symlinks_are_errors_even_with_a_good_name() {
        let dir = TempDir::new("folder");
        fs::create_dir(dir.0.join("folder.md")).unwrap();
        let error = load_dir(&dir.0, keep).unwrap_err();
        assert!(error.contains("folder.md: not a plain file"), "{error}");

        // A symlink to a good file is refused too.
        let elsewhere = TempDir::new("symlink-target");
        elsewhere.write("good.md", "Hello.");
        let dir = TempDir::new("symlink");
        symlink(elsewhere.0.join("good.md"), dir.0.join("link.md")).unwrap();
        let error = load_dir(&dir.0, keep).unwrap_err();
        assert!(error.contains("link.md: not a plain file"), "{error}");
    }

    #[test]
    fn an_error_from_parse_gets_the_files_path_in_front() {
        let dir = TempDir::new("broken");
        dir.write("broken.md", "Hello.");
        // A closure this time. It never makes a `T`, so the compiler can't
        // work out which type that would be, and `::<String>` tells it.
        let error = load_dir::<String>(&dir.0, |_, _| Err("no good".to_string())).unwrap_err();
        let file = dir.0.join("broken.md");
        assert_eq!(error, format!("{}: no good", file.display()));
    }

    /// Settings made up for these tests.
    #[derive(Deserialize)]
    struct Settings {
        title: String,
    }

    #[test]
    fn settings_and_markdown_are_split() {
        let text = "+++\ntitle = \"Hi\"\n+++\n\nThe text.\n";
        // The type on the left picks `S`.
        let (settings, markdown): (Settings, &str) = split_settings(text).unwrap();
        assert_eq!(settings.title, "Hi");
        assert_eq!(markdown, "\nThe text.\n");
    }

    #[test]
    fn a_file_may_end_after_its_settings() {
        for text in ["+++\ntitle = \"Hi\"\n+++\n", "+++\ntitle = \"Hi\"\n+++"] {
            let (settings, markdown): (Settings, &str) = split_settings(text).unwrap();
            assert_eq!(settings.title, "Hi");
            assert_eq!(markdown, "", "{text:?}");
        }
    }

    #[test]
    fn a_file_without_front_matter_is_an_error() {
        for text in ["Just Markdown.\n", "+++\ntitle = \"Hi\"\n", ""] {
            // `.err()` drops the `Ok` side, which has no `Debug` to print.
            let error = split_settings::<Settings>(text).err().unwrap();
            assert!(error.contains("+++"), "{text:?} gave: {error}");
        }
    }

    #[test]
    fn slugs_only_use_lowercase_letters_digits_and_dashes() {
        assert!(is_valid_slug("my-2nd-post"));
        for slug in ["", "My-Post", "my post", "a/b", "..", "café", ".hidden"] {
            assert!(!is_valid_slug(slug), "{slug:?}");
        }
    }
}
