//! `/sitemap.xml`: every public address of the site, for search engines. And `/robots.txt`, which says where it is.

use std::fmt::Write;

use laravel::db;
use laravel::time::Timestamp;

use crate::entry::{Entry, Kind, TABLE, public_now};
use crate::reading;

use super::address::{FRONT, SITEMAP, sitemap_at};
use super::facts::Facts;
use super::xml::escaped;

/// What an answer with a sitemap says it is, and one with `robots.txt`.
pub(crate) const XML: &str = "application/xml; charset=utf-8";
pub(crate) const TEXT: &str = "text/plain; charset=utf-8";

/// The most addresses in one file. Search engines take five times as many, and a file of this size is a megabyte.
const IN_ONE: usize = 10_000;

/// A date as a sitemap has it.
const DATE: &str = "%Y-%m-%dT%H:%M:%S%:z";

/// An address of the site, and when what is there was last changed, where that is known.
type Place = (String, Option<Timestamp>);

/// One sort of addresses.
enum Sort {
    /// All of them are there already.
    Read(Vec<Place>),
    /// So many entries of a type are read as they are wanted.
    Entries(Kind, usize),
}

impl Sort {
    fn len(&self) -> usize {
        match self {
            Self::Read(places) => places.len(),
            Self::Entries(_, number) => *number,
        }
    }
}

/// The sitemap: one file with every address, or, where there are too many for one, a file that names the others. `number` is
/// the number of one of those. `None` where there is none such.
pub(crate) async fn sitemap(facts: &Facts, number: Option<u64>) -> laravel::Result<Option<String>> {
    if facts.settings.discouraged {
        return Ok(None);
    }
    let sorts = sorts(facts).await?;
    let files = sorts.iter().map(Sort::len).sum::<usize>().div_ceil(IN_ONE);
    let (from, most) = match number {
        None if files <= 1 => (0, IN_ONE),
        None => return Ok(Some(names_of(facts, files)?)),
        Some(number) => {
            let number = usize::try_from(number)?;
            if files <= 1 || number > files {
                return Ok(None);
            }

            ((number - 1) * IN_ONE, IN_ONE)
        }
    };

    Ok(Some(written(facts, &places(facts, &sorts, from, most).await?)?))
}

/// Everything that has an address, sort by sort.
async fn sorts(facts: &Facts) -> laravel::Result<Vec<Sort>> {
    let addresses = &facts.engine.addresses;
    let mut first: Vec<Place> = Vec::new();
    // A page that was chosen for it is among the pages.
    if facts.front.is_none() {
        first.push((FRONT.to_owned(), None));
    }
    let mut sorts = Vec::new();
    for of in facts.engine.types.iter().filter(|of| addresses.is_shown_here(of.kind)) {
        first.extend(addresses.list(of.kind).map(|list| (list.to_owned(), None)));
        if of.nested {
            let tree = facts.tree(of.kind).await?;
            let entries = tree.nodes().iter().filter(|node| !node.url.is_empty());
            sorts.push(Sort::Read(
                entries.map(|node| (node.url.clone(), node.updated_at)).collect(),
            ));
        } else {
            let number = db::table(TABLE).filter(public_now(of.kind, facts.now)).count().await?;
            sorts.push(Sort::Entries(of.kind, usize::try_from(number)?));
        }
    }
    let categories = facts.categories().await?;
    let tags = reading::tags(u64::from(u32::MAX)).await?;
    let terms = categories.iter().map(|(category, _)| category).chain(&tags);
    sorts.push(Sort::Read(
        terms
            .filter_map(|term| Some((addresses.term(term.kind, &term.slug)?, None)))
            .collect(),
    ));
    sorts.insert(0, Sort::Read(first));

    Ok(sorts)
}

/// `most` of the addresses, from the one at `from` on.
async fn places(facts: &Facts, sorts: &[Sort], from: usize, most: usize) -> laravel::Result<Vec<Place>> {
    let mut places = Vec::new();
    let mut before = 0;
    for sort in sorts {
        let number = sort.len();
        let first = from.saturating_sub(before).min(number);
        let last = (from + most).saturating_sub(before).min(number);
        before += number;
        if first >= last {
            continue;
        }
        match sort {
            Sort::Read(all) => places.extend_from_slice(&all[first..last]),
            Sort::Entries(kind, _) => places.extend(entries(facts, *kind, first, last - first).await?),
        }
    }

    Ok(places)
}

#[derive(db::FromRow)]
struct Found {
    id: i64,
    public_slug: String,
    updated_at: Timestamp,
}

async fn entries(facts: &Facts, kind: Kind, from: usize, most: usize) -> laravel::Result<Vec<Place>> {
    let found: Vec<Found> = db::table(TABLE)
        .filter(public_now(kind, facts.now))
        .order_by(Entry::published_at.desc())
        .order_by(Entry::id.desc())
        .offset(u64::try_from(from)?)
        .limit(u64::try_from(most)?)
        .select(["id", "public_slug", "updated_at"])
        .get()
        .await?;

    Ok(found
        .into_iter()
        .map(|entry| (facts.url_of(kind, entry.id, &entry.public_slug), Some(entry.updated_at)))
        .filter(|(address, _)| !address.is_empty())
        .collect())
}

fn written(facts: &Facts, places: &[Place]) -> laravel::Result<String> {
    let mut written = String::with_capacity(places.len() * 120 + 200);
    written.push_str(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for (address, changed) in places {
        let address = facts.engine.addresses.absolute(address);
        write!(written, "<url><loc>{}</loc>", escaped(&address))?;
        if let Some(changed) = changed {
            write!(
                written,
                "<lastmod>{}</lastmod>",
                facts.zone.local(*changed).strftime(DATE)
            )?;
        }
        written.push_str("</url>\n");
    }
    written.push_str("</urlset>\n");

    Ok(written)
}

/// The file that names the others.
fn names_of(facts: &Facts, files: usize) -> laravel::Result<String> {
    let mut written = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<sitemapindex xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n",
    );
    for number in 1..=files {
        let address = facts.engine.addresses.absolute(&sitemap_at(number));
        writeln!(written, "<sitemap><loc>{}</loc></sitemap>", escaped(&address))?;
    }
    written.push_str("</sitemapindex>\n");

    Ok(written)
}

/// `/robots.txt`: every robot may read everything that it finds. One that may not read a page never learns that the page is to
/// be left out.
pub(crate) fn robots(facts: &Facts) -> String {
    let mut written = String::from("User-agent: *\nDisallow:\n");
    if !facts.settings.discouraged {
        written.push_str("\nSitemap: ");
        written.push_str(&facts.engine.addresses.absolute(SITEMAP));
        written.push('\n');
    }

    written
}
