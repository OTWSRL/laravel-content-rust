//! Every kind of page that a site can have, and what somebody may have chosen for the site, each with what is awkward in it.

use std::collections::BTreeMap;
use std::sync::Arc;

use laravel::time::ToSpan;

use crate::entry::Kind;
use crate::reading::Term;
use crate::term::TermKind;
use crate::when::Zone;

use super::super::address::{FRONT, page_of};
use super::super::definition::{Definition, SettingKind};
use super::super::drawing::Viewer;
use super::super::engine::Engine;
use super::super::facts::{Chosen, Facts, Read, Settings};
use super::super::page::{Listed, Page, What};
use super::super::searching::{self, Sought};
use super::super::words::Words;
use super::made_up::{Has, LOGO, MANY, Made, MadeUp, category, tag};

/// A page to draw.
pub(super) struct Sample {
    pub(super) page: Page,
    pub(super) viewer: Viewer,
    /// What a person calls it: "a post with no title, no text and no picture".
    pub(super) called: String,
}

impl Sample {
    fn of(page: Page, called: impl Into<String>) -> Self {
        Self {
            page,
            viewer: Viewer::Everybody,
            called: called.into(),
        }
    }
}

/// The site as it is made up once: what is on it, and what was chosen for it.
pub(super) struct Scene {
    pub(super) facts: Arc<Facts>,
    made: Arc<MadeUp>,
    /// What is said of it behind a page: ", with every setting filled in".
    pub(super) called: &'static str,
}

/// A language that is written from right to left.
const FROM_THE_RIGHT: &str = "ar";

impl Scene {
    fn of(
        (engine, zone): (&Arc<Engine>, &Zone),
        (made, locale, settings): (&Arc<MadeUp>, &str, Settings),
        called: &'static str,
    ) -> Result<Self, String> {
        let now = laravel::now().timestamp();
        let chosen = |id: Option<i64>| {
            let page = made.of_kind(Kind::Page).iter().find(|made| Some(made.brief.id) == id)?;

            Some(Chosen {
                id: page.brief.id,
                title: page.brief.title.clone(),
                path: page.path().to_owned(),
            })
        };
        let facts = Facts {
            engine: Arc::clone(engine),
            source: Arc::<MadeUp>::clone(made),
            front: chosen(settings.front_page),
            posts: chosen(settings.posts_page),
            settings,
            definition: engine.theme.definition(&engine.files)?,
            words: Arc::new(Words::of(&engine.files, locale)?),
            locale: locale.to_owned(),
            zone: zone.clone(),
            now,
            mark: 0,
            until: now.saturating_add(1.hour()).unwrap_or(now),
            read: Read::default(),
            numbers: Arc::default(),
        };

        Ok(Self {
            facts: Arc::new(facts),
            made: Arc::clone(made),
            called,
        })
    }

    /// The site of `engine`, which has no search, where others have one.
    pub(super) fn without_a_search(engine: &Arc<Engine>, locale: &str, zone: &Zone) -> Result<Self, String> {
        let made = MadeUp::of(&engine.types, MANY, laravel::now().timestamp());

        Self::of(
            (engine, zone),
            (&Arc::new(made), locale, Settings::default()),
            ", on a site without a search",
        )
    }

    /// The site as it is before anybody has chosen anything, and then with whatever somebody can choose.
    pub(super) fn all(engine: &Arc<Engine>, locale: &str, zone: &Zone) -> Result<Vec<Self>, String> {
        let site = (engine, zone);
        let now = laravel::now().timestamp();
        let full = Arc::new(MadeUp::of(&engine.types, MANY, now));
        let empty = Arc::new(MadeUp::of(&engine.types, 0, now));
        let definition = engine.theme.definition(&engine.files)?;
        let pages = full.of_kind(Kind::Page);
        let with_a_front = Settings {
            front_page: pages.first().map(|page| page.brief.id),
            posts_page: pages.last().map(|page| page.brief.id),
            ..Settings::default()
        };
        let mut scenes = vec![
            Self::of(site, (&full, locale, Settings::default()), "")?,
            Self::of(
                site,
                (&full, locale, with_a_front),
                ", where the front page and the posts have a page each",
            )?,
            Self::of(
                site,
                (&full, locale, filled_in(&definition)),
                ", with every setting filled in",
            )?,
            Self::of(
                site,
                (
                    &full,
                    locale,
                    Settings {
                        has_menus: true,
                        ..Settings::default()
                    },
                ),
                ", with a menu at each place",
            )?,
            Self::of(
                site,
                (&full, FROM_THE_RIGHT, Settings::default()),
                ", on a site in Arabic",
            )?,
            Self::of(
                site,
                (&empty, locale, Settings::default()),
                ", on a site that has nothing yet",
            )?,
        ];
        if !definition.settings.is_empty() {
            let settings = emptied(&definition);
            scenes.push(Self::of(site, (&full, locale, settings), ", with every setting empty")?);
        }
        for theme in choices(&definition) {
            let settings = Settings {
                theme,
                ..Settings::default()
            };
            scenes.push(Self::of(
                site,
                (&full, locale, settings),
                ", with another choice for a setting",
            )?);
        }

        Ok(scenes)
    }

    /// The pages that show what is chosen for a site: one of each sort.
    pub(super) fn a_few(&self) -> Vec<Sample> {
        let (latest, called) = self.the_front();
        let mut samples = vec![Sample::of(latest, called), Sample::of(Page::nothing(), NOTHING)];
        samples.extend(self.posts_page());
        for kind in [Kind::Post, Kind::Page] {
            let entries = self.made.of_kind(kind).iter();
            samples.extend(
                entries
                    .filter(|made| made.has == Has::Everything)
                    .map(|made| self.an_entry(made)),
            );
        }
        samples.extend(self.term(&category(0).0).into_iter().take(1));
        samples.extend(self.a_search().into_iter().take(1));

        samples
    }

    /// Every kind of page that the types of this site have, in each of its states.
    pub(super) fn every_kind(&self) -> Vec<Sample> {
        let posts = self.made.of_kind(Kind::Post);
        let mut samples = self.list(
            &Page::of(What::Front, String::new()),
            FRONT,
            ("the front page with the latest posts", posts),
        );
        samples.push(Sample::of(Page::nothing(), NOTHING));
        for term in [category(0).0, category(2).0, tag(0)] {
            samples.extend(self.term(&term));
        }
        for of in &self.facts.engine.types {
            samples.extend(self.of_kind(of.kind));
        }
        samples.extend(self.seen_by_an_editor());

        samples
    }

    /// The page of the search: with what was found, each with the piece around the words, with nothing, before anybody has
    /// looked for anything, and where there are too many searches at the moment. None where the site has no search.
    pub(super) fn a_search(&self) -> Vec<Sample> {
        let Some(at) = self.facts.engine.addresses.search() else {
            return Vec::new();
        };
        let posts = self.made.of_kind(Kind::Post);
        let sought = Sought {
            text: LOOKED_FOR.to_owned(),
            pieces: posts.iter().map(|made| (made.brief.id, made.found())).collect(),
            ..Sought::default()
        };
        let alone = Sought {
            kind: Some(Kind::Post),
            ..sought.clone()
        };
        let busy = Sought {
            busy: true,
            ..sought.clone()
        };
        let found = searching::of_it(at, sought, Listed::default());
        let mut samples = self.list(&found, &found.url, ("what a search found", posts));
        let called = [
            (
                Sought::default(),
                "the page of the search before anybody looks for anything",
            ),
            (alone, "a search in the posts alone that found nothing"),
            (busy, "a search while there are too many others"),
        ];
        samples.extend(called.map(|(sought, called)| {
            let page = searching::of_it(at, sought, Listed::default());

            Sample::of(self.part(&page, &page.url, (1, &[])), called)
        }));

        samples
    }

    /// The pages of a type: each of its entries that is another than the others, and the list of all where it has one.
    pub(super) fn of_kind(&self, kind: Kind) -> Vec<Sample> {
        let entries = self.made.of_kind(kind);
        let mut samples: Vec<Sample> = Vec::new();
        for (place, made) in entries.iter().enumerate() {
            let is_the_last = place + 1 == entries.len();
            if is_the_last || place < 6 {
                samples.push(self.an_entry(made));
            }
        }
        let of = self.facts.engine.types.iter().find(|of| of.kind == kind);
        if let (Some(of), Some(list)) = (of, self.facts.engine.addresses.list(kind)) {
            samples.extend(self.list(
                &Page::of(What::Archive(of.clone()), String::new()),
                list,
                (&format!("the list of all `{}`", kind.name()), entries),
            ));
        }

        samples
    }

    /// The page that `template` is for and that no other sample reaches: that of one entry, of one category, or one that it
    /// was chosen for. Nothing where it is the template of a whole kind.
    pub(super) fn reached_by(&self, template: &str, definition: &Definition) -> Vec<Sample> {
        let name = template.strip_suffix(".html").unwrap_or(template);
        let with_everything = |kind: Kind| {
            self.made
                .of_kind(kind)
                .iter()
                .find(|made| made.has == Has::Everything)
                .cloned()
        };
        if definition.templates.has(template) {
            return [Has::Everything, Has::Nothing, Has::TooMuch]
                .into_iter()
                .filter_map(|has| self.made.of_kind(Kind::Page).iter().find(|made| made.has == has))
                .map(|made| {
                    let mut sample = self.an_entry(made);
                    sample.page.template = Some(template.to_owned());
                    sample.called.push_str(" and this template");

                    sample
                })
                .collect();
        }
        if let Some(slug) = name.strip_prefix("page-") {
            return with_everything(Kind::Page)
                .map(|made| self.an_entry(&made.called(slug)))
                .into_iter()
                .collect();
        }
        if let Some((kind, slug)) = name.strip_prefix("single-").and_then(|rest| rest.split_once('-')) {
            return Kind::named(kind)
                .and_then(with_everything)
                .map(|made| self.an_entry(&made.called(slug)))
                .into_iter()
                .collect();
        }
        let of_a_term = [("category-", category(0).0), ("tag-", tag(0))];
        for (begins, term) in of_a_term {
            if let Some(slug) = name.strip_prefix(begins) {
                let term = Term {
                    slug: slug.to_owned(),
                    ..term
                };

                return self.term(&term).into_iter().take(1).collect();
            }
        }

        Vec::new()
    }

    /// The address of every entry that the list on `page` goes through, on whichever page of it.
    pub(super) fn addresses_listed(&self, page: &Page) -> Vec<String> {
        let kind = match &page.what {
            What::Archive(of) => of.kind,
            _ => Kind::Post,
        };

        self.made
            .of_kind(kind)
            .iter()
            .map(|made| made.listed(&self.facts).url)
            .collect()
    }

    /// A page of the site's own in the frame of the theme.
    pub(super) fn own(&self) -> Sample {
        let page = Page {
            title: Some("Contact <x-title>".to_owned()),
            ..Page::of(What::Own, "/contact".to_owned())
        };

        Sample::of(page, "a page of the site's own")
    }

    /// The front page as visitors find it here.
    fn the_front(&self) -> (Page, String) {
        let pages = self.made.of_kind(Kind::Page);
        let chosen = self.facts.front.as_ref();
        if let Some(front) = chosen.and_then(|front| pages.iter().find(|made| made.brief.id == front.id)) {
            return (self.page_of(front, What::Front), "the front page".to_owned());
        }
        let posts = self.made.of_kind(Kind::Post);
        let list = self.part(&Page::of(What::Front, String::new()), FRONT, (1, posts));

        (list, "the front page with the latest posts".to_owned())
    }

    /// The list of posts, where it has a page of its own.
    fn posts_page(&self) -> Option<Sample> {
        let posts = self.facts.posts.as_ref()?;
        let page = Page {
            title: Some(posts.title.clone()),
            ..Page::of(What::Posts, String::new())
        };
        let address = self.facts.posts_url()?;

        Some(Sample::of(
            self.part(&page, &address, (1, self.made.of_kind(Kind::Post))),
            "the page with the posts",
        ))
    }

    fn page_of(&self, made: &Made, what: What) -> Page {
        Page {
            title: Some(made.brief.title.clone()),
            entry: Some(made.shown()),
            ..Page::of(what, made.listed(&self.facts).url)
        }
    }

    fn an_entry(&self, made: &Made) -> Sample {
        let kind = match made.brief.kind {
            Kind::Post => "a post".to_owned(),
            Kind::Page => "a page".to_owned(),
            other => format!("an entry of the type `{}`", other.name()),
        };
        let below = made.brief.parent_id.map_or("", |_| ", below another");

        Sample::of(
            self.page_of(made, What::Entry),
            format!("{kind}{}{below}", made.has.in_words()),
        )
    }

    fn term(&self, term: &Term) -> Vec<Sample> {
        let called = match (term.kind, term.parent_id) {
            (TermKind::Tag, _) => "a tag",
            (TermKind::Category, None) => "a category",
            (TermKind::Category, Some(_)) => "a category below another",
        };
        let Some(address) = self.facts.engine.addresses.term(term.kind, &term.slug) else {
            return Vec::new();
        };
        let page = Page {
            title: Some(term.name.clone()),
            term: Some(term.clone()),
            ..Page::of(What::Term, String::new())
        };

        self.list(&page, &address, (called, self.made.of_kind(Kind::Post)))
    }

    /// The pages of the list at `address`: each of three, one that has a single entry, and one that has none.
    fn list(&self, page: &Page, address: &str, (called, of): (&str, &[Made])) -> Vec<Sample> {
        let mut samples: Vec<Sample> = [(1, ""), (2, ", its second page"), (3, ", its last page")]
            .into_iter()
            .filter(|_| of.len() == MANY)
            .map(|(number, which)| Sample::of(self.part(page, address, (number, of)), format!("{called}{which}")))
            .collect();
        for (many, which) in [(1, ", with one entry"), (0, ", with nothing in it")] {
            if let Some(of) = of.get(..many) {
                samples.push(Sample::of(
                    self.part(page, address, (1, of)),
                    format!("{called}{which}"),
                ));
            }
        }

        samples
    }

    /// Page `number` of the list of `all`.
    fn part(&self, page: &Page, address: &str, (number, all): (u64, &[Made])) -> Page {
        let each = self.facts.settings.per_page;
        let total = all.len() as u64;
        let entries = all
            .iter()
            .skip(usize::try_from((number - 1) * each).unwrap_or(usize::MAX))
            .take(usize::try_from(each).unwrap_or(usize::MAX))
            .map(|made| made.listed(&self.facts))
            .collect();

        Page {
            url: page_of(address, number),
            list: Some(Listed {
                entries,
                number,
                last: Listed::pages(total, each),
                total,
            }),
            ..page.clone()
        }
    }

    /// What is shown to somebody who may edit it, and what a preview is.
    fn seen_by_an_editor(&self) -> Vec<Sample> {
        let mut samples = Vec::new();
        for kind in [Kind::Post, Kind::Page] {
            let Some(made) = self.made.of_kind(kind).first() else {
                continue;
            };
            let Sample { page, called, .. } = self.an_entry(made);
            let form = format!("/admin/{}/{}/edit", kind.screen(), made.brief.id);
            samples.push(Sample {
                page: page.clone(),
                viewer: Viewer::Editor(BTreeMap::from([(made.brief.id, form)])),
                called: format!("{called}, for somebody who may edit it"),
            });
            samples.push(Sample {
                // A draft has no address.
                page: Page {
                    url: String::new(),
                    ..page
                },
                viewer: Viewer::Writer,
                called: format!("the preview of {called}"),
            });
        }

        samples
    }
}

const NOTHING: &str = "an address where nothing is";

/// What somebody looks for.
const LOOKED_FOR: &str = "\"warm\" & <x-search>";

/// What is typed for a text of a theme.
const TYPED: &str = "Fish & \"chips\" <x-setting>";

/// Everything that can be chosen, filled in with what is awkward.
fn filled_in(definition: &Definition) -> Settings {
    let theme = definition.settings.iter().map(|(name, setting)| {
        let chosen = match &setting.kind {
            SettingKind::Text(_) => TYPED.to_owned(),
            SettingKind::Textarea(_) => format!("{TYPED}\n\nA second line"),
            SettingKind::Select { default, .. } => default.clone(),
            SettingKind::Checkbox(_) => "1".to_owned(),
            SettingKind::Color(_) => "#a1b2c3".to_owned(),
            SettingKind::Image => LOGO.to_string(),
        };

        (name.to_owned(), chosen)
    });

    Settings {
        title: Some("Fish & \"chips\" <x-site>".to_owned()),
        tagline: "It's \"fresh\" <x-tagline>".to_owned(),
        logo: Some(LOGO),
        icon: Some(LOGO),
        theme: theme.collect(),
        ..Settings::default()
    }
}

/// Every text and every picture taken away, and no tick set.
fn emptied(definition: &Definition) -> Settings {
    let theme = definition.settings.iter().filter_map(|(name, setting)| {
        let can_be_empty = !matches!(setting.kind, SettingKind::Select { .. } | SettingKind::Color(_));

        can_be_empty.then(|| (name.to_owned(), String::new()))
    });

    Settings {
        theme: theme.collect(),
        ..Settings::default()
    }
}

/// Every choice that isn't the one a site begins with, each of them once: one for every setting at a time.
fn choices(definition: &Definition) -> Vec<BTreeMap<String, String>> {
    let words = |kind: &SettingKind| match kind {
        SettingKind::Select { choices, default } => choices
            .iter()
            .map(|(word, _)| word.to_owned())
            .filter(|word| word != default)
            .collect(),
        _ => Vec::new(),
    };
    let most = definition
        .settings
        .iter()
        .map(|(_, setting)| words(&setting.kind).len())
        .max()
        .unwrap_or_default();

    (0..most)
        .map(|nth| {
            definition
                .settings
                .iter()
                .filter_map(|(name, setting)| {
                    let words = words(&setting.kind);

                    Some((name.to_owned(), words.get(nth).or_else(|| words.last())?.clone()))
                })
                .collect()
        })
        .collect()
}
