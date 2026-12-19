//! Which URL runs which code.

use axum::{
    Router,
    http::{StatusCode, header},
    response::IntoResponse,
    routing::get,
};
use maud::Html;

use crate::pages;

/// The stylesheet, copied into the binary at compile time by `include_str!`.
///
/// Code-like assets ship *inside* the program: a release is one file, and the
/// CSS can never be out of step with the HTML that uses it.
const STYLE_CSS: &str = include_str!("../assets/style.css");

/// Builds the router: the table of paths and the handler for each.
pub fn router() -> Router {
    Router::new()
        .route("/", get(home))
        .route("/healthz", get(healthz))
        .route("/assets/style.css", get(stylesheet))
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
