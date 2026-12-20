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
    http::{Extensions, HeaderMap, HeaderName, HeaderValue, StatusCode, Version, header},
    middleware,
    response::Response,
};
use tower::ServiceBuilder;
use tower_http::{
    compression::{
        CompressionLayer,
        predicate::{Predicate, SizeAbove},
    },
    limit::RequestBodyLimitLayer,
    timeout::TimeoutLayer,
    trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer},
};
use tracing::Level;

use crate::rate_limit::{self, RateLimiter};

/// The longest a request may take before the visitor gets an error.
///
/// Our pages answer in well under a millisecond, so this only trips when
/// something is stuck (say, a hung disk read). Then the visitor gets a clear
/// error instead of waiting forever, and the server stops spending memory and
/// a connection on a request that won't finish.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The biggest request body (data a visitor sends, such as a form) we accept:
/// 16 KiB.
///
/// No page accepts a body yet, so this is only a guard: nobody can make the
/// server read megabytes it will throw away. When a form arrives, its route
/// can allow more.
const MAX_REQUEST_BODY_BYTES: usize = 16 * 1024;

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

/// The Permissions-Policy: which of the browser's powerful features a page
/// may use. `camera=()` is an empty list of sites allowed to use the camera:
/// not even this one, nor any frame inside it. The site uses none of these,
/// so if a script were ever slipped in, it couldn't use them either.
///
/// Only names that Chrome knows: an unknown name makes it print a warning
/// in the console. `browsing-topics` opts out of Chrome's interest-based
/// advertising (the Topics API).
const PERMISSIONS_POLICY: &str = "camera=(), microphone=(), geolocation=(), \
     payment=(), usb=(), browsing-topics=()";

/// The http crate has no ready-made name for this header, so we make one.
/// `from_static` is a `const fn`, run by the compiler: a name that isn't
/// valid (header names here must be lowercase) is a build error.
const PERMISSIONS_POLICY_HEADER: HeaderName = HeaderName::from_static("permissions-policy");

/// The Cache-Control directive that asks everything between us and the visitor
/// (here, Cloudflare) to pass a response on exactly as we sent it. It's part of
/// the HTTP standard: RFC 9111, section 5.2.2.6.
const NO_TRANSFORM: &str = "no-transform";

/// The kinds of response worth compressing: our text formats.
///
/// Not the resume: a PDF is compressed inside already, and PDF viewers ask
/// for byte ranges of the file, which only make sense uncompressed.
const COMPRESSIBLE_TYPES: [&str; 3] = ["text/html", "text/css", "application/atom+xml"];

/// Below this many bytes, compressing saves too little to be worth the work
/// (gzip adds about 20 bytes of its own).
const MIN_COMPRESS_BYTES: u64 = 256;

/// Wraps the router in our middleware.
///
/// `ServiceBuilder` lists the layers from the outside in: the first one sees
/// the request first and the response last.
pub fn wrap(router: Router, limiter: RateLimiter) -> Router {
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
            // Asks Cloudflare not to add its own scripts to our HTML pages.
            .layer(middleware::map_response(no_transform_for_html))
            // Gzips text responses for browsers that say they accept it
            // (`Accept-Encoding: gzip`). Cloudflare used to do this for us,
            // but `no-transform` (above) stops it, so the app does it now.
            // Responses that vary this way get `Vary: accept-encoding`, so
            // caches keep the two versions apart.
            //
            // `and` combines two tests: big enough, and one of our types.
            //
            // A known attack on compression, BREACH, needs a secret (such as a
            // login token) inside a page an attacker can make the browser load
            // many times. Our pages hold no secrets. Revisit if forms or
            // logins ever arrive.
            .layer(
                CompressionLayer::new()
                    .compress_when(SizeAbove::new(MIN_COMPRESS_BYTES).and(is_compressible_type)),
            )
            // Answers "429 Too Many Requests" to a visitor who sends requests
            // too fast (see rate_limit.rs). Early, so a flood costs little work.
            .layer(middleware::from_fn_with_state(limiter, rate_limit::limit))
            // Gives up on a request after REQUEST_TIMEOUT and answers
            // "503 Service Unavailable": the server, not the visitor, was too slow.
            // Inside the headers layer, so that error page gets the headers too.
            .layer(TimeoutLayer::with_status_code(
                StatusCode::SERVICE_UNAVAILABLE,
                REQUEST_TIMEOUT,
            ))
            // Refuses bodies over MAX_REQUEST_BODY_BYTES with "413 Content Too
            // Large". A request that announces a bigger size (its Content-Length
            // header) is refused before anything is read. One that doesn't
            // announce it is cut off once it passes the limit.
            .layer(RequestBodyLimitLayer::new(MAX_REQUEST_BODY_BYTES)),
    )
}

/// Adds the browser security headers to a response.
///
/// `<B>` makes the function *generic*: it works for a response with any body
/// type `B`. We only touch the headers, so the body's type doesn't matter, and
/// the body-limit layer below wraps bodies in a type of its own.
///
/// `mut response`: we own the response and are allowed to change it.
/// `headers_mut()` lends us the headers *mutably* (`&mut`): we can change them,
/// and while we hold that loan nothing else can touch them. `insert` replaces a
/// header that's already there, so a page can't send a weaker value by accident.
///
/// Strict-Transport-Security (HSTS, "only ever use HTTPS here") is missing on
/// purpose: Cloudflare's HTTPS edge sends it, because this app only speaks
/// plain HTTP to the tunnel.
async fn security_headers<B>(mut response: Response<B>) -> Response<B> {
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
    headers.insert(
        PERMISSIONS_POLICY_HEADER,
        HeaderValue::from_static(PERMISSIONS_POLICY),
    );
    response
}

/// Whether a response is one of the COMPRESSIBLE_TYPES, judged by its
/// Content-Type.
///
/// tower-http accepts any function with exactly these four parameters as a
/// "predicate" (a yes/no test). We only need the headers; a leading `_`
/// tells the compiler the others are unused on purpose.
fn is_compressible_type(
    _status: StatusCode,
    _version: Version,
    headers: &HeaderMap,
    _extensions: &Extensions,
) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|content_type| {
            COMPRESSIBLE_TYPES
                .iter()
                .any(|compressible| content_type.starts_with(compressible))
        })
}

/// Asks Cloudflare to deliver our HTML pages exactly as the app wrote them.
///
/// Cloudflare can edit HTML on its way to the visitor, and by default it adds
/// two `<script>` tags before `</body>`: a bot check and a visitor counter.
/// Our Content-Security-Policy blocks both (one is inline, the other comes
/// from another site), so all they do is fill the browser's console with
/// errors. `Cache-Control: no-transform` is the standard way to say "don't
/// change this", and Cloudflare adds neither script when it sees it.
///
/// Only HTML gets it. Cloudflare adds scripts to HTML only, and no-transform
/// also stops Cloudflare from compressing a response, which the stylesheet
/// should keep.
async fn no_transform_for_html<B>(mut response: Response<B>) -> Response<B> {
    // `get` gives an `Option`: `Some(value)`, or `None` if there's no such
    // header. `and_then` goes on only with a `Some`. `to_str` fails if the
    // value isn't plain text, and `.ok()` turns that failure into `None` too.
    // `is_some_and` asks a yes/no question about what's inside, and says no
    // for `None`. Maud's pages say "text/html; charset=utf-8".
    let is_html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|content_type| content_type.starts_with("text/html"));
    if is_html {
        add_no_transform(response.headers_mut());
    }
    response
}

/// Adds `no-transform` to the Cache-Control header and keeps whatever is
/// already there, so a page that chooses its own caching keeps it.
fn add_no_transform(headers: &mut HeaderMap) {
    // We build the new value as an owned `String` first. While we're still
    // reading the old value we hold a shared borrow of `headers`, and Rust
    // won't let us change them until that borrow ends.
    let new_value = match headers.get(header::CACHE_CONTROL) {
        // No Cache-Control yet (true of every page today): no-transform alone.
        // It says nothing about caching, so nothing caches the page that
        // didn't before.
        None => NO_TRANSFORM.to_string(),
        Some(value) => {
            // `let ... else`: if `to_str` fails (the value isn't plain text,
            // which we never send), leave the header alone rather than guess.
            let Ok(text) = value.to_str() else {
                return;
            };
            // Directives are separated by commas, may have spaces around
            // them, and ignore case. `split` cuts the text into pieces, and
            // `any` runs the closure (the `|directive| ...` part) on each
            // piece until one says yes.
            let already_there = text
                .split(',')
                .any(|directive| directive.trim().eq_ignore_ascii_case(NO_TRANSFORM));
            if already_there {
                return;
            }
            // "public, max-age=60" becomes "public, max-age=60, no-transform".
            format!("{text}, {NO_TRANSFORM}")
        }
    };
    // `from_str` checks that the text is a valid header value. Ours always is
    // (a valid value plus ", no-transform"), so `if let` only skips a case
    // that can't happen, without crashing a request over it.
    if let Ok(value) = HeaderValue::from_str(&new_value) {
        headers.insert(header::CACHE_CONTROL, value);
    }
}

#[cfg(test)]
mod tests {
    // Logging is tested in tests/server.rs, against the real program: see the
    // comment there for why an in-process logging test would be flaky.
    use axum::{
        body::{Body, Bytes, to_bytes},
        http::Request,
        response::Html,
        routing::{get, post},
    };
    use tower::ServiceExt;

    use super::*;

    /// A router with made-up routes that exercise each layer, wrapped in our layers.
    fn test_app() -> Router {
        let routes = Router::new()
            .route("/hello", get(|| async { "hi" }))
            // An HTML page, like the ones Maud makes.
            .route("/page", get(|| async { Html("<p>hi</p>") }))
            // The same, but long enough to be worth compressing.
            .route("/long-page", get(|| async { Html(long_text()) }))
            // A long PDF, which must never be compressed.
            .route(
                "/long.pdf",
                get(|| async { ([(header::CONTENT_TYPE, "application/pdf")], long_text()) }),
            )
            // A handler that takes a minute, far longer than REQUEST_TIMEOUT.
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    "too late"
                }),
            )
            // Accepts any body and answers with its size in bytes.
            .route(
                "/upload",
                post(|body: Bytes| async move { body.len().to_string() }),
            );
        wrap(routes, RateLimiter::default())
    }

    /// 2,000 bytes of text that compresses well.
    fn long_text() -> String {
        "<p>Hello, compression.</p>".repeat(80)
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
            assert_eq!(headers[PERMISSIONS_POLICY_HEADER], PERMISSIONS_POLICY);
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

    /// A POST to /upload with `size` bytes of body. With `announce_size`, the
    /// request says its size up front in a Content-Length header, as browsers do.
    async fn upload(size: usize, announce_size: bool) -> Response {
        let mut request = Request::post("/upload");
        if announce_size {
            request = request.header(header::CONTENT_LENGTH, size);
        }
        // `vec![b'x'; size]` is `size` bytes, each the letter x.
        send(request.body(Body::from(vec![b'x'; size])).unwrap()).await
    }

    #[tokio::test]
    async fn a_body_up_to_the_limit_is_accepted() {
        let response = upload(MAX_REQUEST_BODY_BYTES, true).await;
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn a_body_over_the_limit_gets_a_413() {
        // Whether or not the request announces its size.
        for announce_size in [true, false] {
            let response = upload(MAX_REQUEST_BODY_BYTES + 1, announce_size).await;
            assert_eq!(
                response.status(),
                StatusCode::PAYLOAD_TOO_LARGE,
                "announce_size: {announce_size}"
            );
            assert_eq!(
                response.headers()[header::X_CONTENT_TYPE_OPTIONS],
                "nosniff"
            );
        }
    }

    #[tokio::test]
    async fn too_many_requests_get_a_429() {
        // One app for all the requests, so they share one rate limiter.
        // (`send` builds a fresh app, with a fresh limiter, every time.)
        let app = test_app();
        let hello = || Request::get("/hello").body(Body::empty()).unwrap();
        for _ in 0..rate_limit::BURST {
            let response = app.clone().oneshot(hello()).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }

        let response = app.oneshot(hello()).await.unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()[header::RETRY_AFTER], "1");
        assert_eq!(
            response.headers()[header::X_CONTENT_TYPE_OPTIONS],
            "nosniff"
        );
    }

    #[tokio::test]
    async fn only_html_responses_get_no_transform() {
        let page = get_path("/page").await;
        assert_eq!(page.headers()[header::CACHE_CONTROL], NO_TRANSFORM);

        // "hi" is plain text. Cloudflare doesn't add scripts to that, so
        // there's nothing to ask for.
        let text = get_path("/hello").await;
        assert!(text.headers().get(header::CACHE_CONTROL).is_none());
    }

    /// A GET request that says the client accepts gzip, as browsers do.
    async fn get_accepting_gzip(path: &str) -> Response {
        let request = Request::get(path)
            .header(header::ACCEPT_ENCODING, "gzip")
            .body(Body::empty())
            .unwrap();
        send(request).await
    }

    /// A response header as text, or "" if it's missing.
    fn header_text(response: &Response, name: header::HeaderName) -> &str {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    }

    #[tokio::test]
    async fn long_html_is_gzipped_for_clients_that_accept_it() {
        let response = get_accepting_gzip("/long-page").await;
        assert_eq!(header_text(&response, header::CONTENT_ENCODING), "gzip");
        assert_eq!(header_text(&response, header::VARY), "accept-encoding");
        // Still asks Cloudflare to leave it alone.
        assert_eq!(header_text(&response, header::CACHE_CONTROL), NO_TRANSFORM);

        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        // Every gzip stream starts with these two bytes (its "magic number").
        assert_eq!(&body[..2], &[0x1f, 0x8b]);
        assert!(body.len() < long_text().len() / 4, "{} bytes", body.len());
    }

    #[tokio::test]
    async fn nothing_is_compressed_for_clients_that_dont_ask() {
        let response = get_path("/long-page").await;
        assert_eq!(header_text(&response, header::CONTENT_ENCODING), "");
    }

    #[tokio::test]
    async fn pdfs_and_short_responses_are_not_compressed() {
        for path in ["/long.pdf", "/page"] {
            let response = get_accepting_gzip(path).await;
            assert_eq!(response.status(), StatusCode::OK, "{path}");
            assert_eq!(
                header_text(&response, header::CONTENT_ENCODING),
                "",
                "{path}"
            );
        }
    }

    /// Runs `add_no_transform` on headers that hold `cache_control` (or no
    /// Cache-Control at all, for `None`) and returns the Cache-Control after.
    fn after_adding_no_transform(cache_control: Option<&'static str>) -> String {
        let mut headers = HeaderMap::new();
        if let Some(value) = cache_control {
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
        }
        add_no_transform(&mut headers);
        headers[header::CACHE_CONTROL].to_str().unwrap().to_string()
    }

    #[test]
    fn no_transform_is_added_to_the_cache_control_already_there() {
        assert_eq!(after_adding_no_transform(None), "no-transform");
        assert_eq!(
            after_adding_no_transform(Some("public, max-age=60")),
            "public, max-age=60, no-transform"
        );
        // Already there, in any case and spacing: left alone, not doubled.
        assert_eq!(
            after_adding_no_transform(Some("max-age=60,No-Transform")),
            "max-age=60,No-Transform"
        );
    }
}
