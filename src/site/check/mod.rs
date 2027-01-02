//! Whether a theme draws every page that a site can have: `theme:check`, and the same for the tests of a crate.
//!
//! Every kind of page is drawn with a site that is [made up](made_up), and each page is [judged](judge). What no page gets to
//! is [read](folder) all the same: a name that there isn't stands behind an `if` until the day on which somebody has chosen
//! a logo.

mod folder;
mod judge;
mod made_up;
mod names;
mod samples;
mod template;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use laravel::Application;
use laravel::config::{Config, Env, config};
use laravel::console::{Console, clap};
use laravel::container::{Inject, Registrar};
use laravel::foundation::ServiceProvider;
use laravel::view::minijinja::value::Value;
use laravel::view::{TemplateError, View, view};

use crate::entry::Kind;
use crate::registry::{ContentType, Registry};
use crate::search::Search;
use crate::when::Zone;

use super::address::Addresses;
use super::assets::Assets;
use super::callable::{Wrong, function};
use super::cause::words;
use super::draw::{THEME, in_rounds, template_for};
use super::drawing::{Drawing, Viewer};
use super::engine::Engine;
use super::functions::{for_everybody, with_everything};
use super::in_front::InFront;
use super::public::names_within_the_theme;
use super::theme::{Files, Theme};
use folder::Folder;
use judge::{At, Problem};
use names::{Besides, Listening};
use samples::{Sample, Scene};

/// Check the theme of the site.
///
/// It draws every kind of page with what a real site has sooner or later, and says what is wrong with the theme, each with
/// its file and line. It asks no database.
#[derive(clap::Parser)]
#[command(name = "theme:check")]
pub(crate) struct CheckTheme {}

#[laravel::console::command]
impl CheckTheme {
    async fn handle(self, app: &Application, registry: Inject<Registry>, console: &mut Console) -> laravel::Result<u8> {
        if !registry.site.themed {
            console.error("The site has no theme. `make:theme` makes one, and says where to name it.");
            return Ok(1);
        }
        let engine = laravel::resolve::<Engine>().await?;
        let check = Check::of(&engine.theme, &engine.files, Zone::of_application(), Some(&registry));
        let check = check.map_err(laravel::Error::msg)?;
        let report = check.run().await.map_err(laravel::Error::msg)?;

        for mistake in &report.mistakes {
            console.error(mistake.to_string());
        }
        let in_front = InFront::of(app, &engine.addresses);
        let routes = in_front
            .routes_in_words()
            .map(|routes| format!("what the application answers by itself never reaches the theme: {routes}"));
        let robots = in_front.robots.then(|| {
            "`public/robots.txt` stands in front of the one that the site has with a theme, which tells search engines where \
             the sitemap is"
                .to_owned()
        });
        for note in report.notes.iter().chain(&routes).chain(&robots) {
            console.warn(note);
        }
        if report.mistakes.is_empty() {
            console.success(report.in_short());
            return Ok(0);
        }
        console.error(report.in_short());

        Ok(1)
    }
}

impl Theme {
    /// Draws every kind of page with what a real site has sooner or later, and says what is wrong with the theme: what
    /// `theme:check` does, for the tests of a crate that is a theme.
    ///
    /// ```ignore
    /// #[test]
    /// fn the_theme_draws_every_page() {
    ///     super::theme().check().unwrap();
    /// }
    /// ```
    ///
    /// It needs no application and no database.
    ///
    /// # Errors
    ///
    /// Every mistake, with its file and its line.
    pub fn check(&self) -> Result<(), ThemeMistakes> {
        let theme = self.clone();
        // A test may have a runtime of its own, in which no other can wait.
        let checked = std::thread::spawn(move || in_an_application(&theme)).join();
        let report = match checked {
            Ok(report) => report,
            Err(panicked) => std::panic::resume_unwind(panicked),
        };

        match report {
            Ok(report) if report.mistakes.is_empty() => Ok(()),
            Ok(report) => Err(ThemeMistakes(format!(
                "{}\n\n{}",
                report.in_short(),
                report
                    .mistakes
                    .iter()
                    .map(Mistake::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            ))),
            Err(says) => Err(ThemeMistakes(says)),
        }
    }
}

/// What is wrong with a theme, each with its file and its line: see [`Theme::check`].
pub struct ThemeMistakes(String);

impl fmt::Display for ThemeMistakes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The same text: `unwrap()` prints this one.
impl fmt::Debug for ThemeMistakes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for ThemeMistakes {}

/// Checks `theme` in an application that has nothing else.
fn in_an_application(theme: &Theme) -> Result<Report, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| error.to_string())?;

    runtime.block_on(async {
        let env = Env::from_iter([
            ("APP_DEBUG", "true"),
            ("APP_ENV", "local"),
            ("APP_NAME", "A site"),
            ("APP_URL", "https://www.example.com"),
        ]);
        let provider = OnItsOwn(theme.clone());
        let app = Application::configure()
            .replace_env(env)
            .with_providers(move |providers| {
                providers.add(provider);
            })
            .try_create()
            .map_err(|error| error.to_string())?;
        app.boot().await.map_err(|error| format!("{error:#}"))?;

        let zone = Zone::named("UTC").ok_or("the time zone database has no `UTC`")?;

        app.scope(async || Check::of(theme, &theme.files(true), zone, None)?.run().await)
            .await
    })
}

/// What a theme is drawn with where there is no site.
struct OnItsOwn(Theme);

impl ServiceProvider for OnItsOwn {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.views().namespace(THEME, self.0.embedded());
        app.views().minijinja(names_within_the_theme);
    }
}

/// Something that is wrong with a theme.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Mistake {
    /// The file it is in, as it lies in the folder of the theme.
    file: String,
    line: Option<usize>,
    says: String,
    /// The page it was found on, where one was drawn.
    on: Option<String>,
}

impl Mistake {
    fn in_file(file: &str, line: Option<usize>, says: impl Into<String>) -> Self {
        Self {
            file: file.to_owned(),
            line,
            says: says.into(),
            on: None,
        }
    }

    /// Whether `other` says the same of the same file, on whatever page it was found.
    fn says_what(&self, other: &Self) -> bool {
        self.says == other.says && self.file == other.file
    }

    /// Whether this was read where `failure` ended the drawing of a page.
    fn explains(&self, failure: &Self) -> bool {
        self.says == failure.says || self.file == failure.file && self.line.is_some() && self.line == failure.line
    }
}

impl fmt::Display for Mistake {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.file)?;
        if let Some(line) = self.line {
            write!(formatter, ":{line}")?;
        }
        write!(formatter, ": {}", self.says)?;
        match &self.on {
            Some(on) => write!(formatter, " (on {on})"),
            None => Ok(()),
        }
    }
}

/// What was found.
struct Report {
    theme: String,
    pages: usize,
    mistakes: Vec<Mistake>,
    notes: Vec<String>,
}

impl Report {
    fn in_short(&self) -> String {
        let (theme, pages) = (&self.theme, self.pages);

        match self.mistakes.len() {
            0 => format!("{theme}: {pages} pages were drawn, and nothing is wrong with them."),
            1 => format!("{theme}: {pages} pages were drawn, and one thing is wrong."),
            many => format!("{theme}: {pages} pages were drawn, and {many} things are wrong."),
        }
    }
}

/// A theme while it is checked.
struct Check {
    theme: Theme,
    files: Files,
    folder: Folder,
    zone: Zone,
    /// The types of content of the site besides posts and pages.
    types: Vec<ContentType>,
    /// Those that only the theme knows of: it has templates for them, and the site has no such type.
    types_of_others: Vec<ContentType>,
    /// The search of the site, or one that is made up with the rest: where there is no site, and where the theme has a template
    /// for it.
    search: Option<Search>,
    heard: Arc<OnceLock<Besides>>,
    pages: usize,
    mistakes: Vec<Mistake>,
    /// What a page wasn't drawn for. Reading the file may say better what it was.
    failures: Vec<Mistake>,
    notes: Vec<String>,
}

impl Check {
    /// The check of `theme`, whose files are `files`, for a site in `zone` that has what is in `registry`, or for none.
    fn of(theme: &Theme, files: &Files, zone: Zone, registry: Option<&Registry>) -> Result<Self, String> {
        let folder = files.folder().ok_or(
            "A theme is checked in its folder, and it isn't read there: the folder is gone, or `APP_DEBUG` is off.",
        )?;
        let folder = Folder::read(folder, &config().app.base_path);
        let types: Option<Vec<ContentType>> =
            registry.map(|registry| registry.added().iter().map(|of| ContentType::clone(of)).collect());
        let of_the_theme = types_in(&folder, types.as_deref());
        let has_a_template = folder.templates.contains_key("search.html");
        let search = registry
            .and_then(|registry| registry.search.clone())
            .or_else(|| (registry.is_none() || has_a_template).then(Search::new));
        let (types, types_of_others) = match types {
            Some(types) => (types, of_the_theme),
            None => (of_the_theme, Vec::new()),
        };

        Ok(Self {
            folder,
            theme: theme.clone(),
            files: files.clone(),
            zone,
            types,
            types_of_others,
            search,
            heard: Arc::default(),
            pages: 0,
            mistakes: Vec::new(),
            failures: Vec::new(),
            notes: Vec::new(),
        })
    }

    async fn run(mut self) -> Result<Report, String> {
        let locale = laravel::lang::locale();
        let definition = self.theme.definition(&self.files)?;
        let mut scenes = Scene::all(&self.site(&self.types, self.search.as_ref())?, &locale, &self.zone)?;
        if self.search.is_some() {
            let without = self.site(&self.types, None)?;
            scenes.push(Scene::without_a_search(&without, &locale, &self.zone)?);
        }
        let [first, rest @ ..] = &scenes[..] else {
            return Err("there is nothing to draw the theme with".to_owned());
        };
        let of_others = self.site(&[&self.types[..], &self.types_of_others].concat(), self.search.as_ref())?;
        let of_others = Scene::all(&of_others, &locale, &self.zone)?.swap_remove(0);

        let mut pages: Vec<(&Scene, Sample)> = Vec::new();
        pages.extend(first.every_kind().into_iter().map(|sample| (first, sample)));
        for scene in rest {
            pages.extend(scene.a_few().into_iter().map(|sample| (scene, sample)));
        }
        for of in &self.types_of_others {
            let samples = of_others.of_kind(Kind::own(of.key));
            pages.extend(samples.into_iter().map(|sample| (&of_others, sample)));
        }
        for template in self.folder.templates.keys() {
            // A type that only the theme knows of has no page on this site.
            let here = first.reached_by(template, &definition);
            let scene = if here.is_empty() { &of_others } else { first };
            let samples = if here.is_empty() {
                of_others.reached_by(template, &definition)
            } else {
                here
            };
            pages.extend(samples.into_iter().map(|sample| (scene, sample)));
        }
        // The last, so that a mistake of every list is said of one that every site has.
        pages.extend(first.a_search().into_iter().map(|sample| (first, sample)));
        let mut taken: BTreeSet<String> = BTreeSet::new();
        for (scene, sample) in pages {
            match template_for(&sample.page) {
                Ok(template) => {
                    let template = template.trim_start_matches(THEME).trim_start_matches("::").to_owned();
                    self.draw(scene, sample, &template).await;
                    taken.insert(template);
                }
                Err(error) => self
                    .mistakes
                    .push(Mistake::in_file("index.html", None, error.to_string())),
            }
        }
        // A page of the site's own begins with one of these.
        let frames: Vec<String> = self.folder.frames().into_iter().map(str::to_owned).collect();
        for frame in &frames {
            self.draw(first, first.own(), frame).await;
        }

        self.read(first).await.map_err(|error| format!("{error:#}"))?;
        self.note(&taken, &definition);

        Ok(Report {
            theme: self.theme.name(&definition),
            pages: self.pages,
            mistakes: self.mistakes,
            notes: self.notes,
        })
    }

    /// The site that the theme is drawn for, with these `types` besides posts and pages, and with this `search`.
    fn site(&self, types: &[ContentType], search: Option<&Search>) -> Result<Arc<Engine>, String> {
        let mut registry = Registry::default();
        for of in types {
            registry.add(of.clone());
        }
        registry.search = search.cloned();
        let config = config();
        let addresses = Addresses::of(&config, &registry)?;

        Ok(Arc::new(Engine {
            theme: self.theme.clone(),
            files: self.files.clone(),
            assets: Assets::of(self.files.clone()),
            types: registry
                .types()
                .iter()
                .filter(|of| addresses.shows(of.kind))
                .cloned()
                .collect(),
            addresses,
            names: Arc::new(|_| Box::pin(async { Ok(BTreeMap::new()) })),
            places: Vec::new(),
            menu_places: Vec::new(),
            session: String::new(),
            scripts: true,
            name: config.app.name.clone(),
        }))
    }

    /// Draws `sample` with `template`, and notes what is wrong with it.
    async fn draw(&mut self, scene: &Scene, sample: Sample, template: &str) {
        self.pages += 1;
        let on = format!("{}{}", sample.called, scene.called);
        let drawing = Drawing::new(Arc::clone(&scene.facts), sample.page, sample.viewer);
        let view = with_everything(for_everybody(view(format!("{THEME}::{template}"), ())), &drawing);
        let view = self.with_places(view, &drawing);

        match in_rounds(&view, &drawing).await {
            Ok(html) => {
                for Problem {
                    at,
                    says,
                    tag,
                    is_a_note,
                } in judge::problems(&html, &drawing.page, scene, template)
                {
                    let (file, line) = self.place_of(at, template);
                    let mistake = Mistake {
                        on: Some(tag.map_or_else(|| on.clone(), |tag| format!("{on}: `{tag}`"))),
                        ..Mistake::in_file(&file, line, says)
                    };
                    if is_a_note {
                        add(&mut self.notes, mistake.to_string(), |there, note| there == note);
                    } else {
                        add(&mut self.mistakes, mistake, Mistake::says_what);
                    }
                }
            }
            Err(error) => {
                let mistake = Mistake {
                    on: Some(on),
                    ..self.located(&error, &drawing, template)
                };
                add(&mut self.failures, mistake, Mistake::says_what);
            }
        }
    }

    /// `view` with what the check has at the four places in the stead of what the packages of a site put there.
    fn with_places(&self, view: View, drawing: &Arc<Drawing>) -> View {
        let used = |words: fn(&template::Template) -> Vec<template::Word<'_>>| {
            let words = self.folder.templates.values().flat_map(words);

            Arc::new(words.map(|word| word.says.into_owned()).collect())
        };
        let printing = |name: &'static str, written: &'static str, html: String| {
            function(name, written, &drawing.said, move |given| {
                if given.is_empty() {
                    Ok(Value::from_safe_string(html.clone()))
                } else {
                    Err(Wrong::Written)
                }
            })
        };
        let element = |name: &str| format!("<{name}></{name}>");
        // Around nothing, there is nothing.
        let around = |name: &str| drawing.page.entry.as_ref().map_or_else(String::new, |_| element(name));
        let (_, head) = printing(
            "head",
            "`head()`",
            format!("<title>A page</title>{}", element(judge::HEAD)),
        );
        let head = Listening {
            head,
            filters: used(template::Template::filters),
            tests: used(template::Template::tests),
            heard: Arc::clone(&self.heard),
        };

        [
            ("head", Value::from_object(head)),
            printing("foot", "`foot()`", element(judge::FOOT)),
            printing("before_entry", "`before_entry()`", around(judge::BEFORE)),
            printing("after_entry", "`after_entry()`", around(judge::AFTER)),
        ]
        .into_iter()
        .fold(view, |view, (name, value)| view.with_value(name, value))
    }

    /// The file that a problem of a page is in, which `template` drew, and the line where there is one.
    fn place_of(&self, at: At, template: &str) -> (String, Option<usize>) {
        let all = || self.folder.taken_by(template).into_iter();
        let found = match at {
            At::Template => None,
            At::Frame => self
                .folder
                .frames_of(template)
                .last()
                .map(|frame| (frame.path.clone(), None)),
            At::Printing(chain) => all().find_map(|file| Some((file.path.clone(), Some(file.line_of(chain)?)))),
            At::Calling(name) => all().find_map(|file| Some((file.path.clone(), Some(file.calls(name).last()?.line)))),
            At::PrintingAsItIs(part) => all()
                .find_map(|file| Some((file.path.clone(), Some(file.line_printed_as_it_is(Some(part))?))))
                .or_else(|| all().find_map(|file| Some((file.path.clone(), Some(file.line_printed_as_it_is(None)?))))),
            At::WithoutQuotes(part) => {
                all().find_map(|file| Some((file.path.clone(), Some(file.line_without_quotes(part)?))))
            }
            At::LinkingAnItem => all().find_map(|file| Some((file.path.clone(), Some(file.line_linking_an_item()?)))),
        };

        found.unwrap_or_else(|| {
            let file = self.folder.templates.get(template);

            (file.map_or_else(|| template.to_owned(), |file| file.path.clone()), None)
        })
    }

    /// What `error` says, in which `template` ended as it drew `drawing`, and of which file and line.
    fn located(&self, error: &laravel::Error, drawing: &Arc<Drawing>, template: &str) -> Mistake {
        let (file, _) = self.place_of(At::Template, template);
        let Some(at) = error.downcast_ref::<TemplateError>() else {
            return Mistake::in_file(&file, None, format!("{error:#}"));
        };
        // Where a function stands without its brackets, the engine draws on, and ends in something else or in nothing.
        let first = error.to_string();
        if first != at.to_string() {
            return Mistake::in_file(&file, None, first);
        }
        let file = self.called(at.path());
        let written = self.folder.templates.values().find(|there| there.path == file);
        let not_here = written
            .zip(at.line_number())
            .and_then(|(written, line)| names::not_on(drawing, &written.names_on(line)));
        let says = match not_here {
            Some(name) => format!(
                "there is no `{name}` on this page. Where a template is for other pages too, ask first: `{{% if {name} %}}`"
            ),
            None => words(at),
        };

        Mistake::in_file(&file, at.line_number(), says)
    }

    /// The file at `path` as a message names it: from the theme's folder, or from that of the site.
    fn called(&self, path: &Path) -> String {
        let within = self.files.folder().and_then(|folder| path.strip_prefix(folder).ok());
        let within = within.or_else(|| path.strip_prefix(&config().app.base_path).ok());

        within.unwrap_or(path).to_string_lossy().into_owned()
    }

    /// What is wrong in the files themselves, whether a page gets there or not.
    async fn read(&mut self, scene: &Scene) -> laravel::Result<()> {
        let folder = &self.folder;
        let pages: Vec<Arc<Drawing>> = scene
            .a_few()
            .into_iter()
            .map(|sample| Drawing::new(Arc::clone(&scene.facts), sample.page, Viewer::Everybody))
            .collect();
        let exists = |name: &str| {
            if name.contains("::") {
                laravel::view::exists(name)
            } else {
                folder.templates.contains_key(name)
            }
        };
        let mut found = folder.unreadable.clone();
        found.extend(folder.misspelled());
        found.extend(folder.missing(&self.files, exists));
        found.extend(names::unknown(folder, &pages, self.heard.get()).await?);
        // Each of these ends a page that gets there, and the engine has fewer words for it.
        self.failures
            .retain(|failure| !found.iter().any(|read| read.explains(failure)));
        found.extend(folder.pictures_without_words());
        found.extend(folder.wrong_dates(&self.files, &self.zone));
        self.mistakes.append(&mut self.failures);
        self.mistakes.append(&mut found);
        self.mistakes.sort();
        self.mistakes.dedup();

        Ok(())
    }

    /// What is worth knowing and no mistake.
    fn note(&mut self, taken: &BTreeSet<String>, definition: &super::definition::Definition) {
        let (named, makes_a_name) = self.folder.named_by_others();
        for (name, template) in &self.folder.templates {
            let is_used = taken.contains(name) || named.contains(name) || definition.templates.has(name);
            if !is_used && !makes_a_name {
                self.notes.push(format!(
                    "{}: no page takes this template, and no other names it",
                    template.path
                ));
            }
        }
        for of in &self.types_of_others {
            self.notes.push(format!(
                "the theme has templates for the type of content `{}`, and this site has none of that name",
                of.key
            ));
        }
        let left_over = self.folder.words_left_over(self.search.is_some());
        self.notes.extend(left_over);
    }
}

/// Adds `one` to `all`, unless one that is the same is there.
fn add<T>(all: &mut Vec<T>, one: T, is_the_same: impl Fn(&T, &T) -> bool) {
    if !all.iter().any(|there| is_the_same(there, &one)) {
        all.push(one);
    }
}

/// The types of content that the theme in `folder` has templates for and that aren't among those of a site: `docs` for
/// `single-docs.html`. Without a site, those that it lists are there too. The entries of one stand under each other where the
/// theme asks for what is below one of them.
fn types_in(folder: &Folder, of_the_site: Option<&[ContentType]>) -> Vec<ContentType> {
    let mut keys: BTreeSet<String> = BTreeSet::new();
    for name in folder.templates.keys() {
        let name = name.strip_suffix(".html").unwrap_or(name);
        let of_an_entry = name.strip_prefix("single-").and_then(|rest| rest.split('-').next());
        let of_all = name.strip_prefix("archive-");
        keys.extend(of_an_entry.into_iter().chain(of_all).map(str::to_owned));
    }
    let lists = || folder.templates.values().flat_map(|template| template.calls("latest"));
    if of_the_site.is_none() {
        keys.extend(lists().filter_map(|list| list.named("type").map(str::to_owned)));
    }
    let is_there =
        |key: &str| matches!(key, "post" | "page") || of_the_site.unwrap_or_default().iter().any(|of| of.key == key);

    keys.into_iter()
        .filter(|key| !is_there(key))
        .filter_map(|key| {
            let its = |name: &str| {
                let of_an_entry = name.strip_prefix("single-");

                name == format!("archive-{key}.html")
                    || of_an_entry.is_some_and(|rest| rest.split(['-', '.']).next() == Some(&*key))
            };
            let asks_for_the_tree = folder.templates.keys().filter(|name| its(name)).any(|name| {
                let taken = folder.taken_by(name);

                taken.iter().any(|template| {
                    let chains = ["here.tree", "entry.children"];
                    let mut lists = template.calls("latest").into_iter();

                    chains.iter().any(|chain| template.line_of(chain).is_some())
                        || lists.any(|list| list.has("parent") && list.named("type").is_none())
                })
            });
            let is_asked_below = lists().any(|list| list.has("parent") && list.named("type") == Some(&*key));

            a_type(&key, asks_for_the_tree || is_asked_below)
        })
        .collect()
}

/// A type of content with the key `key`. Nothing where no type can be called so.
fn a_type(key: &str, is_nested: bool) -> Option<ContentType> {
    let mut registry = Registry::default();
    // A type's key is written in the program. This one is known to a command that ends, and to a test.
    let key: &'static str = Box::leak(key.to_owned().into_boxed_str());
    let of = ContentType::new(key, key);
    let of = if is_nested {
        of.nested().at(format!("/{key}/{{path}}"))
    } else {
        of.at(format!("/{key}/{{slug}}"))
    };

    registry.add(of.clone()).map(|_| of)
}

#[cfg(test)]
mod tests {
    use super::template::Template;
    use super::*;

    #[test]
    fn a_type_is_nested_where_the_theme_asks_for_what_is_below_its_entries() {
        for (path, source, nested) in [
            ("single-docs.html", "{{ entry.title }}", false),
            ("single-docs.html", "{{ entry.children }}", true),
            ("archive-docs.html", "{{ here.tree }}", true),
            ("single-docs.html", "{{ latest(3, parent=entry) }}", true),
            (
                "single-docs.html",
                "{{ latest(3, type=\"page\", parent=entry) }}",
                false,
            ),
            ("index.html", "{{ latest(3, type=\"docs\") }}", false),
            ("index.html", "{{ latest(3, type=\"docs\", parent=entry) }}", true),
        ] {
            let mut folder = Folder::default();
            folder.templates.insert(path.to_owned(), Template::read(path, source));
            let types = types_in(&folder, None);
            let found: Vec<(&str, bool)> = types.iter().map(|of| (of.key, of.nested)).collect();

            assert_eq!(found, [("docs", nested)], "{path}: {source}");
        }
    }
}
