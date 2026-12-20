//! Blog posts: Markdown files in `posts/`, built into the program.
//!
//! Each post is one file, `posts/<slug>.md`. It starts with a few settings,
//! the *front matter*, between two `+++` lines. They're written in TOML, the
//! same format as Cargo.toml. The post itself follows, in Markdown:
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
//! The files are compiled into the program, like the stylesheet. So a post
//! goes live with a release, after CI has checked that it reads correctly.

use serde::Deserialize;
use toml::value::Date;

use crate::markdown;

/// Every post: its slug (the last part of its URL) and the file's text.
///
/// `include_str!` copies each file into the program at compile time, so a
/// misspelt file name is a build error. To add a post, put its file in
/// `posts/` and add a line here. A test fails if a file is missing from
/// this list.
const POST_FILES: &[(&str, &str)] = &[
    ("hello-world", include_str!("../posts/hello-world.md")),
    ("sample-post", include_str!("../posts/sample-post.md")),
];

/// A blog post, read from its file.
#[derive(Debug)]
pub struct Post {
    /// The last part of the post's URL, `/blog/<slug>`: the file's name.
    ///
    /// `&'static str` is borrowed text that lives as long as the program.
    /// The slugs and the post files are baked into the program, so they
    /// never go away and we never have to copy them.
    pub slug: &'static str,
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

/// Reads every post, newest first.
///
/// Called once at startup: a broken post stops the app with a clear message,
/// instead of failing a visitor's request later. CI runs the same check.
pub fn load_all() -> Result<Vec<Post>, String> {
    load(POST_FILES)
}

/// Reads the given post files, newest first. Separate from `load_all` so the
/// tests can feed it posts of their own.
pub fn load(files: &[(&'static str, &'static str)]) -> Result<Vec<Post>, String> {
    let mut posts = Vec::new();
    // `&(slug, text)` takes the tuple apart. The `&` is there because
    // iterating over a slice gives references to its items.
    for &(slug, text) in files {
        posts.push(parse(slug, text)?);
    }
    // Newest first. Two posts from the same day go in slug order, so the
    // order is the same on every run. `b.date.cmp(&a.date)` (b before a)
    // sorts in reverse; `then` only matters when the dates are equal.
    posts.sort_by(|a, b| b.date.cmp(&a.date).then(a.slug.cmp(b.slug)));
    Ok(posts)
}

/// The posts the site shows, newest first, shared by every request.
///
/// Drafts are left out when it's built, unless they're asked for. So the
/// post list, the post pages and (later) the feed all see the same posts, and
/// no page can show a draft by forgetting to check.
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

/// Reads one post file.
fn parse(slug: &'static str, text: &'static str) -> Result<Post, String> {
    // Every error names the file, so the message says where to look.
    let file = format!("posts/{slug}.md");
    if !is_valid_slug(slug) {
        return Err(format!(
            "{file}: a post's file name may only use a-z, 0-9 and -"
        ));
    }
    // `ok_or_else` turns `None` into an `Err` with our message.
    let (front_matter, markdown) = split_front_matter(text).ok_or_else(|| {
        format!("{file}: must start with a +++ line, then the settings, then another +++ line")
    })?;
    // `toml::from_str` needs to know what to fill: the type annotation on
    // `settings` tells it. Its error message names the line and the problem.
    let settings: FrontMatter =
        toml::from_str(front_matter).map_err(|err| format!("{file}: {err}"))?;
    if settings.title.trim().is_empty() {
        return Err(format!("{file}: the title is empty"));
    }
    Ok(Post {
        slug,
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
/// works out that they live as long as `text` does (lifetime elision), so
/// slices of a `&'static str` are `&'static str` too.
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
    use std::{fs, path::Path};

    use super::*;

    /// A post file with the given settings and a one-line body.
    ///
    /// `String::leak` turns a `String` into a `&'static str` by never freeing
    /// it, as if it were baked into the program. Fine in a test, which ends
    /// soon. In the app it would slowly eat memory.
    fn post_file(settings: &str) -> &'static str {
        format!("+++\n{settings}\n+++\n\nHello.\n").leak()
    }

    #[test]
    fn every_post_in_the_repo_loads() {
        // The real posts. If one is broken, this fails in CI, long before
        // a release could fail to start on the server.
        let posts = load_all().unwrap();
        assert_eq!(posts.len(), POST_FILES.len());
    }

    #[test]
    fn every_file_in_posts_is_listed() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("posts");
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            // Only Markdown files are posts.
            if path.extension().and_then(|ext| ext.to_str()) != Some("md") {
                continue;
            }
            let file_text = fs::read_to_string(&path).unwrap();
            let slug = path.file_stem().unwrap().to_str().unwrap();
            // Listed under its own file name, with that file's text.
            assert!(
                POST_FILES.contains(&(slug, file_text.as_str())),
                "{} is missing from POST_FILES in src/posts.rs, or listed under another slug",
                path.display()
            );
        }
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
        let post = parse("hi", post_file("title = \"Hi\"\ndate = 2026-12-20")).unwrap();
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
            let error = parse("hi", post_file(settings)).unwrap_err();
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
        for slug in ["", "My-Post", "my post", "a/b", "..", "café"] {
            assert!(!is_valid_slug(slug), "{slug:?}");
            assert!(parse(slug, post_file("title = \"Hi\"\ndate = 2026-12-20")).is_err());
        }
    }

    /// A published post and a draft.
    fn one_post_and_one_draft() -> Vec<Post> {
        load(&[
            ("public", post_file("title = \"Public\"\ndate = 2026-12-20")),
            (
                "unfinished",
                post_file("title = \"Unfinished\"\ndate = 2026-12-21\ndraft = true"),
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
            ("old", post_file("title = \"Old\"\ndate = 2025-01-01")),
            ("b-new", post_file("title = \"B\"\ndate = 2026-12-20")),
            ("a-new", post_file("title = \"A\"\ndate = 2026-12-20")),
        ])
        .unwrap();
        let slugs: Vec<&str> = posts.iter().map(|post| post.slug).collect();
        assert_eq!(slugs, ["a-new", "b-new", "old"]);
    }
}
