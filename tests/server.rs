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
    env, fs,
    io::{BufRead, BufReader, Lines, Read, Write},
    net::TcpStream,
    process::{self, Child, ChildStdout, Command, ExitStatus, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

/// The content folder the tests use: a test resume, test posts and test projects.
const FIXTURE_CONTENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/content");

/// Waits for a process to exit. If it takes longer than `limit`, kills it and
/// fails the test, instead of waiting forever. Killing it first matters: a
/// process left running would keep `cargo test`'s output open, and the test
/// run would hang.
fn wait_at_most(process: &mut Child, limit: Duration) -> ExitStatus {
    let deadline = Instant::now() + limit;
    loop {
        // `try_wait` checks without blocking: `Some(status)` once it exited.
        if let Some(status) = process.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = process.kill();
            panic!("the app didn't stop within {limit:?}");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Runs the app with these arguments and settings, and expects it to exit by
/// itself within 10 s. Returns its exit status and everything it printed.
fn run_to_exit(args: &[&str], settings: &[(&str, &str)]) -> Output {
    let mut process = Command::new(env!("CARGO_BIN_EXE_portfolio"))
        .args(args)
        .env("PORTFOLIO_ADDR", "127.0.0.1:0")
        .envs(settings.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    wait_at_most(&mut process, Duration::from_secs(10));
    // The app has exited: this collects what's left in its output pipes.
    process.wait_with_output().unwrap()
}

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
        Server::start_with(&[])
    }

    /// The same, with extra settings (environment variables).
    fn start_with(settings: &[(&str, &str)]) -> Server {
        // Cargo builds the app before running these tests, and tells us where
        // the binary is through this compile-time variable.
        let mut process = Command::new(env!("CARGO_BIN_EXE_portfolio"))
            // Port 0 asks the system for any free port, so tests never clash
            // with each other or with a `cargo run` that's already running.
            .env("PORTFOLIO_ADDR", "127.0.0.1:0")
            .env("PORTFOLIO_CONTENT_DIR", FIXTURE_CONTENT)
            // `iter().copied()` hands over each pair by value, as `envs` wants.
            .envs(settings.iter().copied())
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

    /// Waits for the app to exit, at most `limit`.
    fn wait_at_most(&mut self, limit: Duration) -> ExitStatus {
        wait_at_most(&mut self.process, limit)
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

#[test]
fn a_new_resume_shows_without_a_restart() {
    // A content folder of our own, since this test changes a file in it.
    let folder = env::temp_dir().join(format!("portfolio-test-resume-{}", process::id()));
    for name in ["posts", "projects"] {
        fs::create_dir_all(folder.join(name)).unwrap();
    }
    let server = Server::start_with(&[("PORTFOLIO_CONTENT_DIR", folder.to_str().unwrap())]);

    let before = server.get("/resume");
    fs::write(folder.join("resume.md"), "# First\n").unwrap();
    let first = server.get("/resume");
    fs::write(folder.join("resume.md"), "# Second\n").unwrap();
    let second = server.get("/resume");
    // Before the checks, so a failed one doesn't leave the folder behind.
    fs::remove_dir_all(&folder).unwrap();

    assert!(before.starts_with("HTTP/1.1 404"), "response was: {before}");
    assert!(first.contains("<h1>First</h1>"), "response was: {first}");
    assert!(second.contains("<h1>Second</h1>"), "response was: {second}");
}

#[test]
fn posts_are_read_from_the_content_folder() {
    // The fixture folder has a published post and a draft. The draft is
    // hidden by default...
    let server = Server::start();
    let response = server.get("/blog/test-post");
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "response was: {response}"
    );
    let response = server.get("/blog/sample-post");
    assert!(
        response.starts_with("HTTP/1.1 404"),
        "response was: {response}"
    );

    // ...and shown when drafts are.
    let preview = Server::start_with(&[("PORTFOLIO_SHOW_DRAFTS", "1")]);
    let response = preview.get("/blog/sample-post");
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "response was: {response}"
    );
    assert!(response.contains("Sample post"), "response was: {response}");
}

#[test]
fn a_missing_posts_folder_stops_the_app_at_startup() {
    // A content folder that doesn't exist, so it has no `posts` folder.
    let missing = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/no-such-folder");
    let output = run_to_exit(&[], &[("PORTFOLIO_CONTENT_DIR", missing)]);
    assert!(!output.status.success());
    // `from_utf8_lossy` reads bytes as text, replacing anything that isn't UTF-8.
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("no-such-folder/posts: can't read this folder"),
        "stderr was: {errors}"
    );
}

#[test]
fn projects_are_read_from_the_content_folder() {
    // Two published projects and a draft, hidden by default.
    let server = Server::start();
    let response = server.get("/projects");
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "response was: {response}"
    );
    assert!(
        response.contains("Test project"),
        "response was: {response}"
    );
    assert!(
        !response.contains("Sample project"),
        "response was: {response}"
    );
}

#[test]
fn a_missing_projects_folder_stops_the_app_at_startup() {
    // A content folder with posts but no projects. Git can't store an empty
    // folder, so the test makes one.
    let content = env::temp_dir().join(format!("portfolio-test-no-projects-{}", process::id()));
    fs::create_dir_all(content.join("posts")).unwrap();
    let output = run_to_exit(&[], &[("PORTFOLIO_CONTENT_DIR", content.to_str().unwrap())]);
    // Clean up before the checks: a failed one would end the test here.
    fs::remove_dir_all(&content).unwrap();
    assert!(!output.status.success());
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(
        errors.contains("/projects: can't read this folder"),
        "stderr was: {errors}"
    );
}

#[test]
fn check_content_lists_what_the_site_would_show() {
    let output = run_to_exit(&["check-content", FIXTURE_CONTENT], &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stderr was: {stderr}");
    // No drafts: they're hidden, as on the live site.
    assert_eq!(
        stdout,
        "posts/test-post\nprojects/test-project\nprojects/older-project\n"
    );
    assert!(
        stderr.contains("5 file(s) checked, 1 post(s) and 2 project(s) shown, 2 draft(s) hidden"),
        "stderr was: {stderr}"
    );
}

#[test]
fn check_content_fails_on_a_broken_file_and_names_it() {
    // Each case is a folder in tests/fixtures/ and part of the message.
    for (folder, expected) in [
        (
            "broken-post",
            "posts/no-settings.md: must start with a +++ line",
        ),
        ("broken-project", "projects/wrong-month.md: "),
    ] {
        let path = format!("{}/tests/fixtures/{folder}", env!("CARGO_MANIFEST_DIR"));
        let output = run_to_exit(&["check-content", &path], &[]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        // `code()` is the exit code, or `None` if a signal ended the process.
        assert_eq!(output.status.code(), Some(1), "stderr was: {stderr}");
        assert!(output.stdout.is_empty());
        assert!(stderr.contains(expected), "stderr was: {stderr}");
    }
}

#[test]
fn other_arguments_print_the_usage_and_start_nothing() {
    // A slice of slices: each case is a list of arguments of its own length.
    let cases: [&[&str]; 3] = [&["check-content"], &["serve"], &["check-content", "a", "b"]];
    for args in cases {
        let output = run_to_exit(args, &[]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{args:?}: {stderr}");
        assert!(stderr.starts_with("usage: portfolio"), "{args:?}: {stderr}");
        // No server started: it would have logged its "listening" line here.
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}
