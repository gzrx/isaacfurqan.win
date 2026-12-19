//! Middleware: code that runs around *every* request, before and after the
//! route's handler.
//!
//! In tower (the library axum is built on), a middleware is called a *layer*.
//! A layer wraps a *service* (anything that turns a request into a response)
//! and gives back a new service that does a bit more. Layers wrapped around
//! layers make an onion: the request passes through each one on the way in,
//! and the response passes back through each one on the way out.

use std::time::Duration;

use axum::{
    Router,
    http::{HeaderValue, StatusCode, header},
    middleware,
    response::Response,
};
use tower::ServiceBuilder;
use tower_http::{
    timeout::TimeoutLayer,
    trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer},
};
use tracing::Level;

/// The longest a request may take before the visitor gets an error.
///
/// Our pages answer in well under a millisecond, so this only trips when
/// something is stuck (say, a hung disk read). Then the visitor gets a clear
/// error instead of waiting forever, and the server stops spending memory and
/// a connection on a request that won't finish.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The Content-Security-Policy: where a page may load things from. If someone
/// ever slips a `<script>` into a page, the browser refuses to run it.
/// - `default-src 'self'`: scripts, styles, images, fonts only from this site,
///   and no inline `<script>` or `style="..."` at all.
/// - `base-uri 'none'`: no `<base>` tag can redirect the page's relative links.
/// - `form-action 'self'`: forms can only be sent to this site.
/// - `frame-ancestors 'none'`: no other site may show ours inside a frame.
///   That blocks "clickjacking", where a hidden frame tricks visitors into clicks.
/// - `object-src 'none'`: no plugins (`<object>`, `<embed>`).
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; base-uri 'none'; \
     form-action 'self'; frame-ancestors 'none'; object-src 'none'";

/// Wraps the router in our middleware.
///
/// `ServiceBuilder` lists the layers from the outside in: the first one sees
/// the request first and the response last.
pub fn wrap(router: Router) -> Router {
    router.layer(
        ServiceBuilder::new()
            // Logs one line per request once its response is ready: method,
            // path, status and how long it took. Outermost, so it also logs
            // requests that a later layer turns away.
            .layer(
                TraceLayer::new_for_http()
                    // tower-http logs at DEBUG by default, below our INFO cut-off
                    // (see logging.rs). Raise both the request's context (the
                    // "span": method, path) and the "finished" line to INFO.
                    .make_span_with(DefaultMakeSpan::new().level(Level::INFO))
                    .on_response(DefaultOnResponse::new().level(Level::INFO)),
            )
            // Adds the security headers to every response, error pages included.
            .layer(middleware::map_response(security_headers))
            // Gives up on a request after REQUEST_TIMEOUT and answers
            // "503 Service Unavailable": the server, not the visitor, was too slow.
            // Inside the headers layer, so that error page gets the headers too.
            .layer(TimeoutLayer::with_status_code(
                StatusCode::SERVICE_UNAVAILABLE,
                REQUEST_TIMEOUT,
            )),
    )
}

/// Adds the browser security headers to a response.
///
/// `mut response`: we own the response and are allowed to change it.
/// `headers_mut()` lends us the headers *mutably* (`&mut`): we can change them,
/// and while we hold that loan nothing else can touch them. `insert` replaces a
/// header that's already there, so a page can't send a weaker value by accident.
///
/// Strict-Transport-Security (HSTS, "only ever use HTTPS here") is missing on
/// purpose: Cloudflare's HTTPS edge sends it, because this app only speaks
/// plain HTTP to the tunnel.
async fn security_headers(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    // Browsers must trust our Content-Type and never guess ("sniff") one. Stops
    // a file we serve as text from being run as a script.
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // A visitor who follows a link to another site tells that site only
    // "came from https://isaacfurqan.win", never which page.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    // The older header that forbids framing, for browsers too old to know
    // `frame-ancestors`.
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    response
}

#[cfg(test)]
mod tests {
    // Logging is tested in tests/server.rs, against the real program: see the
    // comment there for why an in-process logging test would be flaky.
    use axum::{body::Body, http::Request, routing::get};
    use tower::ServiceExt;

    use super::*;

    /// A router with made-up routes that exercise each layer, wrapped in our layers.
    fn test_app() -> Router {
        let routes = Router::new()
            .route("/hello", get(|| async { "hi" }))
            // A handler that takes a minute, far longer than REQUEST_TIMEOUT.
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    "too late"
                }),
            );
        wrap(routes)
    }

    /// Sends one request through the layers and returns the response.
    async fn send(request: Request<Body>) -> Response {
        test_app().oneshot(request).await.unwrap()
    }

    /// Sends one GET request.
    async fn get_path(path: &str) -> Response {
        send(Request::get(path).body(Body::empty()).unwrap()).await
    }

    #[tokio::test]
    async fn every_response_has_the_security_headers() {
        // A page that exists and one that doesn't: error pages need them too.
        for (path, status) in [("/hello", StatusCode::OK), ("/nope", StatusCode::NOT_FOUND)] {
            let response = get_path(path).await;
            assert_eq!(response.status(), status);
            let headers = response.headers();
            assert_eq!(
                headers[header::CONTENT_SECURITY_POLICY],
                CONTENT_SECURITY_POLICY
            );
            assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(
                headers[header::REFERRER_POLICY],
                "strict-origin-when-cross-origin"
            );
            assert_eq!(headers[header::X_FRAME_OPTIONS], "DENY");
        }
    }

    // `start_paused` stops Tokio's clock. Whenever every task is waiting on
    // a timer, Tokio jumps straight to the next one, so the 10-second timeout
    // fires at once and the test doesn't actually wait.
    #[tokio::test(start_paused = true)]
    async fn a_request_that_takes_too_long_gets_a_503() {
        let response = get_path("/slow").await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        // The timeout's error page went through the headers layer too.
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
    }
}
