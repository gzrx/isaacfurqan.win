//! Turning the Markdown of a post, a project or the resume into HTML.
//!
//! pulldown-cmark reads Markdown as a stream of *events*: "a paragraph
//! starts", "some text", "emphasis starts", "the paragraph ends", and so on.
//! Its HTML writer turns those events into HTML. In between, we can look at
//! each event and change it. That's how raw HTML gets turned off below.

use pulldown_cmark::{Event, Options, Parser, html};

/// Turns Markdown into HTML.
///
/// The result is ready to go into a page as it is: the text in it has
/// already been escaped (`<` became `&lt;`), and the only tags in it are
/// the ones Markdown produces.
pub fn to_html(markdown: &str) -> String {
    // A few extras on top of standard Markdown (CommonMark), the same ones
    // GitHub has: tables, ~~strikethrough~~ and footnotes. `|` combines
    // the flags.
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES;

    // `Parser` is an *iterator*: it hands out one event at a time. `map`
    // wraps it in another iterator that runs our closure on each event.
    // Nothing runs yet: iterators are lazy, and the work happens when
    // `push_html` below asks for the events one by one.
    let events = Parser::new_ext(markdown, options).map(|event| match event {
        // Markdown lets a post contain raw HTML, such as `<div>` or
        // `<script>`, which the writer would copy into the page untouched.
        // We turn it into plain text instead, so it shows up on the page as
        // written, and a post is only ever Markdown. Our Content-Security-
        // Policy would block a script anyway; this keeps it from getting
        // that far.
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        // Every other event goes through unchanged.
        other => other,
    });

    let mut html_out = String::new();
    // Writes the HTML for every event into `html_out`. `&mut` lends the
    // string to `push_html` so it can add to it.
    html::push_html(&mut html_out, events);
    html_out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_becomes_html() {
        assert_eq!(
            to_html("Some *emphasis* and a [link](https://example.com)."),
            "<p>Some <em>emphasis</em> and a <a href=\"https://example.com\">link</a>.</p>\n"
        );
    }

    #[test]
    fn code_blocks_keep_their_language_as_a_class() {
        // The class is what a stylesheet (or, later, a highlighter) can use.
        let html = to_html("```rust\nlet x = 1 < 2;\n```\n");
        assert_eq!(
            html,
            "<pre><code class=\"language-rust\">let x = 1 &lt; 2;\n</code></pre>\n"
        );
    }

    #[test]
    fn tables_and_strikethrough_work() {
        let html = to_html("| a | b |\n|---|---|\n| 1 | 2 |\n\n~~old~~\n");
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("<del>old</del>"), "{html}");
    }

    #[test]
    fn raw_html_is_shown_as_text() {
        // As a block of its own and inside a paragraph.
        for markdown in [
            "<script>alert(1)</script>\n",
            "Hello <b onclick=\"x()\">there</b>.\n",
        ] {
            let html = to_html(markdown);
            assert!(!html.contains("<script"), "{html}");
            assert!(!html.contains("<b "), "{html}");
            assert!(html.contains("&lt;"), "{html}");
        }
    }

    #[test]
    fn text_is_escaped() {
        assert_eq!(
            to_html("1 < 2 & 3 > 2\n"),
            "<p>1 &lt; 2 &amp; 3 &gt; 2</p>\n"
        );
    }
}
