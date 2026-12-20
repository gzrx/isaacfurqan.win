# isaacfurqan.win

The source of my portfolio website, [isaacfurqan.win](https://isaacfurqan.win), written in Rust.

**Status:** live at [isaacfurqan.win](https://isaacfurqan.win) and still under construction. The resume is up; projects and a blog come next.

## Stack
- [Axum](https://github.com/tokio-rs/axum) web server on the [Tokio](https://tokio.rs) async runtime
- [Maud](https://maud.lambda.xyz) for HTML: the templates are Rust code, checked by the compiler and escaped automatically
- Plain CSS, compiled into the binary
- In production: a static (musl) binary in a sandboxed systemd service on a small Debian VPS, reachable only through a Cloudflare Tunnel

## Run it locally
You need Rust, installed with [rustup](https://rustup.rs).

```sh
cargo run                                   # then open http://127.0.0.1:8080; Ctrl+C stops it
cargo test                                  # run the tests
cargo clippy --all-targets -- -D warnings   # lints; must be clean
cargo fmt                                   # format the code
```

The resume PDF isn't in git. For `/resume.pdf` to work locally, put a copy at `content/resume.pdf` (the folder is git-ignored):

```sh
mkdir -p content && cp <resume repo>/out/web.pdf content/resume.pdf
```

## Settings
Read from environment variables at startup. The defaults suit local development.

| Variable | Default | What it sets |
|---|---|---|
| `PORTFOLIO_ADDR` | `127.0.0.1:8080` | The address and port to listen on |
| `PORTFOLIO_CONTENT_DIR` | `content` | The folder with content that isn't in git (`resume.pdf`) |
| `PORTFOLIO_SHOW_DRAFTS` | `0` | `1` shows draft blog posts, to preview one locally |

## Writing a post
Posts are Markdown files in `posts/`, listed in `src/posts.rs`; `posts/sample-post.md` shows the format. Preview drafts with `PORTFOLIO_SHOW_DRAFTS=1 cargo run`. A post goes live with the next release.

## Where things are
| Path | What |
|---|---|
| `src/main.rs` | Starts the server |
| `src/config.rs` | Settings from environment variables |
| `src/logging.rs` | Log setup: one line per request on stdout |
| `src/routes.rs` | Which URL runs which code |
| `src/layers.rs` | Middleware that runs around every request: logging, security headers, limits |
| `src/rate_limit.rs` | The rate limit: a bucket of tokens per visitor |
| `src/client_ip.rs` | The visitor's IP address, from Cloudflare's `CF-Connecting-IP` header |
| `src/shutdown.rs` | Stopping cleanly on SIGTERM (systemd) or Ctrl+C |
| `src/pages.rs` | The HTML pages |
| `src/posts.rs` | Blog posts: reading `posts/*.md` and their settings |
| `src/markdown.rs` | Turning a post's Markdown into HTML |
| `posts/` | The blog posts |
| `assets/style.css` | The stylesheet (compiled into the binary, served at an address with a fingerprint of its contents) |
| `src/assets.rs` | The stylesheet's fingerprinted address |
| `tests/server.rs` | End-to-end tests: they start the real program and send it requests |
| `tests/fixtures/` | Test data |

## Release build
The server runs a fully static Linux binary, so it doesn't depend on the server's C library version:

```sh
rustup target add x86_64-unknown-linux-musl   # once
cargo build --release --target x86_64-unknown-linux-musl
# → target/x86_64-unknown-linux-musl/release/portfolio
```

## License
Copyright (C) 2026 Isaac Furqan

Licensed under the [GNU Affero General Public License v3.0 or later](LICENSE) (`AGPL-3.0-or-later`). You may use, change and share this code. If you run a modified version that others use over a network, you must offer them its source code under the same license.

The site's footer links to this repository, which is how the running site offers its source.
