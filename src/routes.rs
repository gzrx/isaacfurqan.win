//! Which URL runs which code.

use std::{path, sync::Arc};

use axum::{
    Router,
    extract::{FromRef, Path, State},
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, get_service},
};
use maud::Html;
use tower_http::services::ServeFile;
use tracing::error;

use crate::{
    assets::{STYLE_CSS, STYLE_PATH},
    config::Config,
    feed, pages,
    posts::Blog,
    projects::Projects,
    resume,
};

/// How long browsers and Cloudflare may keep the stylesheet: a year, the
/// longest that's commonly honoured. `immutable` adds "it will never change
/// at this address, so don't even check". Safe because a changed stylesheet
/// gets a new address (see assets.rs).
const STYLE_CACHE_CONTROL: &str = "public, max-age=31536000, immutable";

/// How long browsers and Cloudflare may reuse the resume without asking again.
///
/// Five minutes: a new resume replaces the file without a release, and should
/// be live within minutes, with no cache to empty by hand. It's still long
/// enough for Cloudflare to answer most requests itself.
const RESUME_CACHE_CONTROL: &str = "public, max-age=300";

/// The router's *state*: everything the handlers share.
///
/// Requests run on several threads at once, and each needs the posts or the
/// projects. An `Arc` ("atomically reference counted") lets them all share
/// one copy: cloning it copies a pointer and adds one to a counter, never the
/// posts. When the last clone goes away, the posts are freed.
///
/// axum clones the state for each request. The derived `Clone` clones each
/// field, so here that's two pointers.
#[derive(Clone)]
pub struct AppState {
    pub blog: Arc<Blog>,
    pub projects: Arc<Projects>,
}

/// How to get the blog out of the whole state.
///
/// A handler that asks for `State<Arc<Blog>>` wants only a part of
/// `AppState`. axum gets it through its `FromRef` trait: "make this type from
/// a reference to that one". So a blog handler names the one thing it needs,
/// and doesn't change when the state grows.
impl FromRef<AppState> for Arc<Blog> {
    fn from_ref(state: &AppState) -> Arc<Blog> {
        Arc::clone(&state.blog)
    }
}

/// The same for the projects.
impl FromRef<AppState> for Arc<Projects> {
    fn from_ref(state: &AppState) -> Arc<Projects> {
        Arc::clone(&state.projects)
    }
}

/// Builds the router: the table of paths and the handler for each.
///
/// `config: &Config` borrows the settings: the router only needs to read
/// them once, while it's being built. `state` is moved in: the router keeps it.
pub fn router(config: &Config, state: AppState) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/healthz", get(healthz))
        // Only the current fingerprint exists. Any other address, the old
        // `/assets/style.css` included, gets the 404 page. `as_str` borrows
        // the text inside the `String`.
        .route(STYLE_PATH.as_str(), get(stylesheet))
        // `{slug}` matches one path segment and hands it to the handler.
        .route("/blog", get(blog_index))
        // A fixed path wins over `{slug}`, so this never reaches blog_post.
        // (A slug can't contain a dot anyway.)
        .route("/blog/feed.xml", get(blog_feed))
        .route("/blog/{slug}", get(blog_post))
        .route("/projects", get(projects_index))
        .route("/projects/{slug}", get(project))
        // The resume page needs one thing no other handler does: where its file
        // is. So this route gets a state of its own, right here, and
        // `AppState` doesn't have to carry it.
        //
        // `Arc::from` turns the `PathBuf` into an `Arc<Path>`: like `Arc<Blog>`,
        // cloning it for a request copies a pointer, not the text.
        .route(
            "/resume",
            get(resume_page).with_state(Arc::from(config.content_dir.join("resume.md"))),
        )
        // Content, unlike code, lives on disk and changes without a new release.
        // `ServeFile` reads the file on every request and handles the details
        // PDF viewers rely on (content type, Last-Modified, range requests).
        // If the file is missing it answers 404.
        //
        // `.layer(...)` here wraps this one route only, unlike the layers in
        // layers.rs that wrap every route.
        .route(
            "/resume.pdf",
            get_service(ServeFile::new(config.content_dir.join("resume.pdf")))
                .layer(middleware::map_response(cache_resume)),
        )
        // Anything not matched above.
        .fallback(not_found)
        // Handlers can now ask for the state, or a part of it, with
        // `State(...)`.
        .with_state(state)
}

/// `GET /`: Maud's `Html` becomes a `200 OK` HTML response.
async fn home() -> Html {
    pages::home()
}

/// `GET /blog`: the list of posts.
///
/// `State(blog): State<Arc<Blog>>` is an *extractor*: axum sees the type
/// and hands the handler that part of the router's state. The pattern
/// `State(blog)` unwraps it, so `blog` is the `Arc<Blog>` itself.
async fn blog_index(State(blog): State<Arc<Blog>>) -> Html {
    pages::blog_index(blog.posts())
}

/// `GET /blog/feed.xml`: the Atom feed.
///
/// The headers in the tuple override the HTML type Maud would set.
async fn blog_feed(State(blog): State<Arc<Blog>>) -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "application/atom+xml; charset=utf-8"),
            // Feed readers ask every so often; an hour's caching is plenty
            // for a blog, and lets Cloudflare answer most of them.
            (header::CACHE_CONTROL, "public, max-age=3600"),
        ],
        feed::atom(blog.posts()).into_string(),
    )
}

/// `GET /blog/{slug}`: one post, or our 404 page.
///
/// `Path(slug)` is the `{slug}` part of the URL. Returning a `Result`
/// works because axum can turn both sides into a response: `Ok` is the page
/// with `200 OK`, `Err` the 404.
async fn blog_post(
    State(blog): State<Arc<Blog>>,
    Path(slug): Path<String>,
) -> Result<Html, (StatusCode, Html)> {
    match blog.find(&slug) {
        Some(post) => Ok(pages::blog_post(post)),
        // An unknown slug, or a draft while drafts are hidden: the same 404,
        // so a visitor can't tell that a draft exists.
        None => Err(not_found_page()),
    }
}

/// `GET /projects`: the list of projects.
async fn projects_index(State(projects): State<Arc<Projects>>) -> Html {
    pages::projects_index(projects.all())
}

/// `GET /projects/{slug}`: one project, or our 404 page.
///
/// Three things can go wrong: there's no such project, it's a hidden draft,
/// or it has no text and so no page. `find` and `pages::project` both answer
/// with an `Option`, so no `match` is needed, only a chain:
/// - `and_then` passes a project that was found on to the next step, which
///   can say `None` as well;
/// - `ok_or_else` turns `Some(page)` into `Ok(page)`, and `None` into the
///   `Err` that the closure makes.
async fn project(
    State(projects): State<Arc<Projects>>,
    Path(slug): Path<String>,
) -> Result<Html, (StatusCode, Html)> {
    projects
        .find(&slug)
        .and_then(pages::project)
        .ok_or_else(not_found_page)
}

/// `GET /resume`: the resume as a page.
///
/// `path::Path` is the standard library's type for a file's path. The `Path`
/// imported above is axum's extractor for a part of the URL: two types with
/// the same name, told apart by the module in front.
///
/// The three outcomes of `resume::load` become three responses. A missing file
/// is a 404, like any page that doesn't exist. A file that can't be read is
/// our fault, not the visitor's, so it's a 500, and the reason goes to the log.
async fn resume_page(State(file): State<Arc<path::Path>>) -> Result<Html, (StatusCode, Html)> {
    match resume::load(&file).await {
        Ok(Some(text)) => Ok(pages::resume(text)),
        Ok(None) => Err(not_found_page()),
        Err(err) => {
            error!("can't read {}: {err}", file.display());
            Err((StatusCode::INTERNAL_SERVER_ERROR, pages::server_error()))
        }
    }
}

/// `GET /healthz`: "is the app up?", for the deploy script and monitoring.
async fn healthz() -> &'static str {
    "ok"
}

/// `GET /assets/style.<fingerprint>.css`.
///
/// Returns a *tuple*: axum builds the response from its parts, here
/// (headers, body). `impl IntoResponse` says "some type axum can turn into a
/// response" without spelling out which one.
async fn stylesheet() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, STYLE_CACHE_CONTROL),
        ],
        STYLE_CSS,
    )
}

/// Lets browsers and Cloudflare cache the resume, but only a real copy of it.
///
/// 200 is the file, 206 a part of it (PDF viewers ask for pieces), and 304
/// means "the copy you have is still current". A 404 must not be cached: once
/// the file is uploaded, it should show up straight away.
async fn cache_resume(mut response: Response) -> Response {
    let status = response.status();
    if status.is_success() || status == StatusCode::NOT_MODIFIED {
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static(RESUME_CACHE_CONTROL),
        );
    }
    response
}

/// Fallback for unknown paths.
async fn not_found() -> (StatusCode, Html) {
    not_found_page()
}

/// A `404` with our page: axum builds the response from (status code, body).
fn not_found_page() -> (StatusCode, Html) {
    (StatusCode::NOT_FOUND, pages::not_found())
}

// Tests live next to the code they test. `#[cfg(test)]` means this module is
// compiled only for `cargo test`, never into the real website.
#[cfg(test)]
mod tests {

    use axum::{
        body::{Body, to_bytes},
        http::Request,
        response::Response,
    };
    // A trait that adds `.oneshot()` to the router. Traits add methods to types
    // that already exist; the method is only usable once the trait is imported.
    use tower::ServiceExt;

    // `super` is the parent module (the routes code above): import all of it.
    use super::*;
    use crate::{posts, projects};

    /// Settings whose content folder is `dir`, relative to the repo root.
    fn config_with_content(dir: &str) -> Config {
        Config {
            addr: "127.0.0.1:0".parse().unwrap(),
            // `env!` is filled in at compile time with the repo's folder.
            content_dir: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir),
            show_drafts: false,
        }
    }

    /// A blog with one post and one draft, made up for the tests, so they
    /// don't depend on the real posts.
    fn test_blog(show_drafts: bool) -> Arc<Blog> {
        let posts = posts::load(&[
            (
                "hello",
                "+++\ntitle = \"Hello <world>\"\ndate = 2026-12-20\nsummary = \"The first one.\"\n+++\n\nSome *Markdown*.\n",
            ),
            (
                "unfinished",
                "+++\ntitle = \"Unfinished\"\ndate = 2026-12-21\ndraft = true\n+++\n\nNot yet.\n",
            ),
        ])
        .unwrap();
        Arc::new(Blog::new(posts, show_drafts))
    }

    /// Two projects and a draft, made up for the tests.
    fn test_projects(show_drafts: bool) -> Arc<Projects> {
        let projects = projects::load(&[
            (
                "full",
                r#"+++
title = "Fish & chips"
date = "2025-12"
role = "Lead Developer"
summary = "With everything."
tags = ["Rust", "C++"]
repo = "https://example.com/repo"
demo = "https://example.com/demo"
+++

Some *Markdown*.
"#,
            ),
            ("bare", "+++\ntitle = \"Bare\"\ndate = \"2025-05\"\n+++\n"),
            (
                "secret",
                "+++\ntitle = \"Secret\"\ndate = \"2026-01\"\ndraft = true\n+++\n\nNot yet.\n",
            ),
        ])
        .unwrap();
        Arc::new(Projects::new(projects, show_drafts))
    }

    /// The state most tests use, with or without the drafts.
    fn test_state(show_drafts: bool) -> AppState {
        AppState {
            blog: test_blog(show_drafts),
            projects: test_projects(show_drafts),
        }
    }

    /// Sends one GET request straight into the router and returns the response.
    ///
    /// `unwrap()` means "I'm sure this is Ok; if not, panic". In app code that
    /// would crash the request, so we avoid it. In a test, a panic simply
    /// fails the test with a message, which is what we want.
    async fn get(config: &Config, path: &str) -> Response {
        get_with_state(config, test_state(false), path).await
    }

    /// The same, with posts and projects of the test's choice.
    async fn get_with_state(config: &Config, state: AppState, path: &str) -> Response {
        let request = Request::get(path).body(Body::empty()).unwrap();
        router(config, state).oneshot(request).await.unwrap()
    }

    /// Reads a whole response body as text.
    async fn body_text(response: Response) -> String {
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    /// A response header as text, or "" if it's missing.
    fn header_value(response: &Response, name: header::HeaderName) -> &str {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    }

    #[tokio::test]
    async fn healthz_says_ok() {
        let response = get(&config_with_content("none"), "/healthz").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(body_text(response).await, "ok");
    }

    #[tokio::test]
    async fn home_page_greets_the_visitor() {
        let response = get(&config_with_content("none"), "/").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(header_value(&response, header::CONTENT_TYPE).starts_with("text/html"));
        let body = body_text(response).await;
        // The second argument is printed if the test fails, to show what we got.
        assert!(
            body.contains("<h1>Hello, I'm Isaac.</h1>"),
            "body was: {body}"
        );
    }

    #[tokio::test]
    async fn home_page_shows_the_email_address() {
        let body = body_text(get(&config_with_content("none"), "/").await).await;
        // Both the link and the visible text, so they can't drift apart.
        assert!(
            body.contains(r#"<a href="mailto:hello@isaacfurqan.win">hello@isaacfurqan.win</a>"#),
            "body was: {body}"
        );
    }

    #[tokio::test]
    async fn unknown_path_gets_the_404_page() {
        let response = get(&config_with_content("none"), "/no-such-page").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(body_text(response).await.contains("Page not found"));
    }

    #[tokio::test]
    async fn stylesheet_is_served_as_css_and_cached_for_a_year() {
        let response = get(&config_with_content("none"), &STYLE_PATH).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            header_value(&response, header::CONTENT_TYPE),
            "text/css; charset=utf-8"
        );
        assert_eq!(
            header_value(&response, header::CACHE_CONTROL),
            STYLE_CACHE_CONTROL
        );
    }

    #[tokio::test]
    async fn pages_link_to_the_current_stylesheet_only() {
        let body = body_text(get(&config_with_content("none"), "/").await).await;
        assert!(
            body.contains(&format!(
                r#"<link rel="stylesheet" href="{}">"#,
                *STYLE_PATH
            )),
            "body was: {body}"
        );
        // The old address, and a made-up fingerprint, don't exist.
        for path in ["/assets/style.css", "/assets/style.0000000000000000.css"] {
            let response = get(&config_with_content("none"), path).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn resume_is_served_as_pdf() {
        let response = get(
            &config_with_content("tests/fixtures/content"),
            "/resume.pdf",
        )
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            header_value(&response, header::CONTENT_TYPE),
            "application/pdf"
        );
        assert_eq!(
            header_value(&response, header::CACHE_CONTROL),
            RESUME_CACHE_CONTROL
        );
    }

    #[tokio::test]
    async fn resume_is_a_page_that_links_to_the_pdf() {
        let response = get(&config_with_content("tests/fixtures/content"), "/resume").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(header_value(&response, header::CONTENT_TYPE).starts_with("text/html"));
        let body = body_text(response).await;
        for part in [
            "<title>Resume | Isaac Furqan</title>",
            "<h1>Test Person</h1>",
            r#"<a href="mailto:test@example.com">test@example.com</a>"#,
            r#"<a href="/resume.pdf" download="isaac-furqan-resume.pdf">"#,
        ] {
            assert!(body.contains(part), "no {part} in: {body}");
        }
    }

    #[tokio::test]
    async fn a_missing_resume_page_is_a_404() {
        let response = get(&config_with_content("none"), "/resume").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(body_text(response).await.contains("Page not found"));
    }

    #[tokio::test]
    async fn an_unreadable_resume_page_is_a_500_that_does_not_say_why() {
        let config = config_with_content("tests/fixtures/broken-resume");
        let response = get(&config, "/resume").await;
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = body_text(response).await;
        assert!(body.contains("Something went wrong"), "body was: {body}");
        // Neither the file's place on the server nor the error.
        for part in ["resume.md", "UTF-8"] {
            assert!(!body.contains(part), "{part} in: {body}");
        }
    }

    #[tokio::test]
    async fn blog_lists_the_posts_but_not_the_drafts() {
        let response = get(&config_with_content("none"), "/blog").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_text(response).await;
        assert!(
            body.contains(r#"<a href="/blog/hello">"#),
            "body was: {body}"
        );
        assert!(body.contains("The first one."), "body was: {body}");
        assert!(!body.contains("Unfinished"), "body was: {body}");
    }

    #[tokio::test]
    async fn a_post_has_its_own_page() {
        let response = get(&config_with_content("none"), "/blog/hello").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(header_value(&response, header::CONTENT_TYPE).starts_with("text/html"));
        let body = body_text(response).await;
        // The title is escaped like all text; the Markdown became HTML.
        assert!(
            body.contains("<h1>Hello &lt;world&gt;</h1>"),
            "body was: {body}"
        );
        assert!(body.contains("<em>Markdown</em>"), "body was: {body}");
        assert!(
            body.contains(r#"<time datetime="2026-12-20">"#),
            "body was: {body}"
        );
    }

    #[tokio::test]
    async fn the_feed_is_served_as_atom() {
        let response = get(&config_with_content("none"), "/blog/feed.xml").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            header_value(&response, header::CONTENT_TYPE),
            "application/atom+xml; charset=utf-8"
        );
        let body = body_text(response).await;
        assert!(body.contains("<entry>"), "body was: {body}");
        // Drafts stay out of the feed too.
        assert!(!body.contains("Unfinished"), "body was: {body}");
    }

    #[tokio::test]
    async fn pages_link_to_the_feed() {
        let body = body_text(get(&config_with_content("none"), "/").await).await;
        assert!(
            body.contains(r#"type="application/atom+xml""#),
            "body was: {body}"
        );
    }

    #[tokio::test]
    async fn unknown_and_draft_posts_get_the_404_page() {
        for path in ["/blog/no-such-post", "/blog/unfinished"] {
            let response = get(&config_with_content("none"), path).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert!(body_text(response).await.contains("Page not found"));
        }
    }

    #[tokio::test]
    async fn drafts_show_when_asked_for_and_are_labelled() {
        let config = config_with_content("none");
        let response = get_with_state(&config, test_state(true), "/blog/unfinished").await;
        assert_eq!(response.status(), StatusCode::OK);
        let body = body_text(response).await;
        assert!(
            body.contains(r#"<span class="draft">Draft</span>"#),
            "body was: {body}"
        );
    }

    #[tokio::test]
    async fn an_empty_blog_says_so() {
        // `..` fills in the other fields from another `AppState`.
        let state = AppState {
            blog: Arc::new(Blog::new(Vec::new(), false)),
            ..test_state(false)
        };
        let response = get_with_state(&config_with_content("none"), state, "/blog").await;
        assert!(body_text(response).await.contains("No posts yet."));
    }

    #[tokio::test]
    async fn projects_are_listed_with_what_they_have() {
        let response = get(&config_with_content("none"), "/projects").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(header_value(&response, header::CONTENT_TYPE).starts_with("text/html"));
        let body = body_text(response).await;
        // Split where the second project starts: newest first, so "full" is
        // before it and "bare" after.
        let (full, bare) = body.split_once(r#"<li id="bare">"#).unwrap();
        for part in [
            r#"<li id="full">"#,
            r#"<time datetime="2025-12">Dec 2025</time>"#,
            "Lead Developer",
            r#"<a href="/projects/full">Fish &amp; chips</a>"#,
            "With everything.",
            "<li>Rust</li><li>C++</li>",
            r#"<a href="https://example.com/repo">Source</a>"#,
            r#"<a href="https://example.com/demo">Demo</a>"#,
        ] {
            assert!(full.contains(part), "no {part} in: {full}");
        }
        // Nothing left behind for what a project doesn't have, and no link
        // to a page that doesn't exist.
        assert!(bare.contains("May 2025"), "body was: {bare}");
        assert!(bare.contains("<h2>Bare</h2>"), "body was: {bare}");
        for part in ["<ul", ">Source</a>", ">Demo</a>"] {
            assert!(!bare.contains(part), "{part} in: {bare}");
        }
        assert!(!body.contains("Secret"), "body was: {body}");
    }

    #[tokio::test]
    async fn a_project_with_a_text_has_its_own_page() {
        let response = get(&config_with_content("none"), "/projects/full").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(header_value(&response, header::CONTENT_TYPE).starts_with("text/html"));
        let body = body_text(response).await;
        for part in [
            "<title>Fish &amp; chips | Isaac Furqan</title>",
            "<h1>Fish &amp; chips</h1>",
            "Lead Developer",
            r#"<a href="https://example.com/repo">Source</a>"#,
            "<em>Markdown</em>",
            r#"<a href="/projects">All projects</a>"#,
        ] {
            assert!(body.contains(part), "no {part} in: {body}");
        }
    }

    #[tokio::test]
    async fn unknown_draft_and_textless_projects_get_the_404_page() {
        for path in [
            "/projects/no-such-project",
            "/projects/secret",
            "/projects/bare",
        ] {
            let response = get(&config_with_content("none"), path).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            assert!(body_text(response).await.contains("Page not found"));
        }
    }

    #[tokio::test]
    async fn draft_projects_show_when_asked_for_and_are_labelled() {
        let config = config_with_content("none");
        let response = get_with_state(&config, test_state(true), "/projects").await;
        let body = body_text(response).await;
        assert!(body.contains("Secret"), "body was: {body}");
        assert!(
            body.contains(r#"<span class="draft">Draft</span>"#),
            "body was: {body}"
        );
    }

    #[tokio::test]
    async fn an_empty_project_list_says_so() {
        let state = AppState {
            projects: Arc::new(Projects::new(Vec::new(), false)),
            ..test_state(false)
        };
        let response = get_with_state(&config_with_content("none"), state, "/projects").await;
        assert!(body_text(response).await.contains("No projects yet."));
    }

    #[tokio::test]
    async fn every_page_links_to_the_projects_and_the_resume() {
        for path in ["/", "/blog", "/no-such-page"] {
            let body = body_text(get(&config_with_content("none"), path).await).await;
            for link in [
                r#"<a href="/projects">Projects</a>"#,
                r#"<a href="/resume">Resume</a>"#,
            ] {
                assert!(body.contains(link), "{path}, no {link} in: {body}");
            }
        }
    }

    #[tokio::test]
    async fn missing_resume_is_a_404_that_is_not_cached() {
        let response = get(&config_with_content("none"), "/resume.pdf").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(header_value(&response, header::CACHE_CONTROL), "");
    }
}
