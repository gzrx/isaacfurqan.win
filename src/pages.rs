//! The HTML pages, written with Maud.
//!
//! Maud's `html!` macro is HTML written as Rust: `p { "text" }` becomes
//! `<p>text</p>`, and `a href="/" { "Home" }` becomes `<a href="/">Home</a>`.
//! The compiler checks it, so a missing closing tag is a build error, not a
//! broken page. Any value inserted with `(value)` is HTML-escaped automatically:
//! text that contains `<script>` shows up as text and can't inject code.

use maud::{DOCTYPE, Html, display, html};

use crate::{assets::STYLE_PATH, posts::Post, projects::Project};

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
                // The address changes with the stylesheet (see assets.rs).
                link rel="stylesheet" href=(STYLE_PATH.as_str());
                // Lets browsers and feed readers find the blog's feed from any page.
                link rel="alternate" type="application/atom+xml" title="Blog | Isaac Furqan" href="/blog/feed.xml";
            }
            body {
                header {
                    nav {
                        a href="/" { "Isaac Furqan" }
                        a href="/projects" { "Projects" }
                        a href="/blog" { "Blog" }
                        a href="/resume" { "Resume" }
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
                // `mailto:` opens the visitor's mail app. The text is the address
                // itself, so it can also be read and copied without one.
                li { a href="mailto:hello@isaacfurqan.win" { "hello@isaacfurqan.win" } }
            }
        },
    )
}

/// The list of posts, `/blog`.
///
/// `posts: &[Post]` borrows the list: the page only reads it.
pub fn blog_index(posts: &[Post]) -> Html {
    layout(
        "Blog | Isaac Furqan",
        html! {
            h1 { "Blog" }
            // `@if`, `@else` and `@for` are Maud's control flow, the same as
            // Rust's `if` and `for` but producing HTML.
            @if posts.is_empty() {
                p { "No posts yet." }
            } @else {
                ul.posts {
                    @for post in posts {
                        li {
                            (post_date(post))
                            // `{ "/blog/" (post.slug) }` joins the pieces into one
                            // attribute value: `href="/blog/my-post"`.
                            h2 { a href={ "/blog/" (post.slug) } { (post.title) } }
                            // `@if let`: only when the post has a summary.
                            @if let Some(summary) = &post.summary {
                                p { (summary) }
                            }
                        }
                    }
                }
            }
        },
    )
}

/// One post, `/blog/<slug>`.
pub fn blog_post(post: &Post) -> Html {
    layout(
        &format!("{} | Isaac Furqan", post.title),
        html! {
            article {
                h1 { (post.title) }
                (post_date(post))
                // Everything else in this file is escaped, so a `<` in a title
                // shows up as a `<`. `from_already_escaped` says "this is
                // HTML already, insert it as is". That's safe only because
                // markdown.rs made it, escaping the text and turning raw HTML
                // into text. `clone` copies the post's HTML for this page (a
                // few kilobytes); the original stays with the blog.
                (Html::from_already_escaped(post.html.clone()))
            }
            p { a href="/blog" { "All posts" } }
        },
    )
}

/// A post's date, and a "Draft" label when drafts are being previewed.
///
/// `<time datetime="...">` tells browsers, search engines and screen
/// readers that this text is a date, in a form they can read.
fn post_date(post: &Post) -> Html {
    html! {
        p.meta {
            // `display` writes a value the way `format!("{}")` would, escaped.
            time datetime=(display(post.date)) { (display(post.date)) }
            @if post.draft {
                span.draft { "Draft" }
            }
        }
    }
}

/// The project list, `/projects`.
pub fn projects_index(projects: &[Project]) -> Html {
    layout(
        "Projects | Isaac Furqan",
        html! {
            h1 { "Projects" }
            @if projects.is_empty() {
                p { "No projects yet." }
            } @else {
                ul.projects {
                    @for project in projects {
                        // The `id` lets a link go straight to one project:
                        // `/projects#my-project`.
                        li id=(project.slug) {
                            (project_meta(project))
                            h2 {
                                // Only a project with a text has a page to link to.
                                @if project.html.is_some() {
                                    a href={ "/projects/" (project.slug) } { (project.title) }
                                } @else {
                                    (project.title)
                                }
                            }
                            @if let Some(summary) = &project.summary {
                                p { (summary) }
                            }
                            (project_details(project))
                        }
                    }
                }
            }
        },
    )
}

/// One project, `/projects/<slug>`, or `None` if it has no text and so no
/// page of its own.
pub fn project(project: &Project) -> Option<Html> {
    // `as_ref` looks into the `Option` without taking the `String` out of the
    // project. `?` returns `None` right away if there's nothing inside.
    let text = project.html.as_ref()?;
    Some(layout(
        &format!("{} | Isaac Furqan", project.title),
        html! {
            article {
                h1 { (project.title) }
                (project_meta(project))
                (project_details(project))
                // HTML that markdown.rs made, as in `blog_post` above.
                (Html::from_already_escaped(text.clone()))
            }
            p { a href="/projects" { "All projects" } }
        },
    ))
}

/// A project's month and role, and a "Draft" label when drafts are being
/// previewed.
fn project_meta(project: &Project) -> Html {
    html! {
        p.meta {
            time datetime=(project.date.iso()) { (display(project.date)) }
            @if let Some(role) = &project.role {
                " · " (role)
            }
            @if project.draft {
                span.draft { "Draft" }
            }
        }
    }
}

/// A project's tags and links. Whatever it doesn't have leaves nothing on
/// the page, not even an empty list.
fn project_details(project: &Project) -> Html {
    html! {
        @if !project.tags.is_empty() {
            ul.tags {
                @for tag in &project.tags {
                    li { (tag) }
                }
            }
        }
        // `||` is "or", and `is_some` asks an `Option` whether it holds a value.
        @if project.repo.is_some() || project.demo.is_some() {
            ul.links {
                @if let Some(repo) = &project.repo {
                    li { a href=(repo) { "Source" } }
                }
                @if let Some(demo) = &project.demo {
                    li { a href=(demo) { "Demo" } }
                }
            }
        }
    }
}

/// The resume, `/resume`.
///
/// `text: String` is moved in, not borrowed: the resume is read anew for each
/// request, so this page is the only one that needs it, and nothing has to be
/// copied.
pub fn resume(text: String) -> Html {
    layout(
        "Resume | Isaac Furqan",
        html! {
            // `download` makes the browser save the file, under this name,
            // instead of opening it.
            p.download {
                a href="/resume.pdf" download="isaac-furqan-resume.pdf" { "Download PDF" }
            }
            article.resume {
                // HTML that markdown.rs made, as in `blog_post` above. It
                // starts with the `<h1>`, the name.
                (Html::from_already_escaped(text))
            }
        },
    )
}

/// The page for when something on our side is broken.
///
/// It doesn't say what: that's in the log, for us, and none of a visitor's
/// business.
pub fn server_error() -> Html {
    layout(
        "Something went wrong | Isaac Furqan",
        html! {
            h1 { "Something went wrong" }
            p {
                "This page can't be shown right now. Please try again later, or "
                a href="/" { "go to the home page" }
                "."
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
