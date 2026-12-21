# OTW Content for Laravel Rust

Posts and Pages for [OTW Admin](../laravel-admin-rust), the WordPress-style admin panel for
[Laravel Rust](https://laravel.com/rust), as a package. It adds a Posts screen and a Pages screen to the admin, with
WordPress's statuses, its five roles' rights and its wording, and hands the application what is published through
two functions.

It is version one: writing, reviewing, publishing, scheduling and trashing posts and pages. What it leaves out is
listed [at the end](#not-in-this-version). Laravel Rust is itself in beta (0.4), so expect changes.

This package has screens in the admin and nothing else: it registers no page of the site's own. The application's
own pages read content through `published` and `find_published`, and show it however they like.

Who may do what is [Spatie's](https://github.com/spatie/laravel-permission-rust) to say, as everywhere in the admin:
each capability here is a Spatie permission, and every check asks the admin, which asks Spatie. Slugs are made by
[Spatie's sluggable package](https://github.com/spatie/laravel-sluggable-rust).

## Installing

The admin comes first: install it as [its README](../laravel-admin-rust/README.md) says, with Spatie's tables
migrated. Then add the crate (a path dependency while it is unpublished):

```toml
[dependencies]
otwdesign-laravel-content = { path = "../laravel-content-rust" }
```

Register the provider beside the admin's own in `src/app.rs`, with the same user type:

```rust
.with_providers(|providers| {
    providers.add(otwdesign_admin::service_provider::<User>());
    providers.add(otwdesign_content::service_provider::<User>());
})
```

The provider brings its migration and Spatie's sluggable provider along. The admin's provider is the application's
to add, with whatever middleware it puts on its admin.

Then:

```sh
cargo run -- migrate              # creates the table otw_content_entries
cargo run -- admin:install        # creates the capabilities below and gives them to the roles
```

`admin:install` can run any number of times, as the admin's README says. If the application already has Spatie
permissions under one of the names below, such as `edit_posts`, it stops and names them: see "Installing" there.

The users' key must be an integer, as the admin asks. An entry keeps its author's key in `author_id`.

### Settings

| Variable | Default | What it sets |
| --- | --- | --- |
| `CONTENT_TIMEZONE` | `UTC` | The time zone a publish date is typed and shown in, such as `Europe/Rome`. |

Laravel has no time zone setting of its own. Entries are stored with a moment in time, so changing this later
changes how each date reads and moves none; the month an entry is filed under in the list is set when the entry is
saved. A name that is no time zone's stops the application when it starts.

### The size of a body

A body may be 500,000 characters of HTML, and the table holds that many on SQLite, PostgreSQL, MySQL and MariaDB
whatever the characters are. Laravel reads a request of up to 2 MB, which is room for half a million plain letters
and for fewer in a script whose characters take three or four bytes: a larger request is answered `413` by the
framework before the admin sees it. To take the full length in any script, raise the limit on the admin:

```rust
use laravel::http::middleware::LimitBody;

providers.add(otwdesign_admin::service_provider::<User>().middleware(LimitBody::megabytes(8)));
```

## What each role can do

`admin:install` registers WordPress's capabilities for posts and for pages, by WordPress's names, and gives each to
the roles WordPress gives it to. After that the Roles screen decides.

| Capability | Lets a person | Administrator | Editor | Author | Contributor | Subscriber |
| --- | --- | --- | --- | --- | --- | --- |
| `edit_posts` | see the Posts screen, and write posts of their own | yes | yes | yes | yes | |
| `edit_others_posts` | see and write other people's posts | yes | yes | | | |
| `publish_posts` | publish, and choose the date | yes | yes | yes | | |
| `edit_published_posts` | change posts that are published or scheduled | yes | yes | yes | | |
| `delete_posts` | move their own posts to the Trash, restore and delete them | yes | yes | yes | yes | |
| `delete_others_posts` | the same for other people's posts | yes | yes | | | |
| `delete_published_posts` | the same for posts that are published or scheduled | yes | yes | yes | | |
| `edit_pages`, `edit_others_pages`, `publish_pages`, `edit_published_pages`, `delete_pages`, `delete_others_pages`, `delete_published_pages` | the same seven things for pages | yes | yes | | | |

So, as in WordPress:

- An **administrator** and an **editor** do everything to every post and page.
- An **author** writes, publishes, schedules, edits and deletes their own posts. Other people's are not theirs to
  change, and they have no Pages screen.
- A **contributor** writes drafts and hands them in for review (Pending Review). Their form offers Draft and
  Pending Review and no other status, and the date is not theirs to choose. Once someone publishes their post it is
  shut to them: they can't edit it, trash it or take it back.
- A **subscriber** has neither screen.

A capability says what a person may do, and the entry says to whom. Each rule is asked with the entry in hand, by
its author and its status as they are then:

- Opening an entry's edit screen and saving it take `edit_posts`; for someone else's entry `edit_others_posts` as
  well; for a published or scheduled one `edit_published_posts` as well.
- Moving to the Trash, restoring and deleting for good take the three `delete_` capabilities the same way.
- An entry in the Trash is judged by the status it had before: whoever may not delete a published post may not
  restore one or delete it for good either.
- Setting an entry to Published takes `publish_posts`. Without it, a published entry that the person may edit can
  stay published, and nothing else becomes so. A status sent by hand that the person's form doesn't offer is
  refused.
- The author of an entry is whoever added it. No form sets it.

The same rules decide at every door: what the list shows shut, what the edit screen opens, what a save writes and
what each bulk action does to each ticked entry. A bulk action in which one ticked entry is not the person's to
delete is refused whole, and changes nothing.

### What a person is shown

Someone who may not edit other people's entries is shown their own, and what the public can read anyway: other
people's published entries, shut. Other people's drafts, entries waiting for review, scheduled entries and entries
in the Trash are not theirs to read. They are in none of the list's rows, its counts, its months, its search or the
parent picker, and at the edit screen and in a bulk action they answer exactly as an entry that isn't there. (In
WordPress a contributor sees the titles of everyone's drafts in the list. Here a title that isn't public is shown
only to those who may edit the entry.)

Two things do say that an entry exists without showing it. A slug that is taken gets a number, whoever's entry has
it. And ids count up, so a gap says something was added.

### When a change of rights takes effect

The admin reads a person's grants when their request arrives. A change to an entry reads the account and its
grants again inside its transaction, once it holds the entry: a save that was waiting while the person's role was
taken away, or while their password was set anew, is refused. A request that only reads goes by what was read when
it arrived.

A scheduled entry is published by the clock, not by a person's request at that moment: one scheduled by someone who
has since lost the right to publish still appears when its time comes, unless someone unschedules it.

## Statuses, dates and the Trash

An entry is a **Draft**, **Pending Review**, **Published** or in the **Trash**. An entry that is Published with a
date still to come is **Scheduled**: the list says so, it is in none of what the application is handed, and when
its time comes it is published. Nothing runs to make that happen: no scheduler, no queue, no cron. Every reading
asks for what is public at that moment.

The date:

- Until an entry is published, its date follows its saves, so publishing it publishes it then and not on the day
  it was begun.
- A date typed into "Publish on" is taken as typed. A later one schedules the entry; an earlier one publishes it
  under that date.
- A published entry keeps its date until someone types another.
- A date still to come is kept through every save, published or not: that is the plan for the entry.
- Only someone who may publish chooses the date. For anyone else the field is shown and not read.

The Trash:

- "Move to Trash" remembers what the entry was, and "Restore" gives that back.
- An entry in the Trash has no edit screen and is not public. Restore it first.
- "Delete Permanently" deletes only entries that are in the Trash, and "Restore" restores only those. The admin
  offers every bulk action in every view, so both can be chosen anywhere: ticked entries that aren't in the Trash
  are left as they are, and the message says how many.
- In the Trash an entry keeps its slug, so a new entry with the same title gets a number until the old one is
  deleted for good. (WordPress frees the slug at once and may have to change it on restore.)
- A page deleted for good leaves its child pages as pages with no parent.

A form opened before someone else's change saves nothing: the person is told, and gets the form again as the entry
is now. The check is made again inside the save's transaction, where nothing can slip in between. As the admin's
README says, a save that doesn't say what its form showed, from a script, is taken as it is.

## Slugs

A slug is the entry's name in an address. It is lowercase letters, digits and hyphens, at most 200 characters, and
no two entries of one kind share one: the table has a unique index on kind and slug. A post and a page may share a
slug.

- Left empty, the slug is made from the title, by Spatie's sluggable package: `Crème brûlée` is `creme-brulee`,
  `Привет, мир` is `privet-mir`, punctuation is dropped. A title that leaves nothing, such as `!!!`, gives `post` or
  `page`.
- A slug that is typed goes through the same making, so `Our Team & Friends!` is `our-team-friends`.
- A slug that is taken gets a number, from 2, as in WordPress: `hello`, `hello-2`, `hello-3`.
- A new title leaves the slug as it is. Empty the field to have it made again.
- A slug that something else stored otherwise (an import) stays as it is until someone changes it.

Which slugs are taken is asked in one query however many entries share a title. Twenty numbers are tried; past
those the slug ends in a few characters made from the time of the save. When two saves at the same moment choose the
same slug, the index refuses the second: that person is told, and saves again.

## Reading what is published

The application's pages use two functions. Both hand out entries that are published and whose date has come, and
nothing else: no draft, no entry waiting for review, none from the Trash, none scheduled for later.

```rust
use laravel::prelude::*;
use laravel::view::Html;
use otwdesign_content::{Kind, find_published, published};

/// `GET /blog/{slug}`
pub async fn post(Params(slug): Params<String>) -> laravel::Result<Html> {
    let Some(post) = find_published(Kind::Post, &slug).await? else {
        laravel::abort!(404);
    };

    Ok(Html::raw(format!("<h1>{}</h1>{}", text(&post.title), post.body)))
}

/// The ten newest posts.
let latest = published(Kind::Post).limit(10).get().await?;
```

`text` there is the application's own escaping (`&`, `<`, `>`, `"`), or its template engine's.

- `published(kind)` is a query, newest first, so a page takes what it shows: add `.limit(..)`, `.paginate(..)` or a
  filter of your own. Don't `.get()` every entry with its body to show ten titles.
- `find_published(kind, slug)` is one entry or `None`. A slug is asked for as it is stored: capitals, an accent or
  a space find nothing, on every database.
- An `Entry`'s `body` is HTML, cleaned by the admin when it was saved in the admin: see "Formatted text" in the
  admin's README for what is kept. Print it as HTML. `title` and `excerpt` are plain text: escape them.
- An entry written to the table by anything else, such as an import or the application's own code, is stored as
  written. Clean its body first with `otwdesign_admin::clean_html`.
- A route that shows entries is the application's, with the application's rules. These functions check no
  permission: what they hand out is public.
- A page that caches what it shows should remember that a scheduled entry appears by the clock, with no event to
  clear a cache on.
- `Entry` is a Laravel model, for an application that needs more: `parent_id` and `menu_order` to build a menu of
  pages, `author_id` for a byline. Queries of the application's own that don't start from `published` see every
  entry, drafts included.

## What a page costs

Every admin page runs the admin's own two queries first: the signed-in user, and what they hold.

| Page | Queries | The package's own |
| --- | --- | --- |
| A list, with any view, month or order | 5 | the counts and months, the page of rows, their authors' names |
| A list with a search | 6 | one more, to count what was found |
| A post's add screen | 2 | none |
| A post's edit screen | 4 | the entry, its author's name |
| A page's add screen | 3 | the tree of pages, for the parent picker |
| A page's edit screen | 5 | the entry, its author's name, the tree of pages |

| Change | Queries |
| --- | --- |
| Adding a post | 6 (7 on MySQL, which reads the new row back) |
| Saving a post | 8, or 9 when its slug is made again, and one more when the form says what it showed |
| Adding a page under another | 7 (8 on MySQL) |
| Moving a page under another | 11 |
| A bulk action on any number of entries | 9 at most; 7 for "Delete Permanently" (9 on pages) |

The numbers don't grow with the number of entries, authors or pages, and `tests/queries.rs` holds each to its
number. A save's count includes what the admin itself reads of the form before it hands the save on, and the
account and its grants read again inside the transaction.

Three costs do grow, each inside one query:

- The counts above a list are one grouped query over the entries of the kind that the person is shown.
- A page's form reads the id, title and parent of every page, to offer the parents and to keep a page from being put
  under itself. A save that moves a page, and a bulk action that deletes pages for good, hold those rows until they
  are done, so that two of them come one after the other. Other saves of pages wait that long, and no longer.
- The list never reads a body. An edit screen and a save read the one entry's.

Nothing is cached or kept between requests.

With a `before` callback on Spatie's registrar, or wildcard permissions, the admin asks Spatie about each
capability by itself (see "What a request costs" in its README), once in a request. A list and a form then ask
about the four capabilities for editing, and a bulk action about the three for deleting and one for editing.

## What is logged

Adding, saving, trashing, restoring and deleting an entry each leave a line through `tracing`, at `info`, with the
actor's id, the entry's id, the kind and the status or action, and nothing that was typed. A change runs to its
end and leaves its line whatever becomes of the request: a client that hangs up while its save is on its way stops
neither. A change that is refused leaves no line.

## Databases

Everything here runs on SQLite, PostgreSQL, MySQL and MariaDB, and the tests run on all four. MySQL and MariaDB read
`Publish` and `publish` as one text. A status and a kind are compared by their own spelling as well, so a row that
something else stored under `Publish`, or under a kind of its own, is public on no database and counted in no
view. On SQLite one writer works at a time, whatever the rows.

## Deleting users

An entry keeps its author's key, and this package doesn't hear of a deleted user: their entries stay, with a dash
for the author, and are still an editor's to open. Changing an entry's author is not in this version. If the
application's keys can come round again (an import, a table that was emptied and refilled), a new user with an old
key would be the author of the old user's entries: delete or reassign those entries when you delete a user.

## Not in this version

Categories and tags; media and featured images; revisions and autosave; comments; custom fields; languages;
changing an entry's author; private and password-protected posts; a "Mine" view; quick edit; previews and "View
post" links (the package knows no address of the site's); sticky posts; page templates.

## Developing

The crate asks Laravel for its backend-neutral `database` feature, which doesn't compile until some crate in the
build picks a driver. An application always does. Here the tests and `site/` pick all of them, so build with
`--all-targets` or `--workspace`.

The admin is a path dependency, expected beside this folder as `laravel-admin-rust-next` (its branch
`content-fields`) until that branch is merged; then the path in `Cargo.toml` becomes `../laravel-admin-rust`.

`./test-all.sh` runs everything CI runs: `cargo fmt`, `cargo clippy`, the Rust tests on SQLite, PostgreSQL, MySQL
and MariaDB, and a check of two requests at the same moment (`tests/concurrency.py`) against the small application
in `site/` on each of the three servers. The servers are containers from `tests/databases.yml`, so Docker has to be
running; the script starts them and stops them again. Where such servers already run, name them and it starts none:

```sh
CONTENT_DB_PROJECT=admin-tests CONTENT_PG_PORT=54339 CONTENT_MYSQL_PORT=33069 CONTENT_MARIADB_PORT=33079 ./test-all.sh
```

The script makes and drops the databases `content_tests` and `content_e2e`, and the copies of the first that the
framework makes (`content_tests_unit_<number>`). It touches no other, and two runs at once on the same servers
would share those names.

A plain `cargo test` runs on SQLite in memory. To run it on a server, name a database on it:

```sh
CONTENT_TEST_DATABASE_URL=mysql://root@127.0.0.1:33069/content_tests cargo test --workspace
```

To look at the screens in a browser:

```sh
E2E_PASSWORD='<a password you choose>' ./e2e/serve.sh
```

Then open http://127.0.0.1:8771/admin and sign in as `admin@example.test`, `editor@example.test`,
`author@example.test`, `contributor@example.test` or `subscriber@example.test` with that password. The script
empties the database it runs on. So it runs on its own SQLite file, or, with `E2E_DATABASE` set to `postgres`,
`mysql` or `mariadb`, on the database named `content_e2e` on this machine's server of that kind, and on nothing
else: it takes no address, only the port `tests/databases.yml` takes, which is digits or is refused.

There are no browser tests in this version: the screens are the admin's own pages, which its browser tests cover.

## License

Apache License 2.0; see [LICENSE](LICENSE) and [NOTICE](NOTICE). Copyright 2026 OTW SRL.
