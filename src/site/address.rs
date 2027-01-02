//! Where everything is on the site: the address of an entry, of a category and of a list, and what an address may mean.

use laravel::config::Config;
use otwdesign_admin::SiteAddress;
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};

use crate::config::ContentConfig;
use crate::entry::Kind;
use crate::on_site::in_the_log;
use crate::registry::Registry;
use crate::term::TermKind;

use super::page::last_part;

pub(crate) const FRONT: &str = "/";
pub(crate) const FEED: &str = "/feed";
pub(crate) const SITEMAP: &str = "/sitemap.xml";
pub(crate) const ROBOTS: &str = "/robots.txt";

/// A file that the site answers with by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum File {
    Feed,
    /// The sitemap, or one of its parts, by its number.
    Sitemap(Option<u64>),
    Robots,
}

impl File {
    /// The file at `path`, which comes before any page of that name.
    pub(crate) fn at(path: &str) -> Option<Self> {
        match path {
            FEED => Some(Self::Feed),
            SITEMAP => Some(Self::Sitemap(None)),
            ROBOTS => Some(Self::Robots),
            _ => {
                let number = path.strip_prefix("/sitemap-")?.strip_suffix(".xml")?;

                number_in(number).map(|number| Self::Sitemap(Some(number)))
            }
        }
    }
}

/// The address of a part of the sitemap.
pub(crate) fn sitemap_at(number: usize) -> String {
    format!("/sitemap-{number}.xml")
}

/// Where posts, pages, categories and tags are on a site with a theme that says nothing else.
const POSTS: &str = "/blog/{slug}";
const PAGES: &str = "/{path}";
const CATEGORIES: &str = "/category/{slug}";
const TAGS: &str = "/tag/{slug}";

/// Where entries of `kind` are on a site with a theme that says nothing of it.
pub(crate) fn usual(kind: Kind) -> Option<SiteAddress> {
    match kind {
        Kind::Post => SiteAddress::new(POSTS).ok(),
        Kind::Page => SiteAddress::new(PAGES).ok(),
        // A type that was added says itself where its entries are.
        Kind::Own(_) => None,
    }
}

/// The longest address anything is looked for at, in bytes. The longest there is has ten slugs of 200 letters, each of
/// which takes three bytes more where it isn't a plain one.
const LONGEST: usize = 8_000;

/// Where the things of one sort are, each under a name of its own.
#[derive(Debug, Clone)]
struct Where {
    address: SiteAddress,
    /// What stands before the name and behind it, where this application is what answers there.
    here: Option<(String, String)>,
}

impl Where {
    /// What `written` says, for an application whose own address begins with `origin`.
    fn of(written: &str, origin: &str) -> Result<Self, String> {
        let whole = SiteAddress::new(written)?;
        let path = written.strip_prefix(origin).filter(|path| path.starts_with('/'));
        let Some(path) = (if written.starts_with('/') { Some(written) } else { path }) else {
            return Ok(Self {
                address: whole,
                here: None,
            });
        };
        let mark = if whole.takes_a_path() { "{path}" } else { "{slug}" };
        let (before, after) = path.split_once(mark).unwrap_or((path, ""));

        Ok(Self {
            address: SiteAddress::new(path)?,
            here: Some((decoded(before)?, decoded(after)?)),
        })
    }

    /// The name that `path`, decoded, has here.
    fn name_in<'a>(&self, path: &'a str) -> Option<&'a str> {
        let (before, after) = self.here.as_ref()?;
        let name = path.strip_prefix(before.as_str())?.strip_suffix(after.as_str())?;

        (!name.is_empty() && (self.address.takes_a_path() || !name.contains('/'))).then_some(name)
    }

    /// The list of all there is here: `/docs` for what is at `/docs/{path}`.
    fn list(&self) -> Option<&str> {
        let (before, _) = self.here.as_ref()?;

        before.strip_suffix('/').filter(|list| !list.is_empty())
    }
}

/// A part of a setting, as the addresses of requests are held against it.
fn decoded(part: &str) -> Result<String, String> {
    percent_decode_str(part)
        .decode_utf8()
        .map(Into::into)
        .map_err(|_| format!("has `{part}` in it, which are no letters"))
}

/// Where on this site an address leads, for it to be held against the one of a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum At {
    /// To the page at this path, as it reads.
    Path(String),
    /// To this address, with the question behind its path: every other question may be another page.
    Whole(String),
    /// To another site, or to a place on a page.
    Elsewhere,
}

/// What may be at an address, in the order it is looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Named {
    Term(TermKind, String),
    /// An entry of one of these types, by its path: the slugs of those above it and its own, each as an address writes it.
    Entry(Vec<Kind>, String),
    /// All entries of a type.
    List(Kind),
}

/// Where everything is on this site.
#[derive(Debug, Clone)]
pub(crate) struct Addresses {
    /// Where the application is: `https://www.example.com`.
    origin: String,
    entries: Vec<(Kind, Where)>,
    terms: Vec<(TermKind, Where)>,
    /// The search, where the site has one.
    search: Option<String>,
}

impl Addresses {
    /// Where everything is on the site of an application with these settings and these types of content.
    ///
    /// # Errors
    ///
    /// What is wrong with a setting, for the start.
    pub(crate) fn of(config: &Config, registry: &Registry) -> Result<Self, String> {
        let addresses = Self::of_its_contents(config, registry)?;

        match &registry.search {
            Some(search) => addresses.with_a_search(search.address()),
            None => Ok(addresses),
        }
    }

    /// Where its entries, lists and terms are.
    fn of_its_contents(config: &Config, registry: &Registry) -> Result<Self, String> {
        let added: Vec<(Kind, String)> = registry
            .added()
            .iter()
            .filter_map(|of| Some((of.kind, of.address.as_deref()?.to_owned())))
            .collect();

        Self::new(config.section::<ContentConfig>(), &added, &config.app.url)
    }

    /// The same with the page of a search at `address`.
    ///
    /// # Errors
    ///
    /// What is wrong with that address, for the start.
    fn with_a_search(mut self, address: &str) -> Result<Self, String> {
        let why = |why: &str| Err(format!("the search is at {}, which {why}", in_the_log(address)));
        let is_written = |byte: u8| byte.is_ascii_alphanumeric() || b"/-_.~%".contains(&byte);
        if !address.starts_with('/') || !address.bytes().all(is_written) {
            return why(
                "isn't the path of an address, such as `/search`: it begins with a `/`, and has letters, digits and \
                 `- _ . ~` in it. Any other letter is percent-encoded",
            );
        }
        if address.ends_with('/') || address.contains("//") || plain(address).is_none() {
            return why("has a part without a name in it: write it without the last `/`, and not as `/` alone");
        }
        if File::at(address).is_some() || self.entries.iter().any(|(kind, _)| self.list(*kind) == Some(address)) {
            return why("is the address of something else on the site");
        }
        self.search = Some(address.to_owned());

        Ok(self)
    }

    /// What the settings say, and each type of content with its address, for an application that is at `url`.
    ///
    /// # Errors
    ///
    /// What is wrong with a setting, for the start.
    pub(crate) fn new(settings: &ContentConfig, types: &[(Kind, String)], url: &str) -> Result<Self, String> {
        let origin = origin(url).to_owned();
        let read = |setting: &str, written: &str| {
            Where::of(written, &origin).map_err(|why| format!("{setting} is {}, which {why}", in_the_log(written)))
        };
        let posts = read(
            "CONTENT_POST_ADDRESS",
            settings.post_address.as_deref().unwrap_or(POSTS),
        )?;
        let pages = read(
            "CONTENT_PAGE_ADDRESS",
            settings.page_address.as_deref().unwrap_or(PAGES),
        )?;
        // The lists of posts are where the posts are.
        let beside_the_posts = |list: &str| match posts.here {
            Some(_) => list.to_owned(),
            None => format!(
                "{}{list}",
                self::origin(settings.post_address.as_deref().unwrap_or_default())
            ),
        };
        let list_of = |setting: &str, written: Option<&String>, usual: &str| {
            let found = match written {
                Some(written) => read(setting, written)?,
                None => read(setting, &beside_the_posts(usual))?,
            };
            if found.address.takes_a_path() {
                return Err(format!(
                    "{setting} has `{{path}}` in it, and a category or a tag is found by its own name. Write `{{slug}}` in \
                     its place"
                ));
            }

            Ok(found)
        };
        let categories = list_of(
            "CONTENT_CATEGORY_ADDRESS",
            settings.category_address.as_ref(),
            CATEGORIES,
        )?;
        let tags = list_of("CONTENT_TAG_ADDRESS", settings.tag_address.as_ref(), TAGS)?;
        let mut entries = vec![(Kind::Post, posts)];
        for (kind, written) in types {
            let found = Where::of(written, &origin).map_err(|why| {
                format!(
                    "the type of content `{}` is at {}, which {why}",
                    kind.name(),
                    in_the_log(written)
                )
            })?;
            entries.push((*kind, found));
        }
        // Last, since they may be at every address there is.
        entries.push((Kind::Page, pages));

        Ok(Self {
            origin,
            entries,
            terms: vec![(TermKind::Category, categories), (TermKind::Tag, tags)],
            search: None,
        })
    }

    /// The addresses of a site that has no theme: no more than what was said of each. Nothing is anywhere by itself there, and a
    /// search has no page.
    ///
    /// # Errors
    ///
    /// What is wrong with a setting, for the start.
    pub(crate) fn as_said(config: &Config, registry: &Registry) -> Result<Self, String> {
        let settings = config.section::<ContentConfig>();
        let said = |kind: Kind| settings.address(kind).is_none_or(|(_, written)| written.is_some());
        let Self {
            origin, entries, terms, ..
        } = Self::of_its_contents(config, registry)?;

        Ok(Self {
            origin,
            entries: entries.into_iter().filter(|(kind, _)| said(*kind)).collect(),
            terms: terms
                .into_iter()
                .filter(|(kind, _)| match kind {
                    TermKind::Category => settings.category_address.is_some(),
                    TermKind::Tag => settings.tag_address.is_some(),
                })
                .collect(),
            search: None,
        })
    }

    /// Whether this application is what shows the site. One that says of its posts and of its pages that they are on another
    /// host has the admin and not the site.
    pub(crate) fn is_here(&self) -> bool {
        self.entries.iter().any(|(_, at)| at.here.is_some())
    }

    /// Whether the site has a page for each entry of `kind`.
    pub(crate) fn shows(&self, kind: Kind) -> bool {
        self.entries.iter().any(|(there, _)| *there == kind)
    }

    /// Whether the page of each entry of `kind` is on this application, and not on another host.
    pub(crate) fn is_shown_here(&self, kind: Kind) -> bool {
        self.of_kind(kind).is_some_and(|at| at.here.is_some())
    }

    /// The address of each page and each file that this application shows, with `{}` where a name stands.
    pub(crate) fn patterns(&self) -> Vec<String> {
        let entries = self.entries.iter().map(|(_, at)| at);
        let here = entries.chain(self.terms.iter().map(|(_, at)| at)).filter_map(|at| {
            let (before, after) = at.here.as_ref()?;

            Some(format!("{before}{{}}{after}"))
        });
        let lists = self.entries.iter().filter_map(|(kind, _)| self.list(*kind));

        [FRONT, FEED, SITEMAP, ROBOTS]
            .into_iter()
            .chain(self.search())
            .chain(lists)
            .map(str::to_owned)
            .chain(here)
            .collect()
    }

    fn of_kind(&self, kind: Kind) -> Option<&Where> {
        self.entries.iter().find(|(there, _)| *there == kind).map(|(_, at)| at)
    }

    /// The address of the entry of `kind` with this slug, or this path. Nothing where no address of the site leads to it, as
    /// another program can have stored one: without a slug, or with a `/` in the slug where that is a single part.
    pub(crate) fn entry(&self, kind: Kind, name: &str) -> Option<String> {
        let address = &self.of_kind(kind)?.address;
        // Where the address of a page leaves out what it stands under, its own slug leads to it.
        let name = match kind {
            Kind::Page if !address.takes_a_path() => last_part(name),
            _ => name,
        };
        let is_here = name.split('/').all(is_a_name) && (address.takes_a_path() || !name.contains('/'));

        is_here.then(|| address.of(name)).flatten()
    }

    /// The address of the list of a category or of a tag.
    pub(crate) fn term(&self, kind: TermKind, slug: &str) -> Option<String> {
        self.terms.iter().find(|(there, _)| *there == kind)?.1.address.of(slug)
    }

    /// The address of the list of a type's entries, which a type under a name of its own has: `/docs`. Where several types share
    /// one, the list there is that of the first.
    pub(crate) fn list(&self, kind: Kind) -> Option<&str> {
        let (of, list) = self.list_above(kind)?;

        (of == kind).then_some(list)
    }

    /// The address of the search, where the site has one.
    pub(crate) fn search(&self) -> Option<&str> {
        self.search.as_deref()
    }

    /// The address of the search, where that is what `path`, which is decoded, leads to.
    pub(crate) fn the_search(&self, path: &str) -> Option<&str> {
        self.search().filter(|search| plain(search).as_deref() == Some(path))
    }

    /// The list that stands above the entries of `kind` in their addresses, and the type it is of.
    pub(crate) fn list_above(&self, kind: Kind) -> Option<(Kind, &str)> {
        let mut lists = self.entries.iter().filter_map(|(of, at)| {
            let has_one = !matches!(of, Kind::Post | Kind::Page);

            has_one.then(|| Some((*of, at.list()?))).flatten()
        });
        let (_, above) = lists.clone().find(|(of, _)| *of == kind)?;

        lists.find(|(_, list)| *list == above)
    }

    /// Where on this site `address` leads, which may have the name of the site in front of it.
    pub(crate) fn at(&self, address: &str) -> At {
        let origin = address.get(..self.origin.len());
        let here = match origin.filter(|origin| origin.eq_ignore_ascii_case(&self.origin)) {
            Some(origin) if !origin.is_empty() && origin == address => FRONT,
            Some(origin) => &address[origin.len()..],
            None => address,
        };
        if !here.starts_with('/') || here.starts_with("//") || here.contains('#') {
            return At::Elsewhere;
        }
        if here.contains('?') {
            return At::Whole(here.to_owned());
        }

        plain(here).map_or(At::Elsewhere, At::Path)
    }

    /// The paths of those that stand above the entry of `kind` at `path`, which is decoded, as far as they are in its own
    /// address, from the top down: `/docs/guides` for `/docs/guides/install`. `None` where the addresses of its type were said
    /// with `{slug}` and name an entry alone.
    pub(crate) fn above(&self, kind: Kind, path: &str) -> Option<Vec<String>> {
        let at = self.of_kind(kind).filter(|at| at.address.takes_a_path())?;
        let (before, after) = at.here.as_ref()?;
        let name = at.name_in(path).unwrap_or_default();
        let ends = name.match_indices('/').map(|(end, _)| end);

        Some(ends.map(|end| format!("{before}{}{after}", &name[..end])).collect())
    }

    /// `address` with the name of the site in front of it: what a search engine and a feed are given.
    pub(crate) fn absolute(&self, address: &str) -> String {
        if address.is_empty() || address.starts_with('/') && !address.starts_with("//") {
            format!("{}{address}", self.origin)
        } else {
            address.to_owned()
        }
    }

    /// What may be at `path`, which is decoded: what an address says by itself first, and then a page with that path.
    pub(crate) fn named(&self, path: &str) -> Vec<Named> {
        let mut named = Vec::new();
        for (kind, at) in &self.terms {
            if let Some(slug) = at.name_in(path) {
                named.push(Named::Term(*kind, slug.to_owned()));
            }
        }
        let list = self.entries.iter().find(|(kind, _)| self.list(*kind) == Some(path));
        for (kind, at) in &self.entries {
            let Some(name) = at.name_in(path).map(encoded) else {
                continue;
            };
            // Types that share an address are looked through at once.
            let sharing = named.iter_mut().find_map(|named| match named {
                Named::Entry(kinds, there) if *there == name => Some(kinds),
                _ => None,
            });
            match sharing {
                Some(kinds) => kinds.push(*kind),
                None => named.push(Named::Entry(vec![*kind], name)),
            }
        }
        // Somebody who made a page at the address of a list wants to see it there.
        named.extend(list.map(|(kind, _)| Named::List(*kind)));

        named
    }
}

/// The slugs of `path`, each as an address writes it.
fn encoded(path: &str) -> String {
    let slugs: Vec<String> = path
        .split('/')
        .map(|slug| utf8_percent_encode(slug, NON_ALPHANUMERIC).to_string())
        .collect();

    slugs.join("/")
}

/// What stands before the path of `url`: `https://www.example.com`.
fn origin(url: &str) -> &str {
    let host = url.find("://").map_or(0, |scheme| scheme + 3);
    let end = url[host..].find(['/', '?', '#']).map_or(url.len(), |path| host + path);

    &url[..end]
}

/// The path of a request, decoded and without what makes no difference: a `/` too many, or one at its end. Nothing where no
/// address of the site is so: with bytes that are no letters, a `/` or a control character within a name, or a name of dots.
pub(crate) fn plain(path: &str) -> Option<String> {
    if path.len() > LONGEST {
        return None;
    }
    let mut plain = String::with_capacity(path.len());
    for part in path.split('/').filter(|part| !part.is_empty()) {
        let part = percent_decode_str(part).decode_utf8().ok()?;
        if part.contains('/') || !is_a_name(&part) {
            return None;
        }
        plain.push('/');
        plain.push_str(&part);
    }
    if plain.is_empty() {
        plain.push('/');
    }

    Some(plain)
}

/// Whether something on the site can be called `part`, which stands between two `/` of an address, decoded.
fn is_a_name(part: &str) -> bool {
    !matches!(part, "" | "." | "..") && !part.chars().any(char::is_control)
}

/// The address of page `number` of the list at `list`. The first one is at the list's own.
pub(crate) fn page_of(list: &str, number: u64) -> String {
    let behind = if list.contains('?') { '&' } else { '?' };

    if number <= 1 {
        list.to_owned()
    } else {
        format!("{list}{behind}page={number}")
    }
}

/// The address of a list without the number of its page, which stands last.
pub(crate) fn list_of(url: &str) -> &str {
    let number = url
        .rsplit_once(['?', '&'])
        .filter(|(_, last)| last.starts_with("page="));

    number.map_or(url, |(list, _)| list)
}

/// Which page of a list `query` asks for. `None` where it says something that is no page of any list.
pub(crate) fn page_in(query: Option<&str>) -> Option<u64> {
    let asked = query
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("page="));
    let Some(asked) = asked else {
        return Some(1);
    };

    number_in(asked)
}

/// A number from 1 on, written as the site writes it: `07`, `+7` and `7.0` would be one address more each for one page.
fn number_in(written: &str) -> Option<u64> {
    let plain = written.len() <= 9 && written.bytes().all(|digit| digit.is_ascii_digit()) && !written.starts_with('0');

    plain.then(|| written.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(post: Option<&str>, page: Option<&str>) -> ContentConfig {
        ContentConfig {
            timezone: String::new(),
            locale: "en".to_owned(),
            revisions: "25".to_owned(),
            post_address: post.map(str::to_owned),
            page_address: page.map(str::to_owned),
            category_address: None,
            tag_address: None,
        }
    }

    fn addresses(post: Option<&str>, page: Option<&str>) -> Addresses {
        Addresses::new(&settings(post, page), &[], "https://www.example.com/").unwrap()
    }

    #[test]
    fn a_site_that_says_nothing_has_the_usual_addresses() {
        let site = addresses(None, None);

        assert!(site.is_here());
        assert_eq!(site.entry(Kind::Post, "hello").as_deref(), Some("/blog/hello"));
        assert_eq!(site.entry(Kind::Page, "about/team").as_deref(), Some("/about/team"));
        assert_eq!(site.term(TermKind::Category, "news").as_deref(), Some("/category/news"));
        assert_eq!(site.term(TermKind::Tag, "rust").as_deref(), Some("/tag/rust"));
        assert_eq!(site.absolute("/blog/hello"), "https://www.example.com/blog/hello");
        for lost in ["", ".", "..", "one/two", "/", "a\tb"] {
            assert_eq!(site.entry(Kind::Post, lost).as_deref(), None, "{lost:?}");
        }
        for lost in ["about/", "/team", "about/../team", "about//team", "about/a\u{85}b"] {
            assert_eq!(site.entry(Kind::Page, lost).as_deref(), None, "{lost:?}");
        }
        // Without what it stands under, where the site says so.
        let by_its_slug = addresses(None, Some("/{slug}"));
        assert_eq!(by_its_slug.entry(Kind::Page, "about/team").as_deref(), Some("/team"));
    }

    #[test]
    fn an_address_is_first_what_it_says_and_then_a_page() {
        let site = addresses(None, None);
        let page = |path: &str| Named::Entry(vec![Kind::Page], path.to_owned());

        assert_eq!(
            site.named("/blog/hello"),
            [Named::Entry(vec![Kind::Post], "hello".to_owned()), page("blog/hello")]
        );
        assert_eq!(
            site.named("/category/news"),
            [
                Named::Term(TermKind::Category, "news".to_owned()),
                page("category/news")
            ]
        );
        assert_eq!(site.named("/blog/a/b"), [page("blog/a/b")], "a post is in no folder");
        assert_eq!(site.named("/blog"), [page("blog")]);
        assert_eq!(site.named("/caf\u{e9}"), [page("caf%C3%A9")]);
    }

    #[test]
    fn a_type_has_a_list_where_its_entries_have_a_folder_of_their_own() {
        let (docs, notes) = (Kind::own("docs"), Kind::own("notes"));
        let types = [(docs, "/docs/{path}".to_owned()), (notes, "/note-{slug}".to_owned())];
        let site = Addresses::new(&settings(None, None), &types, "https://www.example.com").unwrap();

        assert_eq!(
            (site.list(docs), site.list(notes), site.list(Kind::Post)),
            (Some("/docs"), None, None)
        );
        assert_eq!(
            site.named("/docs"),
            [Named::Entry(vec![Kind::Page], "docs".to_owned()), Named::List(docs)]
        );
        assert_eq!(
            site.named("/docs/guides/install"),
            [
                Named::Entry(vec![docs], "guides/install".to_owned()),
                Named::Entry(vec![Kind::Page], "docs/guides/install".to_owned())
            ]
        );
        assert_eq!(site.named("/note-one")[0], Named::Entry(vec![notes], "one".to_owned()));
    }

    #[test]
    fn a_search_is_at_an_address_that_nothing_else_has() {
        let docs = [(Kind::own("docs"), "/docs/{path}".to_owned())];
        let with = |address: &str| {
            Addresses::new(&settings(None, None), &docs, "https://www.example.com")
                .and_then(|site| site.with_a_search(address))
        };
        for address in ["/search", "/find", "/docs/find", "/caf%C3%A9", "/a-b_c.d~e"] {
            assert_eq!(with(address).unwrap().search(), Some(address));
        }
        let site = with("/caf%C3%A9").unwrap();
        assert_eq!(site.the_search("/caf\u{e9}"), Some("/caf%C3%A9"));
        assert_eq!(site.the_search("/cafe"), None);
        assert!(site.patterns().contains(&"/caf%C3%A9".to_owned()));
        for (address, why) in [
            ("", "isn't the path of an address"),
            ("search", "isn't the path of an address"),
            ("https://www.example.com/search", "isn't the path of an address"),
            ("/search?s=", "isn't the path of an address"),
            ("/{slug}", "isn't the path of an address"),
            ("/caf\u{e9}", "isn't the path of an address"),
            ("/a\r\nb", "isn't the path of an address"),
            ("/", "a part without a name"),
            ("/search/", "a part without a name"),
            ("//search", "a part without a name"),
            ("/a/../b", "a part without a name"),
            ("/a%2Fb", "a part without a name"),
            ("/a%FF", "a part without a name"),
            ("/feed", "the address of something else"),
            ("/robots.txt", "the address of something else"),
            ("/docs", "the address of something else"),
        ] {
            let said = with(address).unwrap_err();
            assert!(
                said.starts_with("the search is at ") && said.contains(why),
                "{address:?}: {said}"
            );
        }
        assert_eq!(addresses(None, None).search(), None);
    }

    #[test]
    fn the_number_of_a_page_stands_last_in_its_address() {
        for (list, number, address) in [
            ("/blog", 1, "/blog"),
            ("/blog", 2, "/blog?page=2"),
            ("/search?s=a", 1, "/search?s=a"),
            ("/search?s=a", 3, "/search?s=a&page=3"),
            ("/search?s=page%3D4", 3, "/search?s=page%3D4&page=3"),
        ] {
            assert_eq!(page_of(list, number), address);
            assert_eq!(list_of(address), list);
        }
    }

    #[test]
    fn types_that_share_an_address_have_one_list_there() {
        let [docs, faqs, tools, notes] = ["docs", "faqs", "tools", "notes"].map(Kind::own);
        let types = [
            (docs, "/docs/{path}"),
            (faqs, "/docs/{slug}"),
            (tools, "/tools/{slug}"),
            (notes, "/{slug}"),
        ];
        let types = types.map(|(kind, address)| (kind, address.to_owned()));
        let site = Addresses::new(&settings(None, None), &types, "https://www.example.com").unwrap();

        assert_eq!(
            [docs, faqs, tools, notes].map(|kind| site.list(kind)),
            [Some("/docs"), None, Some("/tools"), None]
        );
        assert_eq!(
            [docs, faqs, tools, notes, Kind::Post].map(|kind| site.list_above(kind)),
            [
                Some((docs, "/docs")),
                Some((docs, "/docs")),
                Some((tools, "/tools")),
                None,
                None
            ]
        );
        assert_eq!(site.named("/docs")[1], Named::List(docs));
        assert_eq!(site.patterns().iter().filter(|address| *address == "/docs").count(), 1);
    }

    #[test]
    fn types_that_share_an_address_are_asked_about_at_once_the_pages_last() {
        let docs = Kind::own("docs");
        let types = [(docs, "/{path}".to_owned())];
        let site = Addresses::new(&settings(Some("/{slug}"), None), &types, "https://www.example.com").unwrap();

        assert_eq!(
            site.named("/caf\u{e9}"),
            [Named::Entry(vec![Kind::Post, docs, Kind::Page], "caf%C3%A9".to_owned())]
        );
        assert_eq!(
            site.named("/guides/install"),
            [Named::Entry(vec![docs, Kind::Page], "guides/install".to_owned())],
            "a post is in no folder"
        );
    }

    #[test]
    fn what_is_on_another_host_is_linked_to_and_not_shown() {
        let elsewhere = addresses(
            Some("https://blog.example.com/{slug}"),
            Some("https://blog.example.com/p/{slug}"),
        );
        assert!(!elsewhere.is_here());
        assert!(elsewhere.named("/hello").is_empty());
        assert_eq!(
            elsewhere.entry(Kind::Post, "hello").as_deref(),
            Some("https://blog.example.com/hello")
        );
        assert_eq!(
            elsewhere.term(TermKind::Tag, "rust").as_deref(),
            Some("https://blog.example.com/tag/rust"),
            "the lists are where the posts are"
        );
        assert_eq!(
            elsewhere.absolute("https://blog.example.com/hello"),
            "https://blog.example.com/hello"
        );

        // A whole address of this very host is a path of it.
        let here = addresses(Some("https://www.example.com/news/{slug}"), None);
        assert!(here.is_here());
        assert_eq!(here.entry(Kind::Post, "hello").as_deref(), Some("/news/hello"));
        // And one that only begins like it is none.
        let other = addresses(Some("https://www.example.com.evil.example/{slug}"), None);
        assert_eq!(
            other.named("/hello"),
            [Named::Entry(vec![Kind::Page], "hello".to_owned())]
        );
    }

    #[test]
    fn an_address_leads_to_a_page_of_this_site_or_elsewhere() {
        let site = addresses(None, None);
        for (address, leads_to) in [
            ("/", At::Path("/".to_owned())),
            ("/about/", At::Path("/about".to_owned())),
            ("/caf%C3%A9", At::Path("/caf\u{e9}".to_owned())),
            ("https://www.example.com", At::Path("/".to_owned())),
            ("https://www.example.com/about", At::Path("/about".to_owned())),
            ("https://WWW.Example.com/about", At::Path("/about".to_owned())),
            ("/blog?page=2", At::Whole("/blog?page=2".to_owned())),
            ("https://www.example.com/a?b", At::Whole("/a?b".to_owned())),
            ("", At::Elsewhere),
            ("#team", At::Elsewhere),
            ("/about#team", At::Elsewhere),
            ("/about?a#team", At::Elsewhere),
            ("?page=2", At::Elsewhere),
            ("mailto:me@example.com", At::Elsewhere),
            ("http://www.example.com/about", At::Elsewhere),
            ("https://www.example.com.elsewhere.example/about", At::Elsewhere),
            ("https://www.example.com//elsewhere.example", At::Elsewhere),
            ("//elsewhere.example", At::Elsewhere),
            ("/a/../b", At::Elsewhere),
        ] {
            assert_eq!(site.at(address), leads_to, "{address}");
        }
    }

    #[test]
    fn what_stands_above_an_entry_is_in_its_address() {
        let docs = Kind::own("docs");
        let types = [(docs, "/docs/{path}.html".to_owned())];
        let site = Addresses::new(&settings(None, None), &types, "https://www.example.com").unwrap();

        for (kind, path, above) in [
            (
                docs,
                "/docs/guides/install/linux.html",
                &["/docs/guides.html", "/docs/guides/install.html"][..],
            ),
            (Kind::Page, "/about/caf\u{e9}/team", &["/about", "/about/caf\u{e9}"]),
            (docs, "/docs/guides.html", &[]),
            (docs, "/about/team", &[]),
            (Kind::Page, "/about", &[]),
            (Kind::Page, "/", &[]),
            (Kind::Page, "", &[]),
        ] {
            assert_eq!(site.above(kind, path).unwrap(), above, "{path}");
        }
        // An address that names an entry alone, a type that the site has none for, and pages on another host.
        assert_eq!(site.above(Kind::Post, "/blog/hello"), None);
        assert_eq!(site.above(Kind::own("notes"), "/notes/a/b"), None);
        let by_their_slugs = addresses(None, Some("/p/{slug}"));
        assert_eq!(by_their_slugs.above(Kind::Page, "/p/team"), None);
        assert_eq!(
            by_their_slugs.entry(Kind::Page, "about/team").as_deref(),
            Some("/p/team")
        );
        let elsewhere = addresses(None, Some("https://blog.example.com/{path}"));
        assert_eq!(elsewhere.above(Kind::Page, "/about/team"), None);
    }

    #[test]
    fn a_path_has_one_plain_form() {
        for (path, expected) in [
            ("/", Some("/")),
            ("//", Some("/")),
            ("/about", Some("/about")),
            ("/about/", Some("/about")),
            ("//about///team//", Some("/about/team")),
            ("/%61bout", Some("/about")),
            ("/caf%C3%A9", Some("/caf\u{e9}")),
            ("/About", Some("/About")),
            ("/a%2Fb", None),
            ("/a/%2E%2e/b", None),
            ("/./a", None),
            ("/a%00", None),
            ("/a%0Ab", None),
            ("/%FF", None),
            ("/%zz", Some("/%zz")),
        ] {
            assert_eq!(plain(path).as_deref(), expected, "{path}");
        }
        assert_eq!(plain(&format!("/{}", "a".repeat(LONGEST))), None);
    }

    #[test]
    fn a_page_of_a_list_is_asked_for_as_the_site_writes_it() {
        for (query, expected) in [
            (None, Some(1)),
            (Some(""), Some(1)),
            (Some("utm_source=x"), Some(1)),
            (Some("page=1"), Some(1)),
            (Some("page=2"), Some(2)),
            (Some("x=1&page=9999&page=2"), Some(9999)),
            (Some("page=0"), None),
            (Some("page=-1"), None),
            (Some("page=02"), None),
            (Some("page=%32"), None),
            (Some("page=abc"), None),
            (Some("page="), None),
            (Some("page=99999999999999999999"), None),
        ] {
            assert_eq!(page_in(query), expected, "{query:?}");
        }
        assert_eq!((page_of("/", 1).as_str(), page_of("/", 2).as_str()), ("/", "/?page=2"));
    }

    #[test]
    fn a_setting_that_is_no_address_is_named() {
        let said = Addresses::new(&settings(Some("blog"), None), &[], "https://www.example.com").unwrap_err();
        assert!(
            said.starts_with("CONTENT_POST_ADDRESS is `blog`, which has no `{slug}`"),
            "{said}"
        );

        let mut by_path = settings(None, None);
        by_path.category_address = Some("/category/{path}".to_owned());
        let said = Addresses::new(&by_path, &[], "https://www.example.com").unwrap_err();
        assert!(said.contains("Write `{slug}` in its place"), "{said}");
    }
}
