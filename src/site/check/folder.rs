//! The files of a theme, and what is wrong in them that can be read without drawing a page.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use laravel::view::minijinja::{Environment, ErrorKind};
use serde_json::Value;

use crate::when::Zone;

use super::super::assets::{addresses_in, beside};
use super::super::date::{FORM, wrong_form};
use super::super::searching::{BUSY, RESULTS, SEARCH};
use super::super::theme::Files;
use super::super::words::Words;
use super::Mistake;
use super::template::{Gives, Template};

/// What posts and pages are called. A theme may have words for them, for `entry.type_title`, and needn't.
const TYPES: [&str; 2] = ["Post", "Page"];

/// Where an application has its own templates in the place of a theme's.
const OF_THE_SITE: &str = "resources/views/vendor/theme";

/// What a theme has in its folder.
#[derive(Debug, Default)]
pub(super) struct Folder {
    /// The templates by the names that others take them by, such as `parts/entry.html`. One that the application has in its
    /// place is the one that counts.
    pub(super) templates: BTreeMap<String, Template>,
    /// The style sheets, by their paths in the folder.
    styles: BTreeMap<String, String>,
    /// The files with the theme's words in another language.
    words: BTreeMap<String, String>,
    /// What couldn't be read.
    pub(super) unreadable: Vec<Mistake>,
}

impl Folder {
    /// The files in `theme`, and the templates that the application at `base` has in the place of some.
    pub(super) fn read(theme: &Path, base: &Path) -> Self {
        let mut read = Self::default();
        for path in files(theme, "") {
            let sort = match path.rsplit_once('.') {
                Some((_, "html")) if !path.starts_with("assets/") => Sort::Template,
                Some((_, "css")) if path.starts_with("assets/") => Sort::Style,
                Some((name, "json")) if name.starts_with("lang/") => Sort::Words,
                _ => continue,
            };
            read.add(sort, &path, &path, &theme.join(&path));
        }
        let of_the_site = base.join(OF_THE_SITE);
        for path in files(&of_the_site, "")
            .into_iter()
            .filter(|path| path.ends_with(".html"))
        {
            let called = format!("{OF_THE_SITE}/{path}");
            read.add(Sort::Template, &path, &called, &of_the_site.join(&path));
        }

        read
    }

    fn add(&mut self, sort: Sort, path: &str, called: &str, file: &Path) {
        let content = match fs::read_to_string(file) {
            Ok(content) => content,
            Err(error) => {
                self.unreadable
                    .push(Mistake::in_file(called, None, format!("it can't be read: {error}")));
                return;
            }
        };
        match sort {
            Sort::Template => {
                self.templates.insert(path.to_owned(), Template::read(called, content));
            }
            Sort::Style => {
                self.styles.insert(path.to_owned(), content);
            }
            Sort::Words => {
                self.words.insert(path.to_owned(), content);
            }
        }
    }

    /// `name`, and each template whose blocks the one before it fills, up to the one that has the whole page.
    pub(super) fn frames_of<'a>(&'a self, name: &'a str) -> Vec<&'a Template> {
        let mut frames: Vec<&Template> = Vec::new();
        let mut next = self.templates.get(name);
        while let Some(template) = next {
            if frames.iter().any(|there| there.path == template.path) {
                break;
            }
            frames.push(template);
            let extends = template.others().extends;
            next = extends.and_then(|extends| self.templates.get(&*extends.says));
        }

        frames
    }

    /// Every template that has a part in what `name` draws: itself, those whose blocks it fills, and those that one of them
    /// takes in.
    pub(super) fn taken_by<'a>(&'a self, name: &'a str) -> Vec<&'a Template> {
        let mut all: BTreeMap<&str, &Template> = BTreeMap::new();
        let mut next: Vec<String> = vec![name.to_owned()];
        while let Some(name) = next.pop() {
            let Some((name, template)) = self.templates.get_key_value(&name) else {
                continue;
            };
            if all.insert(name, template).is_some() {
                continue;
            }
            let others = template.others();
            let names = others.takes.iter().flat_map(|taken| &taken.names);
            next.extend(names.chain(&others.extends).map(|name| name.says.to_string()));
        }

        all.into_values().collect()
    }

    /// The templates that another one names, and whether one makes a name as it is drawn.
    pub(super) fn named_by_others(&self) -> (BTreeSet<String>, bool) {
        let mut named = BTreeSet::new();
        let mut makes_a_name = false;
        for template in self.templates.values() {
            let others = template.others();
            makes_a_name |= others.makes_a_name;
            let names = others.takes.iter().flat_map(|taken| &taken.names);
            named.extend(names.chain(&others.extends).map(|name| name.says.to_string()));
        }

        (named, makes_a_name)
    }

    /// The templates whose blocks another one fills, and that fill none themselves.
    pub(super) fn frames(&self) -> BTreeSet<&str> {
        self.templates
            .values()
            .filter_map(|template| self.templates.get_key_value(&*template.others().extends?.says))
            .filter(|(_, frame)| frame.others().extends.is_none())
            .map(|(name, _)| name.as_str())
            .collect()
    }

    /// Every name that a template of the theme gives something itself.
    pub(super) fn given_names(&self) -> BTreeSet<Gives<'_>> {
        self.templates.values().flat_map(Template::gives).collect()
    }

    /// What is written in a way that nobody can read: a `{%` without its end, a bracket too many, words that are no JSON.
    pub(super) fn misspelled(&self) -> Vec<Mistake> {
        let environment = Environment::new();
        let mut found = Vec::new();
        for template in self.templates.values() {
            if let Err(error) = environment.template_from_named_str(&template.path, template.source()) {
                let says = error.detail().map_or_else(|| error.kind().to_string(), str::to_owned);
                let says = match error.kind() {
                    ErrorKind::SyntaxError if is_about_an_end(&says) => format!(
                        "this can't be read as a template: {says}. Each `{{% if %}}` has an `{{% endif %}}`, each `{{% for %}}` \
                         an `{{% endfor %}}` and each `{{% block %}}` an `{{% endblock %}}`, and here one is missing or too many"
                    ),
                    ErrorKind::SyntaxError => format!("this can't be read as a template: {says}"),
                    _ => says,
                };
                found.push(Mistake::in_file(&template.path, error.line(), says));
            }
        }
        for (path, words) in &self.words {
            if let Err(error) = serde_json::from_str::<BTreeMap<String, Value>>(words) {
                let says = format!("this is no JSON with words on the left and on the right: {error}");
                found.push(Mistake::in_file(
                    path,
                    Some(error.line()).filter(|line| *line > 0),
                    says,
                ));
            }
        }

        found
    }

    /// Files that are named and aren't there. `exists` says whether there is a template of this name, in the theme or
    /// elsewhere.
    pub(super) fn missing(&self, files: &Files, exists: impl Fn(&str) -> bool) -> Vec<Mistake> {
        let mut found = Vec::new();
        for template in self.templates.values() {
            let others = template.others();
            let extended = others.extends.iter().map(|name| vec![name]);
            let taken = others.takes.iter().filter(|taken| !taken.may_be_missing);
            for names in extended.chain(taken.map(|taken| taken.names.iter().collect())) {
                if let [first, ..] = names[..]
                    && !names.iter().any(|name| exists(&name.says))
                {
                    let says = format!("there is no template `{}`", first.says);
                    found.push(Mistake::in_file(&template.path, Some(first.line), says));
                }
            }
            for call in template.calls("asset") {
                if let Some(path) = call.text(0).filter(|path| !files.has(&format!("assets/{path}"))) {
                    let says = format!("the theme has no file `assets/{path}`");
                    found.push(Mistake::in_file(&template.path, Some(call.line), says));
                }
            }
            for (line, tag) in template.elements() {
                for name in ["src", "href"] {
                    let Some(address) = tag.attribute(name).filter(|address| template.is_as_written(address)) else {
                        continue;
                    };
                    if let Some(file) = a_file_of_the_theme(address) {
                        let says = format!(
                            "`{address}` leads nowhere: a page has another address than its theme. Write \
                             `{{{{ asset(\"{file}\") }}}}`"
                        );
                        found.push(Mistake::in_file(&template.path, Some(line), says));
                    }
                }
            }
        }
        for (path, style) in &self.styles {
            let folder = path
                .trim_start_matches("assets/")
                .rsplit_once('/')
                .map_or("", |(folder, _)| folder);
            for (at, address) in addresses_in(style) {
                // What stands behind `?` or `#` is for the browser: fonts are written so.
                let plain = address.split(['?', '#']).next().unwrap_or_default();
                let Some(file) = beside(folder, plain).filter(|file| !files.has(&format!("assets/{file}"))) else {
                    continue;
                };
                let line = 1 + style.as_bytes()[..at].iter().filter(|byte| **byte == b'\n').count();
                found.push(Mistake::in_file(
                    path,
                    Some(line),
                    format!("the theme has no file `assets/{file}`"),
                ));
            }
        }

        found
    }

    /// Pictures that say nothing to whoever can't see them.
    pub(super) fn pictures_without_words(&self) -> Vec<Mistake> {
        let mut found = Vec::new();
        for template in self.templates.values() {
            for (line, tag) in template.elements() {
                if tag.is("img") && tag.attribute("alt").is_none() {
                    let says = "this `<img>` has no `alt`, and who can't see it is told its address. Write what it shows, or \
                                `alt=\"\"` where it only decorates";
                    found.push(Mistake::in_file(&template.path, Some(line), says));
                }
            }
        }

        found
    }

    /// Languages in which the theme writes dates in a form that there isn't.
    pub(super) fn wrong_dates(&self, files: &Files, zone: &Zone) -> Vec<Mistake> {
        let now = zone.local(laravel::now().timestamp());
        let mut found = Vec::new();
        for (path, written) in &self.words {
            let Ok(words) = Words::of(files, language_of(path)) else {
                continue;
            };
            if let Some(says) = wrong_form(now.clone(), &Arc::new(words)) {
                let line = 1 + written.lines().position(|line| line.contains(FORM)).unwrap_or_default();
                found.push(Mistake::in_file(path, Some(line), says));
            }
        }

        found
    }

    /// For each language, the words of the templates that it doesn't have, and those it has that no template asks for. What the
    /// package says of a search is missing only where the theme is drawn with one.
    pub(super) fn words_left_over(&self, has_a_search: bool) -> Vec<String> {
        let mut asked: BTreeSet<String> = OF_THE_ENGINE
            .iter()
            .chain(&OF_THE_SEARCH)
            .map(|text| (*text).to_owned())
            .collect();
        for template in self.templates.values() {
            asked.extend(
                template
                    .calls("__")
                    .iter()
                    .filter_map(|call| call.text(0).map(str::to_owned)),
            );
            // The text for many is what a translation is found by.
            asked.extend(
                template
                    .calls("trans_choice")
                    .iter()
                    .filter_map(|call| call.text(2).map(str::to_owned)),
            );
        }
        let mut notes = Vec::new();
        for (path, written) in &self.words {
            let Ok(words) = serde_json::from_str::<BTreeMap<String, Value>>(written) else {
                continue;
            };
            let missing: Vec<&String> = asked
                .iter()
                .filter(|text| !words.contains_key(*text))
                .filter(|text| has_a_search || !OF_THE_SEARCH.contains(&text.as_str()))
                .collect();
            if !missing.is_empty() {
                notes.push(format!("{path} doesn't have {}", in_quotes(&missing)));
            }
            let known = names_of_a_date();
            let left: Vec<&String> = words
                .keys()
                .filter(|text| !asked.contains(*text) && !known.contains(*text) && !TYPES.contains(&text.as_str()))
                .collect();
            if !left.is_empty() {
                notes.push(format!("{path} has {}, which no template asks for", in_quotes(&left)));
            }
        }

        notes
    }
}

/// The words that the package itself says on a page.
const OF_THE_ENGINE: [&str; 6] = [
    "(no title)",
    FORM,
    "Home",
    "Latest posts",
    "Page :number",
    "Page not found",
];

/// What it says on the page of the search.
const OF_THE_SEARCH: [&str; 3] = [SEARCH, RESULTS, BUSY];

/// Whether the template engine says with this that an end is missing, or that one is there for nothing.
fn is_about_an_end(says: &str) -> bool {
    says.starts_with("unknown statement end") || says.starts_with("unexpected end of input")
}

#[derive(Debug, Clone, Copy)]
enum Sort {
    Template,
    Style,
    Words,
}

/// The path of every file below `folder`, with `/` between its parts. What begins with a dot is the system's own.
fn files(folder: &Path, within: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder.join(within)) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for entry in entries.flatten() {
        let Some(name) = entry
            .file_name()
            .to_str()
            .filter(|name| !name.starts_with('.'))
            .map(str::to_owned)
        else {
            continue;
        };
        let path = if within.is_empty() {
            name
        } else {
            format!("{within}/{name}")
        };
        if folder.join(&path).is_dir() {
            all.extend(files(folder, &path));
        } else {
            all.push(path);
        }
    }
    all.sort_unstable();

    all
}

/// The file in `assets` that somebody meant who wrote `address` into a template as if the page stood beside it. `None` for an
/// address that leads somewhere.
fn a_file_of_the_theme(address: &str) -> Option<&str> {
    const OF_A_FILE: [&str; 13] = [
        "css", "js", "mjs", "png", "jpg", "jpeg", "gif", "svg", "webp", "avif", "ico", "woff2", "woff",
    ];

    if let Some(file) = address.strip_prefix("/assets/") {
        return Some(file);
    }
    let leads_somewhere = address.contains(':') || address.starts_with(['/', '#', '?']);
    let ending = address.rsplit_once('.').map(|(_, ending)| ending.to_ascii_lowercase());
    let is_a_file = ending.is_some_and(|ending| OF_A_FILE.contains(&&*ending));

    (!leads_somewhere && is_a_file).then(|| {
        let plain = address.trim_start_matches("./").trim_start_matches("../");

        plain.strip_prefix("assets/").unwrap_or(plain)
    })
}

/// The language of a file of words: `pt-BR` for `lang/pt-BR.json`.
fn language_of(path: &str) -> &str {
    let name = path.strip_prefix("lang/").unwrap_or(path);

    name.strip_suffix(".json").unwrap_or(name)
}

/// The names of the months and the days as a date has them before they are translated, long and short.
fn names_of_a_date() -> BTreeSet<String> {
    let first = laravel::time::civil::date(2024, 1, 1);
    // A month and more of days, and the first of each month.
    let days = (0..7).filter_map(|day| first.checked_add(laravel::time::Span::new().days(day)).ok());
    let months = (0..12).filter_map(|month| first.checked_add(laravel::time::Span::new().months(month)).ok());
    let named = days
        .flat_map(|day| ["%A", "%a"].map(|form| day.strftime(form).to_string()))
        .collect::<Vec<_>>();

    months
        .flat_map(|month| ["%B", "%b"].map(|form| month.strftime(form).to_string()))
        .chain(named)
        .collect()
}

/// `"Older posts", "By :name" and 3 more`.
fn in_quotes(texts: &[&String]) -> String {
    const SHOWN: usize = 5;

    let shown: Vec<String> = texts.iter().take(SHOWN).map(|text| format!("\"{text}\"")).collect();
    let more = texts.len().saturating_sub(SHOWN);

    if more > 0 {
        format!("{} and {more} more", shown.join(", "))
    } else {
        shown.join(", ")
    }
}
