//! Which URL runs which code.

use axum::{
    Router,
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, get_service},
};
use maud::Html;
use tower_http::services::ServeFile;

use crate::{config::Config, pages};

/// The stylesheet, copied into the binary at compile time by `include_str!`.
///
/// Code-like assets ship *inside* the program: a release is one file, and the
/// CSS can never be out of step with the HTML that uses it.
const STYLE_CSS: &str = include_str!("../assets/style.css");

/// How long browsers and Cloudflare may reuse the resume without asking again.
///
/// Five minutes: a new resume replaces the file without a release, and should
/// be live within minutes, with no cache to empty by hand. It's still long
/// enough for Cloudflare to answer most requests itself.
const RESUME_CACHE_CONTROL: &str = "public, max-age=300";

/// Builds the router: the table of paths and the handler for each.
///
/// `config: &Config` borrows the settings: the router only needs to read
/// them once, while it's being built.
pub fn router(config: &Config) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/healthz", get(healthz))
        .route("/assets/style.css", get(stylesheet))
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
}

/// `GET /`: Maud's `Html` becomes a `200 OK` HTML response.
async fn home() -> Html {
    pages::home()
}

/// `GET /healthz`: "is the app up?", for the deploy script and monitoring.
async fn healthz() -> &'static str {
    "ok"
}

/// `GET /assets/style.css`.
///
/// Returns a *tuple*: axum builds the response from its parts, here
/// (headers, body). `impl IntoResponse` says "some type axum can turn into a
/// response" without spelling out which one.
async fn stylesheet() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            // Browsers and Cloudflare may reuse it for an hour without asking again.
            (header::CACHE_CONTROL, "public, max-age=3600"),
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

/// Fallback for unknown paths: (status code, body) gives a `404` with our page.
async fn not_found() -> (StatusCode, Html) {
    (StatusCode::NOT_FOUND, pages::not_found())
}

// Tests live next to the code they test. `#[cfg(test)]` means this module is
// compiled only for `cargo test`, never into the real website.
#[cfg(test)]
mod tests {
    use std::path::Path;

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

    /// Settings whose content folder is `dir`, relative to the repo root.
    fn config_with_content(dir: &str) -> Config {
        Config {
            addr: "127.0.0.1:0".parse().unwrap(),
            // `env!` is filled in at compile time with the repo's folder.
            content_dir: Path::new(env!("CARGO_MANIFEST_DIR")).join(dir),
        }
    }

    /// Sends one GET request straight into the router and returns the response.
    ///
    /// `unwrap()` means "I'm sure this is Ok; if not, panic". In app code that
    /// would crash the request, so we avoid it. In a test, a panic simply
    /// fails the test with a message, which is what we want.
    async fn get(config: &Config, path: &str) -> Response {
        let request = Request::get(path).body(Body::empty()).unwrap();
        router(config).oneshot(request).await.unwrap()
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
    async fn unknown_path_gets_the_404_page() {
        let response = get(&config_with_content("none"), "/no-such-page").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert!(body_text(response).await.contains("Page not found"));
    }

    #[tokio::test]
    async fn stylesheet_is_served_as_css() {
        let response = get(&config_with_content("none"), "/assets/style.css").await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            header_value(&response, header::CONTENT_TYPE),
            "text/css; charset=utf-8"
        );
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
    async fn missing_resume_is_a_404_that_is_not_cached() {
        let response = get(&config_with_content("none"), "/resume.pdf").await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(header_value(&response, header::CACHE_CONTROL), "");
    }
}
