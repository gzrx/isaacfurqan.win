# isaacfurqan.win

The source of my portfolio website, [isaacfurqan.win](https://isaacfurqan.win), written in Rust.

**Status:** live at [isaacfurqan.win](https://isaacfurqan.win) and still under construction. The resume, the blog and the projects are up.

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

The resume, the blog posts and the projects aren't in git: they're content, read from the content folder (`content/` by default, git-ignored). The app needs a `posts` and a `projects` folder in it, even empty ones, and stops with an error if one is missing:

```sh
mkdir -p content/posts content/projects                 # an empty blog and project list
cp <resume repo>/out/web.pdf content/resume.pdf         # for /resume.pdf
cp <resume repo>/out/web.md content/resume.md           # for /resume
PORTFOLIO_CONTENT_DIR=tests/fixtures/content cargo run  # or: the test resume, posts and projects
```

## Settings
Read from environment variables at startup. The defaults suit local development.

| Variable | Default | What it sets |
|---|---|---|
| `PORTFOLIO_ADDR` | `127.0.0.1:8080` | The address and port to listen on |
| `PORTFOLIO_CONTENT_DIR` | `content` | The folder with content that isn't in git: `resume.pdf` and `resume.md`, the blog posts in `posts/` and the projects in `projects/` |
| `PORTFOLIO_SHOW_DRAFTS` | `0` | `1` shows draft posts and projects, to preview one locally |

## Writing a post
Posts aren't in this repo. Like the resume, they're content: the app reads every `posts/<slug>.md` in its content folder once, at startup. Publishing a post needs a restart, not a release. [`tests/fixtures/content/posts/sample-post.md`](tests/fixtures/content/posts/sample-post.md) shows the format:

```text
+++
title = "The title"
date = 2026-12-21
summary = "One sentence for the post list and the feed."
draft = true
+++

The post, in Markdown.
```

- **The file name is the slug:** `posts/my-first-post.md` is published at `/blog/my-first-post`. Only a–z, 0–9 and `-` are allowed. The slug is also the post's ID in the feed, so never rename a published post: the old address would answer 404, and feed readers would see a new post.
- **Settings,** in TOML between two `+++` lines:
  - `title`: required.
  - `date`: required. A TOML date without quotes (`2026-12-21`); a time of day, or a day that doesn't exist, is refused.
  - `summary`: optional. One sentence for the post list and the feed.
  - `draft = true`: optional. A draft isn't listed or in the feed, and its address answers 404, unless `PORTFOLIO_SHOW_DRAFTS=1`.
  - Any other setting is an error, so a typo can't go unnoticed.
- **Markdown:** CommonMark, plus tables, strikethrough and footnotes. The title is the page's heading, so headings inside a post start at `##`. Raw HTML shows up as text; it's never passed through. Code blocks get a `language-x` class, with no highlighting.
- **Only `<slug>.md` plain files** belong in the folder. Any other file, a folder or a symlink stops the app with an error that names it, and so does a broken post. An empty folder is an empty blog.

## Writing a project
Projects are content too, and work the same way: every `projects/<slug>.md` in the content folder is a project on `/projects`. [`tests/fixtures/content/projects/sample-project.md`](tests/fixtures/content/projects/sample-project.md) shows the format:

```text
+++
title = "The title"
date = "2025-12"
role = "Author"
summary = "One sentence for the project list."
tags = ["Rust", "Axum"]
repo = "https://github.com/me/my-project"
demo = "https://example.com"
draft = true
+++

More about the project, in Markdown.
```

- **Settings:** only `title` and `date` are required.
  - `date`: a month, in quotes (TOML has no months of its own). `"2025-12"` is shown as "Dec 2025", and the newest project comes first.
  - `role`, `summary`, `tags`: shown in the list.
  - `repo`, `demo`: the "Source" and "Demo" links. They must start with `https://`.
  - `draft = true`: hidden, as with a post.
- **The text after the settings is optional.** With one, the project gets its own page, `/projects/<slug>`. Without one, it's only in the list.
- The rules for file names, Markdown and unknown settings are the same as for posts.

## The resume
Two files in the content folder, made from the same source outside this repo: `resume.pdf`, served at `/resume.pdf`, and `resume.md`, shown as a page at `/resume`. Both are read again on every request, so replacing them needs no restart. If a file is missing, its address answers 404.

`resume.md` is plain Markdown with no settings on top. It starts with the page's heading (`# Name`). Under a `###` heading, the first paragraph is shown smaller and in grey: it's meant for the role, the place and the dates. [`tests/fixtures/content/resume.md`](tests/fixtures/content/resume.md) shows the format.

## Checking and previewing content
```sh
cargo run -- check-content path/to/content                            # check every post and project in it
PORTFOLIO_CONTENT_DIR=path/to/content PORTFOLIO_SHOW_DRAFTS=1 cargo run  # preview them, drafts included
```

`path/to/content` is the folder that holds `posts/` and `projects/`. `check-content` uses the same code as the site. It prints each post and project the live site would show on stdout (`posts/<slug>`, `projects/<slug>`), and a summary on stderr. If a file is broken, it names it and exits with 1.

## Where things are
| Path | What |
|---|---|
| `src/main.rs` | Reads the command line, then starts the server or runs `check-content` |
| `src/config.rs` | Settings from environment variables |
| `src/logging.rs` | Log setup: one line per request on stdout |
| `src/routes.rs` | Which URL runs which code |
| `src/layers.rs` | Middleware that runs around every request: logging, security headers, limits |
| `src/rate_limit.rs` | The rate limit: a bucket of tokens per visitor |
| `src/client_ip.rs` | The visitor's IP address, from Cloudflare's `CF-Connecting-IP` header |
| `src/shutdown.rs` | Stopping cleanly on SIGTERM (systemd) or Ctrl+C |
| `src/pages.rs` | The HTML pages |
| `src/content.rs` | Reading content files: finding them in a folder, checking their names, splitting settings from Markdown |
| `src/posts.rs` | Blog posts: their settings, their order and the drafts |
| `src/projects.rs` | Projects: the same, with their own settings |
| `src/resume.rs` | The resume page, read from its file on every request |
| `src/markdown.rs` | Turning Markdown into HTML |
| `assets/style.css` | The stylesheet (compiled into the binary, served at an address with a fingerprint of its contents) |
| `src/assets.rs` | The stylesheet's fingerprinted address |
| `tests/server.rs` | End-to-end tests: they start the real program and send it requests |
| `tests/fixtures/` | Test data: a content folder with a test resume, posts and projects, and folders with a broken file |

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
