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

use std::path::Path;

use serde::Deserialize;
use toml::value::Date;

use crate::{content, markdown};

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

/// Reads every post in the folder `dir`, newest first. `content.rs` has the
/// rules for the folder and its files.
pub fn load_dir(dir: &Path) -> Result<Vec<Post>, String> {
    // `parse` without brackets: we hand over the function itself, and
    // `content::load_dir` calls it once for each file. It gives back a
    // `Post`, so the list is a `Vec<Post>`.
    let mut posts = content::load_dir(dir, parse)?;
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
/// from, and adds that in front. It has checked the slug too.
fn parse(slug: &str, text: &str) -> Result<Post, String> {
    // The type on the left tells `split_settings` which settings to read.
    let (settings, markdown): (FrontMatter, &str) = content::split_settings(text)?;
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A post file with the given settings and a one-line body.
    fn post_file(settings: &str) -> String {
        format!("+++\n{settings}\n+++\n\nHello.\n")
    }

    /// The posts the tests read, in `tests/fixtures/content/posts/`: a
    /// published test post and the sample post, a draft.
    fn fixture_posts() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/content/posts")
    }

    #[test]
    fn posts_in_a_folder_are_read_newest_first() {
        let posts = load_dir(&fixture_posts()).unwrap();
        let slugs: Vec<&str> = posts.iter().map(|post| post.slug.as_str()).collect();
        assert_eq!(slugs, ["test-post", "sample-post"]);
        assert!(posts[1].draft);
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
