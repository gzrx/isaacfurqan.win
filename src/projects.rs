//! Projects: Markdown files read from the content folder at startup.
//!
//! Each project is one file, `<content folder>/projects/<slug>.md`, in the
//! same form as a blog post (see `content.rs`) but with other settings:
//!
//! ```text
//! +++
//! title = "My project"
//! date = "2025-12"
//! role = "Author"
//! summary = "One sentence for the project list."
//! tags = ["Rust", "Axum"]
//! repo = "https://github.com/me/my-project"
//! demo = "https://example.com"
//! +++
//!
//! More about the project, in Markdown.
//! ```
//!
//! Only `title` and `date` are required. The Markdown is optional too: with
//! it, the project gets a page of its own; without it, it's only in the list.

use std::{fmt, path::Path};

use serde::Deserialize;

use crate::{content, markdown};

/// A project, read from its file.
#[derive(Debug)]
pub struct Project {
    /// The file's name without `.md`, and the last part of its page's URL,
    /// `/projects/<slug>`.
    pub slug: String,
    pub title: String,
    /// The month the project was finished, or last worked on.
    pub date: Month,
    /// What I did in it, such as "Author" or "Lead Developer".
    pub role: Option<String>,
    /// One sentence for the project list.
    pub summary: Option<String>,
    /// The languages and tools it uses. Empty when there are none.
    pub tags: Vec<String>,
    /// Where its source code is, if that's public.
    pub repo: Option<String>,
    /// Where to see it running.
    pub demo: Option<String>,
    /// A draft isn't shown on the live site.
    pub draft: bool,
    /// The Markdown under the settings, turned into HTML. `None` if there
    /// isn't any: then the project has no page of its own.
    ///
    /// An empty `String` could say the same, but it would be easy to forget
    /// to check for it. With an `Option`, code can't get at the HTML without
    /// dealing with `None`.
    pub html: Option<String>,
}

/// The settings at the top of a project file. See `posts.rs` for how serde
/// fills a struct like this one, and what the attributes do.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontMatter {
    title: String,
    date: Month,
    role: Option<String>,
    summary: Option<String>,
    // Left out, a list is empty: that's the default value of a `Vec`.
    #[serde(default)]
    tags: Vec<String>,
    repo: Option<String>,
    demo: Option<String>,
    #[serde(default)]
    draft: bool,
}

/// A month in a certain year, such as December 2025.
///
/// TOML has dates but no months, so a project file writes it as text,
/// `"2025-12"`. Keeping it as a `String` would mean checking it again
/// wherever it's used. Instead, this type can't hold a wrong month: its fields
/// are private to this file, and the only way to make one is `try_from` below,
/// which checks. Whoever has a `Month` knows it's a real one.
///
/// The derived `Ord` compares the fields from top to bottom: the year first,
/// then the month. That's exactly the order of time, so the fields have to
/// stay in this order.
///
/// `#[serde(try_from = "String")]` makes serde read a `String` first, then
/// call our `try_from` on it. Its error becomes serde's error, which names
/// the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "String")]
pub struct Month {
    year: u16,
    /// 1 to 12.
    month: u8,
}

/// `TryFrom` is the standard library's trait for a conversion that can fail.
/// (`From` is the one for conversions that can't.)
impl TryFrom<String> for Month {
    /// What a failed conversion gives back. Every `TryFrom` picks its own.
    type Error = String;

    fn try_from(text: String) -> Result<Month, String> {
        // One message for every kind of mistake. It's a closure, so the text is
        // only put together when something is wrong.
        let error = || format!("a date must be a month such as \"2025-12\", not {text:?}");

        let (year, month) = text.split_once('-').ok_or_else(error)?;
        // `parse` alone is too generous: it would read "+2025", and "2025-1"
        // as January.
        let digits = |part: &str| part.chars().all(|c| c.is_ascii_digit());
        if year.len() != 4 || month.len() != 2 || !digits(year) || !digits(month) {
            return Err(error());
        }
        // The type of each field tells `parse` which number to make. `|_|`
        // ignores its own error, since ours says more.
        let month = Month {
            year: year.parse().map_err(|_| error())?,
            month: month.parse().map_err(|_| error())?,
        };
        // `1..=12` is a range that includes its end.
        if !(1..=12).contains(&month.month) {
            return Err(error());
        }
        Ok(month)
    }
}

impl Month {
    /// The month for machines, `2025-12`: the form that HTML's `<time>` wants.
    pub fn iso(self) -> String {
        // `:04` and `:02` fill up with zeros to 4 and 2 digits.
        format!("{:04}-{:02}", self.year, self.month)
    }
}

/// The month for people: `Dec 2025`.
///
/// `Display` is the trait behind `{}` in `format!`.
impl fmt::Display for Month {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        const NAMES: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        // Lists count from 0 and months from 1. `try_from` made sure the month
        // is 1 to 12, so this can't go past either end of the list.
        let name = NAMES[usize::from(self.month) - 1];
        write!(f, "{name} {}", self.year)
    }
}

/// Reads every project in the folder `dir`, newest first. `content.rs` has
/// the rules for the folder and its files.
pub fn load_dir(dir: &Path) -> Result<Vec<Project>, String> {
    let mut projects = content::load_dir(dir, parse)?;
    sort_newest_first(&mut projects);
    Ok(projects)
}

/// Reads projects from `(slug, text)` pairs, as if they were files in
/// `projects/`. For the tests only.
#[cfg(test)]
pub fn load(files: &[(&str, &str)]) -> Result<Vec<Project>, String> {
    let mut projects = Vec::new();
    for &(slug, text) in files {
        projects.push(parse(slug, text).map_err(|err| format!("projects/{slug}.md: {err}"))?);
    }
    sort_newest_first(&mut projects);
    Ok(projects)
}

/// Newest first. Projects from the same month go in slug order.
fn sort_newest_first(projects: &mut [Project]) {
    projects.sort_by(|a, b| b.date.cmp(&a.date).then(a.slug.cmp(&b.slug)));
}

/// The projects the site shows, newest first, without the drafts unless
/// they're asked for. The same idea as `Blog` in `posts.rs`.
pub struct Projects {
    projects: Vec<Project>,
}

impl Projects {
    pub fn new(mut projects: Vec<Project>, show_drafts: bool) -> Projects {
        projects.retain(|project| show_drafts || !project.draft);
        Projects { projects }
    }

    /// Every project shown, newest first.
    pub fn all(&self) -> &[Project] {
        &self.projects
    }

    /// The project with this slug, or `None` if there isn't one (or it's a
    /// hidden draft).
    pub fn find(&self, slug: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.slug == slug)
    }
}

/// Reads one project from its slug and its text.
fn parse(slug: &str, text: &str) -> Result<Project, String> {
    let (settings, markdown): (FrontMatter, &str) = content::split_settings(text)?;
    if settings.title.trim().is_empty() {
        return Err(String::from("the title is empty"));
    }
    // The two links are checked the same way. A list of pairs, so that the
    // message can say which one is wrong.
    for (name, link) in [("repo", &settings.repo), ("demo", &settings.demo)] {
        // `if let ... &&`: there is a link, and it doesn't start as it should.
        // Requiring https:// also rules out `javascript:`, a link that would
        // run code.
        if let Some(link) = link
            && !link.starts_with("https://")
        {
            return Err(format!("{name} must start with https://, not {link:?}"));
        }
    }
    // An empty line or two after the settings isn't a text.
    let html = if markdown.trim().is_empty() {
        None
    } else {
        Some(markdown::to_html(markdown))
    };
    Ok(Project {
        slug: slug.to_string(),
        title: settings.title,
        date: settings.date,
        role: settings.role,
        summary: settings.summary,
        tags: settings.tags,
        repo: settings.repo,
        demo: settings.demo,
        draft: settings.draft,
        html,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project file with the given settings.
    fn project_file(settings: &str) -> String {
        format!("+++\n{settings}\n+++\n")
    }

    fn month(text: &str) -> Result<Month, String> {
        Month::try_from(text.to_string())
    }

    #[test]
    fn a_month_has_a_form_for_people_and_one_for_machines() {
        let december = month("2025-12").unwrap();
        assert_eq!(december.to_string(), "Dec 2025");
        assert_eq!(december.iso(), "2025-12");
        let january = month("2026-01").unwrap();
        assert_eq!(january.to_string(), "Jan 2026");
        assert_eq!(january.iso(), "2026-01");
    }

    #[test]
    fn anything_but_a_real_month_is_refused() {
        for text in [
            "",
            "2025",
            "2025-13",
            "2025-00",
            "2025-1",
            "25-12",
            "2025-12-01",
            "2025/12",
            "+202-12",
            "Dec 2025",
        ] {
            let error = month(text).unwrap_err();
            assert!(error.contains("2025-12"), "{text:?} gave: {error}");
        }
    }

    #[test]
    fn months_sort_by_year_first() {
        assert!(month("2025-12").unwrap() < month("2026-01").unwrap());
        assert!(month("2026-01").unwrap() < month("2026-02").unwrap());
    }

    #[test]
    fn every_setting_is_read() {
        let text = project_file(
            r#"title = "Thing"
date = "2025-12"
role = "Author"
summary = "Does things."
tags = ["Rust", "Axum"]
repo = "https://example.com/repo"
demo = "https://example.com/demo"
draft = true"#,
        );
        let project = parse("thing", &text).unwrap();
        assert_eq!(project.slug, "thing");
        assert_eq!(project.title, "Thing");
        assert_eq!(project.date.iso(), "2025-12");
        assert_eq!(project.role.as_deref(), Some("Author"));
        assert_eq!(project.summary.as_deref(), Some("Does things."));
        assert_eq!(project.tags, ["Rust", "Axum"]);
        assert_eq!(project.repo.as_deref(), Some("https://example.com/repo"));
        assert_eq!(project.demo.as_deref(), Some("https://example.com/demo"));
        assert!(project.draft);
    }

    #[test]
    fn only_title_and_date_are_required() {
        let text = project_file("title = \"Thing\"\ndate = \"2025-12\"");
        let project = parse("thing", &text).unwrap();
        assert_eq!(project.role, None);
        assert_eq!(project.summary, None);
        assert!(project.tags.is_empty());
        assert_eq!(project.repo, None);
        assert_eq!(project.demo, None);
        assert!(!project.draft);
    }

    #[test]
    fn the_markdown_is_optional() {
        let settings = project_file("title = \"Thing\"\ndate = \"2025-12\"");
        let project = parse("thing", &format!("{settings}\nSome *text*.\n")).unwrap();
        assert_eq!(
            project.html.as_deref(),
            Some("<p>Some <em>text</em>.</p>\n")
        );
        // Nothing after the settings, or only empty lines: no page.
        for rest in ["", "\n", "\n  \n\n"] {
            let project = parse("thing", &format!("{settings}{rest}")).unwrap();
            assert_eq!(project.html, None, "{rest:?}");
        }
    }

    #[test]
    fn mistakes_in_the_settings_are_errors_that_name_the_file() {
        for settings in [
            // A typo in a setting's name.
            "titel = \"Thing\"\ndate = \"2025-12\"",
            // No date.
            "title = \"Thing\"",
            // A whole date, and a month without quotes, which isn't TOML.
            "title = \"Thing\"\ndate = 2025-12-01",
            "title = \"Thing\"\ndate = 2025-12",
            // A month that doesn't exist.
            "title = \"Thing\"\ndate = \"2025-13\"",
            // An empty title.
            "title = \" \"\ndate = \"2025-12\"",
            // Tags must be a list.
            "title = \"Thing\"\ndate = \"2025-12\"\ntags = \"Rust\"",
        ] {
            let error = load(&[("thing", project_file(settings).as_str())]).unwrap_err();
            assert!(
                error.starts_with("projects/thing.md: "),
                "{settings:?} gave: {error}"
            );
        }
    }

    #[test]
    fn links_must_be_https() {
        for link in [
            "http://example.com",
            "example.com",
            "javascript:alert(1)",
            "",
        ] {
            for name in ["repo", "demo"] {
                let text = project_file(&format!(
                    "title = \"Thing\"\ndate = \"2025-12\"\n{name} = \"{link}\""
                ));
                let error = parse("thing", &text).unwrap_err();
                assert!(
                    error.starts_with(&format!("{name} must start with https://")),
                    "{link:?} gave: {error}"
                );
            }
        }
    }

    #[test]
    fn projects_in_a_folder_are_read_newest_first() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/content/projects");
        let projects = load_dir(&dir).unwrap();
        let slugs: Vec<&str> = projects.iter().map(|p| p.slug.as_str()).collect();
        assert_eq!(slugs, ["test-project", "older-project", "sample-project"]);
    }

    #[test]
    fn projects_from_the_same_month_go_by_slug() {
        let file = project_file("title = \"Thing\"\ndate = \"2025-12\"");
        let projects = load(&[("b", &file), ("a", &file)]).unwrap();
        let slugs: Vec<&str> = projects.iter().map(|p| p.slug.as_str()).collect();
        assert_eq!(slugs, ["a", "b"]);
    }

    #[test]
    fn drafts_are_hidden_unless_asked_for() {
        let public = project_file("title = \"Public\"\ndate = \"2025-12\"");
        let draft = project_file("title = \"Draft\"\ndate = \"2025-12\"\ndraft = true");
        let files = [("public", public.as_str()), ("draft", draft.as_str())];
        let shown = Projects::new(load(&files).unwrap(), false);
        assert_eq!(shown.all().len(), 1);
        assert_eq!(shown.all()[0].slug, "public");
        assert!(shown.find("public").is_some());
        assert!(shown.find("draft").is_none());
        let preview = Projects::new(load(&files).unwrap(), true);
        assert_eq!(preview.all().len(), 2);
        assert!(preview.find("draft").is_some());
        assert!(preview.find("no-such-project").is_none());
    }
}
