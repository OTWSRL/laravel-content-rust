//! What is wrong in a template, told by the file that it is in.
//!
//! A theme is made of files that take in others. One whose part can't be drawn says just that, and what is wrong in the part
//! stands at the end of its causes: most mistakes would be told by a file that has none. So they are turned around here. The
//! innermost one comes first, with its own words, file and line, and below it is the way there. That is what whoever works on
//! a theme sees in the browser, what the log has, and what `theme:check` says.

use std::error::Error as StdError;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use laravel::config::config;
use laravel::view::TemplateError;
use laravel::view::minijinja::{self, ErrorKind};

use super::draw::THEME;
use super::theme::{Files, is_plain, within_the_theme};

/// One step of the way from what is wrong to the page.
#[derive(Debug)]
struct Step {
    says: String,
    next: Option<Box<Step>>,
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.says)
    }
}

impl StdError for Step {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.next.as_deref().map(|next| next as _)
    }
}

/// `error`, in which a drawing ended, told by the innermost template. `files` are those of the theme.
pub(crate) fn innermost(error: laravel::Error, files: &Files) -> laravel::Error {
    told_from_within(&error, files).map_or(error, laravel::Error::from)
}

/// Nothing where the error says already what is wrong and where.
fn told_from_within(error: &laravel::Error, files: &Files) -> Option<TemplateError> {
    let causes: Vec<&(dyn StdError + 'static)> = error.chain().collect();
    let (first, rest) = causes.split_first()?;
    let told = first.downcast_ref::<TemplateError>()?;
    if rest.is_empty() {
        // Nobody else has a part in it. A file of the site's own is read where it is shown.
        let contents = files.within(told.path()).and_then(|path| text_of(files, path));

        return Some(at(words(told), told.path().to_owned(), told.line_number(), contents));
    }
    let outer: Vec<&minijinja::Error> = rest.iter().map_while(|cause| takes_in(*cause)).collect();
    let (inner, deeper) = rest.get(outer.len()..)?.split_first()?;
    let inner = inner.downcast_ref::<minijinja::Error>().filter(|_| !outer.is_empty())?;

    let made_by = error
        .location()
        .filter(|made| !is_ours(made.file()))
        .map(|made| format!("the view is made at {}:{}", made.file(), made.line()));
    let steps = deeper.iter().map(ToString::to_string);
    let steps = steps
        .chain(outer.iter().rev().map(|outer| step(outer, files)))
        .chain(made_by);
    let way = steps
        .collect::<Vec<_>>()
        .into_iter()
        .rfold(None, |next, says| Some(Box::new(Step { says, next })));
    let (path, contents) = file_of(inner, files);
    let told = at(words_of(inner), path, inner.line(), contents);

    Some(match way {
        Some(way) => told.caused_by(way),
        None => told,
    })
}

/// `says`, said of this line of the file at `path`, which has `contents` in it.
fn at(says: String, path: PathBuf, line: Option<usize>, contents: Option<String>) -> TemplateError {
    let mut told = TemplateError::new(says, path);
    if let Some(line) = line {
        told = told.line(line);
    }
    if let Some(contents) = contents {
        told = told.contents(contents);
    }

    told
}

/// `cause`, where it only says that another template or block could not be drawn.
fn takes_in<'a>(cause: &'a (dyn StdError + 'static)) -> Option<&'a minijinja::Error> {
    cause
        .downcast_ref::<minijinja::Error>()
        .filter(|error| matches!(error.kind(), ErrorKind::BadInclude | ErrorKind::EvalBlock))
}

/// What `error` says, without its place.
pub(crate) fn words(error: &TemplateError) -> String {
    let whole = error.to_string();
    let place = match error.line_number() {
        Some(line) => format!(" ({}:{line})", error.path().display()),
        None => format!(" ({})", error.path().display()),
    };
    let says = whole.strip_suffix(&place).unwrap_or(&whole);

    in_plain_words(says).to_owned()
}

fn words_of(error: &minijinja::Error) -> String {
    match error.detail() {
        Some(detail) => in_plain_words(&format!("{}: {detail}", error.kind())).to_owned(),
        None => error.kind().to_string(),
    }
}

/// What kind of error the template engine takes it for says nothing to whoever wrote the template.
fn in_plain_words(says: &str) -> &str {
    says.strip_prefix("invalid operation: ").unwrap_or(says)
}

/// How `outer` leads to what is wrong: it takes in another template, or prints what another one has in a block.
fn step(outer: &minijinja::Error, files: &Files) -> String {
    let (path, _) = file_of(outer, files);
    let place = match outer.line() {
        Some(line) => format!("{}:{line}", path.display()),
        None => path.display().to_string(),
    };
    let taken = outer
        .detail()
        .and_then(|detail| detail.strip_prefix("error in \"")?.strip_suffix('"'));

    match taken {
        Some(taken) => format!("`{taken}` is taken in by {place}"),
        None => format!("`super()` prints it at {place}"),
    }
}

/// The file of the template that `error` is in, and what it has in it.
fn file_of(error: &minijinja::Error, files: &Files) -> (PathBuf, Option<String>) {
    let name = error.name().unwrap_or_default();
    let of_the_site = config().app.resource_path("views");
    let read = |path: PathBuf| {
        let contents = fs::read_to_string(&path).ok();

        (path, contents)
    };
    let Some(path) = within_the_theme(name) else {
        // A page of the site's own. Its name may have dots for the folders.
        let path = if name.ends_with(".html") {
            name.to_owned()
        } else {
            format!("{}.html", name.replace('.', "/"))
        };

        return if is_plain(&path) {
            read(of_the_site.join(path))
        } else {
            (name.into(), None)
        };
    };
    if !is_plain(path) {
        return (name.into(), None);
    }
    let in_its_place = of_the_site.join("vendor").join(THEME).join(path);
    if in_its_place.is_file() {
        return read(in_its_place);
    }
    if let Some(own) = files.of_the_site(path) {
        return (in_its_place, String::from_utf8(own.to_vec()).ok());
    }

    (files.path(path), text_of(files, path))
}

/// What the file at `path` of the theme has in it.
fn text_of(files: &Files, path: &str) -> Option<String> {
    String::from_utf8(files.read(path)?.into_owned()).ok()
}

/// Whether `file`, where a view was made, is one of this package: then it says nothing to anybody else.
fn is_ours(file: &str) -> bool {
    Path::new(file).parent() == Path::new(file!()).parent()
}
