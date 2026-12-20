//! End-to-end tests: they start the real `portfolio` program, the same way the
//! server runs it, and talk to it over the network.
//!
//! Files in `tests/` are *integration tests*. Cargo compiles each one as its
//! own program, separate from the app, so it can only use the app from the
//! outside, like a visitor would.
//!
//! Logging is tested here rather than inside the app on purpose. `tracing`
//! remembers, for each place that logs, whether anyone is listening. A test
//! that sets up a logger for its own thread can lose that race against a test
//! running in parallel, which caches "nobody listens" for both. A separate
//! process has its own memory, so the race can't happen.

use std::{
    io::{BufRead, BufReader, Lines, Read, Write},
    net::TcpStream,
    process::{Child, ChildStdout, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The app, running as a separate process.
struct Server {
    process: Child,
    /// What the app prints on stdout (its log), one line at a time.
    log: Lines<BufReader<ChildStdout>>,
    /// The address it listens on, such as `127.0.0.1:41234`.
    addr: String,
    /// The first line it logged, the one that says where it listens.
    first_line: String,
}

impl Server {
    /// Starts the app on a free port and waits until it's listening.
    fn start() -> Server {
        // Cargo builds the app before running these tests, and tells us where
        // the binary is through this compile-time variable.
        let mut process = Command::new(env!("CARGO_BIN_EXE_portfolio"))
            // Port 0 asks the system for any free port, so tests never clash
            // with each other or with a `cargo run` that's already running.
            .env("PORTFOLIO_ADDR", "127.0.0.1:0")
            .env(
                "PORTFOLIO_CONTENT_DIR",
                concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/content"),
            )
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(process.stdout.take().unwrap()).lines();

        // The first line says where it listens:
        // " INFO portfolio 0.1.0 listening on http://127.0.0.1:41234, content from ..."
        let first_line = log.next().unwrap().unwrap();
        let addr = first_line
            .split("http://")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .unwrap()
            .to_string();
        Server {
            process,
            log,
            addr,
            first_line,
        }
    }

    /// Sends `GET path` and returns the raw response: status line, headers, body.
    fn get(&self, path: &str) -> String {
        let mut stream = TcpStream::connect(&self.addr).unwrap();
        // HTTP/1.1 is plain text. "Connection: close" asks the server to hang
        // up after answering, so reading "to the end" finishes.
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    }

    /// Kills the app and returns everything it logged after the first line.
    ///
    /// Reading the log only once the app is gone means a missing line fails
    /// the test, instead of the test waiting forever for a line that never comes.
    fn stop(&mut self) -> String {
        let _ = self.process.kill();
        let _ = self.process.wait();
        self.rest_of_log()
    }

    /// Asks the app to stop the way systemd does, with SIGTERM, and waits for
    /// it to exit. Returns its exit status and everything it logged.
    fn stop_like_systemd(&mut self) -> (ExitStatus, String) {
        // The standard library can only kill a process outright (SIGKILL).
        // The `kill` command can send any signal.
        let sent = Command::new("kill")
            .args(["-TERM", &self.process.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        let status = self.wait_at_most(Duration::from_secs(10));
        (status, self.rest_of_log())
    }

    /// Waits for the app to exit. Fails the test if that takes longer than
    /// `limit`, instead of waiting forever.
    fn wait_at_most(&mut self, limit: Duration) -> ExitStatus {
        let deadline = Instant::now() + limit;
        loop {
            // `try_wait` checks without blocking: `Some(status)` once it exited.
            if let Some(status) = self.process.try_wait().unwrap() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the app didn't stop within {limit:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The lines the app logged that haven't been read yet. Call it only once
    /// the app has exited, or it waits for more.
    fn rest_of_log(&mut self) -> String {
        // `by_ref` borrows the line reader instead of using it up.
        let lines: Vec<String> = self.log.by_ref().map(|line| line.unwrap()).collect();
        lines.join("\n")
    }
}

// `Drop` runs automatically when a value goes away: here, at the end of each
// test, even one that fails halfway. Without it, a failed test would leave the
// app running in the background.
impl Drop for Server {
    fn drop(&mut self) {
        // `let _ =` ignores the result: the process may have stopped already.
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn startup_line_names_the_version() {
    let server = Server::start();
    // Cargo sets CARGO_PKG_VERSION for the tests too, from the same Cargo.toml.
    let expected = concat!("portfolio ", env!("CARGO_PKG_VERSION"), " listening on");
    assert!(
        server.first_line.contains(expected),
        "first line was: {}",
        server.first_line
    );
}

#[test]
fn each_request_is_logged() {
    let mut server = Server::start();
    let response = server.get("/healthz");
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "response was: {response}"
    );

    let log = server.stop();
    assert!(log.contains("method=GET uri=/healthz"), "log was: {log}");
    assert!(log.contains("status=200"), "log was: {log}");
}

#[test]
fn sigterm_stops_the_app_cleanly() {
    let mut server = Server::start();
    let response = server.get("/healthz");
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "response was: {response}"
    );

    let (status, log) = server.stop_like_systemd();
    // Exit status 0. A process killed by a signal has no exit code at all,
    // so `success()` would be false.
    assert!(status.success(), "exit status: {status}, log: {log}");
    assert!(log.contains("SIGTERM received"), "log was: {log}");
    assert!(log.ends_with("stopped"), "log was: {log}");
}

/// The Cache-Control header of a raw HTTP response, or "" if it has none.
///
/// The headers end at the first empty line (`\r\n\r\n`); the body follows, so
/// we only search the part before it.
fn cache_control(response: &str) -> &str {
    let headers = response.split("\r\n\r\n").next().unwrap_or("");
    headers
        .lines()
        .find_map(|line| line.strip_prefix("cache-control: "))
        .unwrap_or("")
}

/// The stylesheet's address, read from a page the way a browser finds it:
/// the `href` of `<link rel="stylesheet" href="...">`. Its name has a
/// fingerprint that changes with the file, so it can't be written down here.
fn stylesheet_path(page: &str) -> String {
    page.split(r#"<link rel="stylesheet" href=""#)
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap()
        .to_string()
}

#[test]
fn only_html_asks_cloudflare_to_leave_it_unchanged() {
    let server = Server::start();
    // The home page and the 404 page are HTML.
    for path in ["/", "/no-such-page"] {
        let response = server.get(path);
        assert_eq!(
            cache_control(&response),
            "no-transform",
            "response was: {response}"
        );
    }
    // Everything else keeps exactly the caching its route chose.
    let stylesheet = stylesheet_path(&server.get("/"));
    assert_eq!(
        cache_control(&server.get(&stylesheet)),
        "public, max-age=31536000, immutable"
    );
    assert_eq!(
        cache_control(&server.get("/resume.pdf")),
        "public, max-age=300"
    );
    assert_eq!(cache_control(&server.get("/healthz")), "");
}
