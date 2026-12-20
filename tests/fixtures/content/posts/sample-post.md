+++
title = "Sample post"
date = 2026-12-20
summary = "A placeholder that shows how a post is written. Not a real post."
draft = true
+++

**This is a sample, not a real post.** It's a draft, so the site hides it
unless drafts are shown. It's here to show the format, and the tests read it.

## Writing a post

Each post is one Markdown file in the `posts` folder of the content folder.
Its file name becomes its address: `posts/my-first-post.md` is published at
`/blog/my-first-post`.

The settings at the top go between two `+++` lines:

- `title`: the post's title.
- `date`: the day it's published, written as 2026-12-20.
- `summary`: one sentence for the post list and the feed. Optional.
- `draft = true`: keeps the post off the live site. Optional.

The title becomes the page's heading, so headings inside a post start at
`##`, like the ones in this file.

## Markdown

Paragraphs, *emphasis*, **bold**, `inline code` and
[links](https://commonmark.org/help/) work as usual.

> A quote.

```rust
fn main() {
    println!("Code blocks keep their spacing.");
}
```
