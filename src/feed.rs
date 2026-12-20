//! The blog's Atom feed, `/blog/feed.xml`.
//!
//! A feed is a list of a site's posts in a format that feed readers (apps
//! that follow many blogs at once) check every so often for new ones. Atom
//! is one of the two common formats, the other being RSS. Atom has a proper
//! standard (RFC 4287) and one date format, and every feed reader reads it.
//!
//! The feed is XML. Maud is made for HTML, but XML looks the same: elements,
//! attributes and text, escaped the same way. Two differences matter here:
//! - Every element must be closed. Maud writes `link href="..";` as
//!   `<link href="..">`, which is fine in HTML but broken XML, so the feed
//!   writes `link href=".." {}`, which Maud closes: `<link href=".."></link>`.
//! - A post's HTML goes in as *text*, escaped (`<p>` becomes `&lt;p&gt;`).
//!   `type="html"` tells the reader to unescape it and show it as HTML.

use maud::{Html, html};

use crate::posts::Post;

/// The site's address. A feed reader shows posts away from our site, so
/// every link in the feed has to be a full address.
const SITE_URL: &str = "https://isaacfurqan.win";

/// The feed's "last updated" time when there are no posts yet: the day the
/// blog was added to the site. Atom requires one.
const BLOG_STARTED: &str = "2026-12-20";

/// The feed for these posts (newest first, as the blog keeps them).
pub fn atom(posts: &[Post]) -> Html {
    // The feed was last updated when its newest post was. `first()` gives
    // an `Option`: `None` for an empty list. `map_or` gives the default
    // for `None`, or runs the closure on the post inside a `Some`.
    let updated = posts
        .first()
        .map_or(BLOG_STARTED.to_string(), |post| post.date.to_string());

    html! {
        feed xmlns="http://www.w3.org/2005/Atom" {
            title { "Blog | Isaac Furqan" }
            // The feed's own address, and the page it belongs to.
            link rel="self" href={ (SITE_URL) "/blog/feed.xml" } {}
            link href={ (SITE_URL) "/blog" } {}
            // An id that never changes, so readers know it's the same feed.
            id { (SITE_URL) "/blog" }
            updated { (timestamp(&updated)) }
            author { name { "Isaac Furqan" } }
            @for post in posts {
                entry {
                    title { (post.title) }
                    link href={ (SITE_URL) "/blog/" (post.slug) } {}
                    // The post's address doubles as its id. Never change a
                    // published post's slug: readers would see a new post.
                    id { (SITE_URL) "/blog/" (post.slug) }
                    updated { (timestamp(&post.date.to_string())) }
                    @if let Some(summary) = &post.summary {
                        summary { (summary) }
                    }
                    // A `String` is escaped when it's inserted, which is
                    // exactly what `type="html"` expects.
                    content type="html" { (post.html) }
                }
            }
        }
    }
}

/// Atom wants a full date and time (RFC 3339). Posts only have a day, so
/// they count from midnight UTC.
fn timestamp(date: &str) -> String {
    format!("{date}T00:00:00Z")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::posts;

    fn feed_for(files: &[(&'static str, &'static str)]) -> String {
        atom(&posts::load(files).unwrap()).into_string()
    }

    #[test]
    fn each_post_is_an_entry_with_full_addresses() {
        let feed = feed_for(&[
            (
                "old",
                "+++\ntitle = \"Old\"\ndate = 2025-01-01\n+++\n\nOld.\n",
            ),
            (
                "new",
                "+++\ntitle = \"New\"\ndate = 2026-12-21\nsummary = \"Short.\"\n+++\n\nNew.\n",
            ),
        ]);
        assert!(
            feed.starts_with(r#"<feed xmlns="http://www.w3.org/2005/Atom">"#),
            "{feed}"
        );
        // The feed is as new as its newest post.
        assert!(
            feed.contains("<updated>2026-12-21T00:00:00Z</updated>"),
            "{feed}"
        );
        assert_eq!(feed.matches("<entry>").count(), 2);
        assert!(
            feed.contains(r#"<link href="https://isaacfurqan.win/blog/new"></link>"#),
            "{feed}"
        );
        assert!(
            feed.contains("<id>https://isaacfurqan.win/blog/old</id>"),
            "{feed}"
        );
        assert!(feed.contains("<summary>Short.</summary>"), "{feed}");
    }

    #[test]
    fn post_html_goes_in_escaped_and_titles_too() {
        let feed = feed_for(&[(
            "x",
            "+++\ntitle = \"Fish & chips\"\ndate = 2026-12-20\n+++\n\nSome *Markdown*.\n",
        )]);
        assert!(feed.contains("<title>Fish &amp; chips</title>"), "{feed}");
        assert!(
            feed.contains(
                r#"<content type="html">&lt;p&gt;Some &lt;em&gt;Markdown&lt;/em&gt;.&lt;/p&gt;"#
            ),
            "{feed}"
        );
    }

    #[test]
    fn an_empty_feed_is_still_a_valid_feed() {
        let feed = atom(&[]).into_string();
        assert!(
            feed.contains("<updated>2026-12-20T00:00:00Z</updated>"),
            "{feed}"
        );
        assert!(
            feed.contains("<id>https://isaacfurqan.win/blog</id>"),
            "{feed}"
        );
        assert!(!feed.contains("<entry>"), "{feed}");
    }

    #[test]
    fn every_link_is_closed_as_xml_requires() {
        let feed = feed_for(&[("x", "+++\ntitle = \"X\"\ndate = 2026-12-20\n+++\n\nX.\n")]);
        assert_eq!(feed.matches("<link ").count(), 3);
        assert_eq!(feed.matches("</link>").count(), 3);
    }
}
