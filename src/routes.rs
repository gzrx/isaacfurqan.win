//! Which URL runs which code.

use axum::{
    Router,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use maud::Html;
use tower_http::services::ServeFile;

use crate::{config::Config, pages};

/// The stylesheet, copied into the binary at compile time by `include_str!`.
///
/// Code-like assets ship *inside* the program: a release is one file, and the
/// CSS can never be out of step with the HTML that uses it.
const STYLE_CSS: &str = include_str!("../assets/style.css");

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
        .route_service(
            "/resume.pdf",
            ServeFile::new(config.content_dir.join("resume.pdf")),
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

/// Fallback for unknown paths: (status code, body) gives a `404` with our page.
async fn not_found() -> (StatusCode, Html) {
    (StatusCode::NOT_FOUND, pages::not_found())
}
