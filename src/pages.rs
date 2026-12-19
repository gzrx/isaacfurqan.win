//! The HTML pages, written with Maud.
//!
//! Maud's `html!` macro is HTML written as Rust: `p { "text" }` becomes
//! `<p>text</p>`, and `a href="/" { "Home" }` becomes `<a href="/">Home</a>`.
//! The compiler checks it, so a missing closing tag is a build error, not a
//! broken page. Any value inserted with `(value)` is HTML-escaped automatically:
//! text that contains `<script>` shows up as text and can't inject code.

use maud::{DOCTYPE, Html, html};

/// The frame every page shares: `<head>`, the navigation and the footer.
///
/// `title: &str` *borrows* the text: the caller keeps owning it, we only read
/// it. `content: Html` is *moved* in: the page-specific HTML now belongs to
/// this function, which places it inside `<main>`.
fn layout(title: &str, content: Html) -> Html {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                title { (title) }
                link rel="stylesheet" href="/assets/style.css";
            }
            body {
                header {
                    nav {
                        a href="/" { "Isaac Furqan" }
                        a href="/resume.pdf" { "Resume" }
                    }
                }
                main { (content) }
                footer {
                    p {
                        "Written in Rust with Axum and Maud. "
                        a href="https://github.com/gzrx/isaacfurqan.win" { "Source code" }
                    }
                }
            }
        }
    }
}

/// The home page, `/`.
pub fn home() -> Html {
    layout(
        "Isaac Furqan",
        html! {
            h1 { "Hello, I'm Isaac." }
            p {
                "This site is under construction. It's a web server I'm writing in Rust "
                "to learn the language, and it will hold my resume, projects and blog."
            }
            // `ul.links` is shorthand for `<ul class="links">`.
            ul.links {
                li { a href="https://github.com/gzrx" { "GitHub" } }
                li { a href="https://www.linkedin.com/in/isaacfurqan" { "LinkedIn" } }
            }
        },
    )
}

/// The page for any address that doesn't exist.
pub fn not_found() -> Html {
    layout(
        "Page not found | Isaac Furqan",
        html! {
            h1 { "Page not found" }
            p {
                "There's nothing at this address. "
                a href="/" { "Go to the home page" }
                "."
            }
        },
    )
}
