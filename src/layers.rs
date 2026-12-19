//! Middleware: code that runs around *every* request, before and after the
//! route's handler.
//!
//! In tower (the library axum is built on), a middleware is called a *layer*.
//! A layer wraps a *service* (anything that turns a request into a response)
//! and gives back a new service that does a bit more. Layers wrapped around
//! layers make an onion: the request passes through each one on the way in,
//! and the response passes back through each one on the way out.

use axum::Router;
use tower::ServiceBuilder;
use tower_http::trace::{DefaultMakeSpan, DefaultOnResponse, TraceLayer};
use tracing::Level;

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
            ),
    )
}
