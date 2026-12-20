//! Blog posts: Markdown files read from the content folder at startup.
//!
//! Each post is one file, `<content folder>/posts/<slug>.md`. It starts with
//! a few settings, the *front matter*, between two `+++` lines. They're
//! written in TOML, the same format as Cargo.toml. The post itself follows,
//! in Markdown:
//!
//! ```text
//! +++
//! title = "My first post"
//! date = 2026-12-20
//! summary = "One sentence for the post list and the feed."
//! +++
//!
//! The post, in Markdown.
//! ```
//!
//! Posts aren't part of the program. They're content, like the resume, so a
//! new post doesn't need a new release. The app reads them once, at
//! startup: a broken post stops it with a message that names the file,
//! instead of failing a visitor's request later.

use std::{fs, path::Path};

use serde::Deserialize;
use toml::value::Date;

use crate::markdown;

/// A blog post, read from its file.
#[derive(Debug)]
pub struct Post {
    /// The last part of the post's URL, `/blog/<slug>`: the file's name
    /// without `.md`.
    ///
    /// A `String`, not a `&str`: the post owns its slug. It comes from a
    /// file name read at startup, which is gone once the folder has been
    /// read, so there's nothing that lives long enough to borrow it from.
    pub slug: String,
    pub title: String,
    /// The day the post was published.
    pub date: Date,
    /// One sentence for the post list and the feed. Optional.
    pub summary: Option<String>,
    /// A draft isn't shown on the live site.
    pub draft: bool,
    /// The post itself, turned from Markdown into HTML once, at startup.
    pub html: String,
}

/// The settings at the top of a post file, exactly as they're written there.
///
/// `#[derive(Deserialize)]` makes serde write the code that fills this
/// struct from TOML, matching each setting to the field with the same name.
/// A setting that's missing, or has the wrong type (`date = "soon"`), is an
/// error that names the line.
#[derive(Deserialize)]
// A setting with no field here is an error too, so a typo such as `titel`
// can't be ignored without anyone noticing.
#[serde(deny_unknown_fields)]
struct FrontMatter {
    title: String,
    // A TOML date, written without quotes: `date = 2026-12-20`. The toml crate
    // checks it's a real day, and refuses a time of day or a time zone.
    date: Date,
    // `Option`: the setting may be left out, and then it's `None`.
    summary: Option<String>,
    // `default`: when left out, the type's default value, `false` for a bool.
    #[serde(default)]
    draft: bool,
}

/// Reads every post in the folder `dir`, newest first.
///
/// The folder must exist. A missing folder is an error, not an empty blog:
/// otherwise a typo in the settings, or posts that were never published,
/// would quietly empty the blog. An empty folder is fine, and the blog then
/// says "No posts yet."
///
/// Only `<slug>.md` files belong in the folder. Anything else is an error
/// that names it, rather than something skipped without a word: a file named
/// `My-Post.md` or `post.txt` would otherwise just never show up. Folders
/// and symlinks are errors too, because posts are plain files, and a symlink
/// could point anywhere on the server.
pub fn load_dir(dir: &Path) -> Result<Vec<Post>, String> {
    // A path doesn't have to be valid UTF-8, so it can't go into a message
    // as it is. `display()` gives a printable version.
    let folder = dir.display();

    // `read_dir` lists the folder. It fails if the folder is missing or
    // can't be read, and `map_err` turns its `io::Error` into our message.
    // Each entry it lists can fail on its own too, hence the second `?`.
    let mut entries = Vec::new();
    for entry in
        fs::read_dir(dir).map_err(|err| format!("{folder}: can't read the posts folder: {err}"))?
    {
        entries.push(entry.map_err(|err| format!("{folder}: {err}"))?);
    }
    // The system lists a folder in no particular order. Sorting by name
    // means that with two bad files, the error is the same on every run.
    entries.sort_by_key(|entry| entry.file_name());

    let mut posts = Vec::new();
    for entry in entries {
        let path = entry.path();
        // Every error from here on starts with the file's path.
        let file = path.display();
        // `into_string` gives the name as a `String`, or fails if it isn't
        // valid UTF-8 (`_` ignores what it gives back then).
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{file}: a post's file name must be plain text"))?;
        // `let ... else`: if the pattern doesn't match (the name doesn't end
        // in ".md", so `strip_suffix` gives `None`), run the `else` block,
        // which has to leave the function. Otherwise `slug` is the name
        // without ".md".
        let Some(slug) = name.strip_suffix(".md") else {
            return Err(format!(
                "{file}: only <slug>.md files belong in the posts folder"
            ));
        };
        // `file_type` describes the entry itself: for a symlink, it says
        // "symlink" instead of following it to what it points at.
        let kind = entry.file_type().map_err(|err| format!("{file}: {err}"))?;
        if !kind.is_file() {
            return Err(format!(
                "{file}: not a plain file (folders and symlinks aren't posts)"
            ));
        }
        let text = fs::read_to_string(&path).map_err(|err| format!("{file}: {err}"))?;
        posts.push(parse(slug, &text).map_err(|err| format!("{file}: {err}"))?);
    }
    sort_newest_first(&mut posts);
    Ok(posts)
}

/// Reads posts from `(slug, text)` pairs, newest first, as if they were
/// files in `posts/`. Only the tests use it, to make up posts of their
/// own: `#[cfg(test)]` leaves it out of the real program.
#[cfg(test)]
pub fn load(files: &[(&str, &str)]) -> Result<Vec<Post>, String> {
    let mut posts = Vec::new();
    // `&(slug, text)` takes the tuple apart. The `&` is there because
    // iterating over a slice gives references to its items.
    for &(slug, text) in files {
        posts.push(parse(slug, text).map_err(|err| format!("posts/{slug}.md: {err}"))?);
    }
    sort_newest_first(&mut posts);
    Ok(posts)
}

/// Newest first. Two posts from the same day go in slug order, so the
/// order is the same on every run. `b.date.cmp(&a.date)` (b before a)
/// sorts in reverse; `then` only matters when the dates are equal.
///
/// `&mut [Post]` borrows the list so we can reorder it in place. A
/// `&mut Vec<Post>` turns into one automatically.
fn sort_newest_first(posts: &mut [Post]) {
    posts.sort_by(|a, b| b.date.cmp(&a.date).then(a.slug.cmp(&b.slug)));
}

/// The posts the site shows, newest first, shared by every request.
///
/// Drafts are left out when it's built, unless they're asked for. So the
/// post list, the post pages and the feed all see the same posts, and no
/// page can show a draft by forgetting to check.
pub struct Blog {
    // Private: other modules read the posts through the methods below, so
    // nothing outside this file can add or remove one.
    posts: Vec<Post>,
}

impl Blog {
    /// The blog for these posts. `show_drafts` comes from the settings: on
    /// the laptop, to preview a draft; never on the server.
    pub fn new(mut posts: Vec<Post>, show_drafts: bool) -> Blog {
        // `retain` keeps the posts for which the closure says `true`.
        posts.retain(|post| show_drafts || !post.draft);
        Blog { posts }
    }

    /// Every post shown, newest first.
    ///
    /// `&[Post]` is a *slice*: a borrowed view of the list. Callers can read
    /// the posts but not change them, and nothing is copied.
    pub fn posts(&self) -> &[Post] {
        &self.posts
    }

    /// The post with this slug, or `None` if there isn't one (or it's a
    /// hidden draft).
    ///
    /// A plain search from the start. A `HashMap` would find a post faster
    /// among thousands, but a blog has tens, and the list keeps its order.
    pub fn find(&self, slug: &str) -> Option<&Post> {
        self.posts.iter().find(|post| post.slug == slug)
    }
}

/// Reads one post from its slug and its text.
///
/// The errors don't name the file: the caller knows where the text came
/// from, and adds that in front.
fn parse(slug: &str, text: &str) -> Result<Post, String> {
    if !is_valid_slug(slug) {
        return Err(String::from(
            "a post's file name may only use a-z, 0-9 and -, then .md",
        ));
    }
    // `ok_or_else` turns `None` into an `Err` with our message.
    let (front_matter, markdown) = split_front_matter(text).ok_or_else(|| {
        String::from("must start with a +++ line, then the settings, then another +++ line")
    })?;
    // `toml::from_str` needs to know what to fill: the type annotation on
    // `settings` tells it. Its error message names the line and the problem.
    let settings: FrontMatter = toml::from_str(front_matter).map_err(|err| err.to_string())?;
    if settings.title.trim().is_empty() {
        return Err(String::from("the title is empty"));
    }
    Ok(Post {
        // `to_string` copies the borrowed slug into a `String` the post owns.
        slug: slug.to_string(),
        title: settings.title,
        date: settings.date,
        summary: settings.summary,
        draft: settings.draft,
        html: markdown::to_html(markdown),
    })
}

/// Splits a post file into its settings and its Markdown, or `None` if it
/// doesn't start with the `+++` lines.
///
/// No new text is made: both parts are *slices*, views into `text`. Rust
/// works out that they live as long as `text` does (lifetime elision).
fn split_front_matter(text: &str) -> Option<(&str, &str)> {
    // `?` works on `Option` too: if `strip_prefix` gives `None` (the text
    // doesn't start with "+++"), return `None` right away.
    let rest = text.strip_prefix("+++\n")?;
    rest.split_once("\n+++\n")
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

    use super::*;

    /// A post file with the given settings and a one-line body.
    fn post_file(settings: &str) -> String {
        format!("+++\n{settings}\n+++\n\nHello.\n")
    }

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

    /// The posts the tests read, in `tests/fixtures/content/posts/`: a
    /// published test post and the sample post, a draft.
    fn fixture_posts() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/content/posts")
    }

    #[test]
    fn the_fixture_posts_load() {
        let posts = load_dir(&fixture_posts()).unwrap();
        let slugs: Vec<&str> = posts.iter().map(|post| post.slug.as_str()).collect();
        assert_eq!(slugs, ["test-post", "sample-post"]);
        assert!(posts[1].draft);
    }

    #[test]
    fn posts_in_a_folder_are_read_newest_first() {
        let dir = TempDir::new("two-posts");
        dir.write(
            "older.md",
            &post_file("title = \"Older\"\ndate = 2025-01-01"),
        );
        dir.write(
            "newer.md",
            &post_file("title = \"Newer\"\ndate = 2026-12-21"),
        );
        let posts = load_dir(&dir.0).unwrap();
        let slugs: Vec<&str> = posts.iter().map(|post| post.slug.as_str()).collect();
        assert_eq!(slugs, ["newer", "older"]);
        assert_eq!(posts[1].title, "Older");
    }

    #[test]
    fn an_empty_folder_is_an_empty_blog() {
        let dir = TempDir::new("empty");
        assert!(load_dir(&dir.0).unwrap().is_empty());
    }

    #[test]
    fn a_missing_folder_is_an_error_that_names_it() {
        let dir = TempDir::new("missing");
        let missing = dir.0.join("posts");
        let error = load_dir(&missing).unwrap_err();
        assert!(
            error.starts_with(&format!(
                "{}: can't read the posts folder",
                missing.display()
            )),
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
            dir.write(name, &post_file("title = \"Hi\"\ndate = 2026-12-20"));
            let error = load_dir(&dir.0).unwrap_err();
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
        let error = load_dir(&dir.0).unwrap_err();
        assert!(error.contains("folder.md: not a plain file"), "{error}");

        // A symlink to a good post is refused too.
        let dir = TempDir::new("symlink");
        symlink(
            fixture_posts().join("sample-post.md"),
            dir.0.join("link.md"),
        )
        .unwrap();
        let error = load_dir(&dir.0).unwrap_err();
        assert!(error.contains("link.md: not a plain file"), "{error}");
    }

    #[test]
    fn a_broken_post_in_a_folder_is_an_error_that_names_it() {
        let dir = TempDir::new("broken");
        dir.write("broken.md", "No settings at all.\n");
        let error = load_dir(&dir.0).unwrap_err();
        let file = dir.0.join("broken.md");
        assert!(
            error.starts_with(&format!("{}: must start with a +++ line", file.display())),
            "{error}"
        );
    }

    #[test]
    fn settings_and_markdown_are_read() {
        let text = "+++\ntitle = \"Hi\"\ndate = 2026-12-20\nsummary = \"Short.\"\ndraft = true\n+++\n\nThe *post*.\n";
        let post = parse("hi", text).unwrap();
        assert_eq!(post.slug, "hi");
        assert_eq!(post.title, "Hi");
        assert_eq!(post.date.to_string(), "2026-12-20");
        assert_eq!(post.summary.as_deref(), Some("Short."));
        assert!(post.draft);
        assert_eq!(post.html, "<p>The <em>post</em>.</p>\n");
    }

    #[test]
    fn summary_and_draft_may_be_left_out() {
        let post = parse("hi", &post_file("title = \"Hi\"\ndate = 2026-12-20")).unwrap();
        assert_eq!(post.summary, None);
        assert!(!post.draft);
    }

    #[test]
    fn mistakes_in_the_settings_are_errors_that_name_the_file() {
        for settings in [
            // A typo in a setting's name.
            "titel = \"Hi\"\ndate = 2026-12-20",
            // No date.
            "title = \"Hi\"",
            // A date with a time of day.
            "title = \"Hi\"\ndate = 2026-12-20T10:00:00Z",
            // A date that doesn't exist.
            "title = \"Hi\"\ndate = 2026-02-30",
            // A date in quotes is text, not a date.
            "title = \"Hi\"\ndate = \"2026-12-20\"",
            // An empty title.
            "title = \" \"\ndate = 2026-12-20",
        ] {
            let error = load(&[("hi", post_file(settings).as_str())]).unwrap_err();
            assert!(
                error.starts_with("posts/hi.md: "),
                "{settings:?} gave: {error}"
            );
        }
    }

    #[test]
    fn a_file_without_front_matter_is_an_error() {
        for text in ["Just Markdown.\n", "+++\ntitle = \"Hi\"\n", ""] {
            let error = parse("hi", text).unwrap_err();
            assert!(error.contains("+++"), "{text:?} gave: {error}");
        }
    }

    #[test]
    fn slugs_only_use_lowercase_letters_digits_and_dashes() {
        assert!(is_valid_slug("my-2nd-post"));
        for slug in ["", "My-Post", "my post", "a/b", "..", "café", ".hidden"] {
            assert!(!is_valid_slug(slug), "{slug:?}");
            assert!(parse(slug, &post_file("title = \"Hi\"\ndate = 2026-12-20")).is_err());
        }
    }

    /// A published post and a draft.
    fn one_post_and_one_draft() -> Vec<Post> {
        load(&[
            (
                "public",
                post_file("title = \"Public\"\ndate = 2026-12-20").as_str(),
            ),
            (
                "unfinished",
                post_file("title = \"Unfinished\"\ndate = 2026-12-21\ndraft = true").as_str(),
            ),
        ])
        .unwrap()
    }

    #[test]
    fn drafts_are_hidden_unless_asked_for() {
        let blog = Blog::new(one_post_and_one_draft(), false);
        assert_eq!(blog.posts().len(), 1);
        assert!(blog.find("public").is_some());
        assert!(blog.find("unfinished").is_none());

        let preview = Blog::new(one_post_and_one_draft(), true);
        assert_eq!(preview.posts().len(), 2);
        assert!(preview.find("unfinished").is_some());
    }

    #[test]
    fn an_unknown_slug_finds_nothing() {
        let blog = Blog::new(one_post_and_one_draft(), true);
        assert!(blog.find("no-such-post").is_none());
        assert!(blog.find("").is_none());
    }

    #[test]
    fn newest_post_comes_first_and_same_day_posts_go_by_slug() {
        let posts = load(&[
            (
                "old",
                post_file("title = \"Old\"\ndate = 2025-01-01").as_str(),
            ),
            (
                "b-new",
                post_file("title = \"B\"\ndate = 2026-12-20").as_str(),
            ),
            (
                "a-new",
                post_file("title = \"A\"\ndate = 2026-12-20").as_str(),
            ),
        ])
        .unwrap();
        let slugs: Vec<&str> = posts.iter().map(|post| post.slug.as_str()).collect();
        assert_eq!(slugs, ["a-new", "b-new", "old"]);
    }
}
