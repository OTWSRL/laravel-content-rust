# OTW Content for Laravel Rust

Posts and Pages for [OTW Admin](https://crates.io/crates/otwdesign-laravel-admin), the WordPress-style admin panel for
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

The admin comes first: install it as [its README](https://crates.io/crates/otwdesign-laravel-admin) says, with
Spatie's tables migrated. Then add the crate:

```toml
[dependencies]
otwdesign-laravel-content = "0.1"
```

Register the provider beside the admin's own in `src/app.rs`, with the same user type:

```rust
.with_providers(|providers| {
    providers.add(otwdesign_admin::service_provider::<User>());
    providers.add(otwdesign_content::service_provider::<User>());
})
```

The provider brings its migrations and Spatie's sluggable provider along. The admin's provider is the
application's to add, with whatever middleware it puts on its admin.

Then:

```sh
cargo run -- migrate              # creates the table content_entries
cargo run -- admin:install        # creates the capabilities below and gives them to the roles
```

There are two migrations. The first makes the one table, `content_entries`, and is never edited: a change to the
table is a migration of its own, with a test that runs it on a table as the earlier ones left it, rows included.

The second is such a change, for MySQL and MariaDB. There a table takes the character set of the database it is made
in, and the first migration named none: in a database whose set is `utf8mb3` or `latin1`, a title or a body with
an emoji in it was answered with an error (or, on a server told not to be strict, stored as `?`). The second
migration converts the table to `utf8mb4` when the table or one of its text columns is in another set:

- every row reads afterwards as it did before, and the table then takes any character;
- the columns get the collation the server gives `utf8mb4`, and the body and the excerpt the next size of
  column up (`LONGTEXT` and `MEDIUMTEXT`), as these servers do when they convert;
- the table is rewritten, which on a large table takes as long as copying it;
- a table that is in `utf8mb4` already is left exactly as it is, and so is every table on PostgreSQL and SQLite,
  where the migration sends nothing.

`the_table_holds_any_character_whatever_set_its_database_has` runs the migration's own function on a table put back
into each of the two sets, with a row in it. `migrate` itself was run by hand on MySQL 8.4 and MariaDB 11.4, on
databases created `utf8mb3` and `latin1`, in strict mode: the emoji that was refused before is stored after, the
row from before reads the same, and a second `migrate` finds nothing to do. If the table holds two public slugs
that the old collation told apart and the new one doesn't (`hello` and `Hello` under a `_bin` collation), the
server refuses the conversion with its duplicate-entry error and leaves the table as it was: change one of the
two, and run `migrate` again.

Neither the table, its indexes nor the migration's own name, which `migrate` writes into the application's
database, says whose the package is: see "Under another name" in the admin's README.

`admin:install` can run any number of times, as the admin's README says. If the application already has Spatie
permissions under one of the names below, such as `edit_posts`, it stops and names them: see "Installing" there.

The users' key must be an integer, as the admin asks. An entry keeps its author's key in `author_id`.

### Settings

| Variable | Default | What it sets |
| --- | --- | --- |
| `CONTENT_TIMEZONE` | `UTC` | The time zone a publish date is typed and shown in, such as `Europe/Rome`. |

Laravel has no time zone setting of its own. Entries are stored with a moment in time, so changing this later
changes how each date reads and moves none; the month an entry is filed under in the list is set when the entry is
saved. A name that the time zone database doesn't have stops the application when it starts. The check is that
database's own, so the odd names it holds, such as `Factory`, pass.

### The size of a body

A body may be 500,000 characters of HTML, and the table holds that many on SQLite, PostgreSQL, MySQL and MariaDB
whatever the characters are: on MySQL and MariaDB that is the second migration's doing where the database is not
`utf8mb4` (see "Installing"). Laravel reads a request of up to 2 MB, which is room for half a million plain letters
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
| `delete_others_posts` | the same for other people's posts that they are shown: all of them with `edit_others_posts`; without it the published ones, and in the Trash the ones that were published | yes | yes | | | |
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
  stay published, and nothing else becomes so: restoring an entry from the Trash gives a draft. A status sent by
  hand that the person's form doesn't offer is refused.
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

Whoever may move an entry to the Trash may restore it. So someone who holds `delete_others_posts` without
`edit_others_posts` is also shown, in the Trash, other people's entries that went there from public: ones that
were published, with a date that has come. They could have moved them there. An entry that was scheduled when it
went to the Trash is among them once its date has passed, though it was never public; a draft never is.
(`whoever_may_trash_an_entry_may_restore_it` in `tests/roles.rs`.)

Every answer about what a person is shown is taken from one condition, asked of the database: the page of rows,
the counts above the list, the months of its filter and a search's total. A row is in all of them or in none
(`tests/unknown.rs` and `nothing_comes_out_before_its_date_however_the_date_is_spelled` compare them, row by row,
before and after a hidden row is written).

Two things do say that an entry exists without showing it. Someone who publishes under a slug that a published or
scheduled entry has is given a number, so a person who may publish can learn that someone else's scheduled entry
has that slug; drafts, entries waiting for review and entries in the Trash say nothing this way. And ids count up,
so a gap says something was added.

An entry a person isn't shown is not read for them either: its edit screen answers in the time an entry that isn't
there takes, however long its body is.

### When a change of rights takes effect

The admin reads a person's grants when their request arrives. A change to an entry reads the account and its
grants again inside its transaction, once it holds the entry: a save that was waiting while the person's role was
taken away, or while their password was set anew, is refused. What it asks again is all that the request was
asked on its way in: that the account may enter the admin (`access_admin`), the screen's own capability
(`edit_posts` for an add and a save; `edit_posts` and `delete_posts` for a bulk action, whose controls sit on the
list), and then what the entry asks of whoever changes it
(`a_change_asks_again_what_let_it_into_the_admin_and_onto_the_screen` takes each from a role while a change
waits). A request that only reads goes by what was read when it arrived.

Left as it is: of the ways a session ends, a new password is the one that stops a change already let in. Signing
out, or a session row deleted or run out, while a save waits does not stop that save: two reviews deleted every
session row while a save waited, and the second also signed out while a bulk action waited, and each change was
carried out (the session itself answered nothing more afterwards). And an account that the
application leaves out of `AdminUser::admin_users()` is drawn its forms and refused every change, since a change
reads the account again through that query: keep the accounts that work in the admin inside it.

A scheduled entry is published by the clock, not by a person's request at that moment: one scheduled by someone who
has since lost the right to publish still appears when its time comes, unless someone unschedules it.

## Statuses, dates and the Trash

An entry is a **Draft**, **Pending Review**, **Published** or in the **Trash**. An entry that is Published with a
date still to come is **Scheduled**: the list says so, it is in none of what the application is handed, and when
its time comes it is published. Nothing runs to make that happen: no scheduler, no queue, no cron. Every reading
asks for what is public at that moment.

### Rows this version doesn't know

The table can hold rows the package never writes: an import wrote them, or the application's own code, or a hand
in a database client. A row is one this version doesn't know when any of these is true of it:

- its status, or the status it remembers from before the Trash (`trashed_status`), is not one of the four, by its
  own spelling: `Publish` and `publish ` are not `publish`, whatever MySQL makes of capitals;
- it is published and has no `public_slug`;
- one of its three dates (`published_at`, `created_at`, `updated_at`) is missing or is not a date this version
  reads. An entry's date lies between 1 January 1000 and 30 December 9999, in UTC, which is what every database's
  column holds and the framework reads. PostgreSQL's `infinity`, MySQL's and MariaDB's `0000-00-00`, a date with no
  day (`2026-05-00`) and a day its month doesn't have (`2026-02-31`), which those two store when told not to refuse
  them, are none;
- on SQLite, which keeps a date as text and takes a value of any kind in any column: a date in another spelling
  than the framework's (`2026-12-22T14:30:00+00:00`, with no fraction of a second or one of three, six or nine
  digits), or text where a number belongs, and so on.

Such a row is an error at no screen and in neither of the two functions. It is public nowhere. In the admin it is
a draft that only someone who may edit other people's entries is shown, its own author included among those who
aren't. Saved from its form, it becomes a row this version knows: the save writes every column the rule looks at.
Moved to the Trash it becomes one too, with a date that couldn't be read set to the time of the move; on SQLite a
value of the wrong kind in a column the Trash doesn't write (the title, say) keeps the row a draft until it is
saved. `Entry` reads a status it doesn't know as `Status::Unknown`.

`tests/unknown.rs` writes each such shape into each column it can stand in, on each database, and asks every door:
the two functions, every list as an editor, as the row's own author and as a contributor, the edit screen, a save
and the bulk actions. On SQLite it also writes three thousand dates broken at random, up to a megabyte long.

One spelling of a date is what makes SQLite's comparison of the texts the comparison of the moments. On SQLite,
write dates through the model, or as the framework spells them.

What the rule costs: no query was added for it on any page, and every page's count in "What a page costs" is what
it was. It is asked inside the queries that were there, of each row a count or a list passes. Measured with
20,000 posts, on debug builds, medians of fifteen requests, before the rule and with it:

| | PostgreSQL | MySQL | SQLite |
| --- | --- | --- | --- |
| The site's home page | 1.8 ms, now 2.1 | 2.0 ms, now 2.3 | 1.2 ms, now 1.5 |
| One post, by its slug | 1.7 ms, now 1.7 | 1.8 ms, now 2.0 | 1.0 ms, now 1.1 |
| An editor's list | 21 ms, now 24 to 29 | 33 ms, now 39 | 63 ms, now 310 |
| A contributor's list | 20 ms, now 35 | 31 ms, now 40 | 58 ms, now 280 |
| A contributor's search | 50 ms, now 64 | 66 ms, now 86 | 108 ms, now 550 |

On the three servers the rule is a few comparisons of each date. On SQLite it is a pattern match and one call of
SQLite's own date function for each of a row's three dates, which is where the time goes: the same condition
over 20,000 rows takes an optimised SQLite 50 to 60 ms for each pass (a debug build compiles SQLite itself
unoptimised, and is four to five times slower). A list makes one or two passes. Nothing here was measured on a
release build.

The date:

- Until an entry is published, its date follows its saves, so publishing it publishes it then and not on the day
  it was begun.
- A date typed into "Publish on" is taken as typed. A later one schedules the entry; an earlier one publishes it
  under that date.
- A published entry keeps its date until someone types another.
- A date still to come is kept through every save, published or not: that is the plan for the entry.
- Only someone who may publish chooses the date. For anyone else the field is shown and not read.
- "Publish on" takes a date from 1 January 1000 to 30 December 9999, as the clock in UTC has it. One outside is
  refused with a message that says so: stored, it would make the entry a row this version can't read.

The Trash:

- "Move to Trash" remembers what the entry was, which decides who may restore it or delete it for good. "Restore"
  gives a draft, whatever the entry was, as WordPress does since 5.6: it is published again by someone who may
  publish, from its form.
- An entry in the Trash has no edit screen and is not public. Restore it first.
- "Delete Permanently" deletes only entries that are in the Trash, and "Restore" restores only those. The admin
  offers every bulk action in every view, so both can be chosen anywhere: ticked entries that aren't in the Trash
  are left as they are, and the message says how many.
- Moving a published entry to the Trash frees its address at once, as in WordPress: another entry may be published
  under its slug, and the restored draft is given a number if it is published again.
- A page deleted for good gives its child pages to its own parent, as in WordPress, whoever those pages belong to
  and however many there are: the statement that moves them names the page they are under and not their keys, so
  it is no longer for a page with tens of thousands of children than for one with two
  (`a_page_is_deleted_however_many_child_pages_it_has` deletes one with 33,000 on SQLite and with 70,000 on each
  server; before, such a page could not be deleted at all). The log says how many there were and where they went.

A form opened before someone else's change saves nothing: the person is told, and gets the form again as the entry
is now. The check is made again inside the save's transaction, where nothing can slip in between. As the admin's
README says, a save that doesn't say what its form showed, from a script, is taken as it is.

## Titles

A title needs at least one letter, digit, punctuation mark or symbol, as Unicode files characters: `!!!` and `🎉`
are titles. One made only of spaces, of marks that go on another character, or of control and format characters
(the zero-width space and joiners, the soft hyphen) is refused, at an add and at a save. The admin itself refuses
a line break, a NUL, and the marks that change the direction text is read in.

That rule is Unicode's filing, and promises nothing about what a font draws. Unicode files a few characters that
draw as nothing among the letters and the symbols (the Hangul fillers, the blank Braille pattern, the musical
null notehead), and a title made of those is taken. A list of such characters was kept here once, and the next
review found two it didn't have; none is kept now
(`a_title_is_judged_by_unicodes_groups_and_nothing_else`, over every character there is).

## Slugs

A slug is the entry's name in an address: lowercase letters, digits and hyphens, at most 200 characters.

Only what is public needs an address of its own, as in WordPress. No two published or scheduled entries of one
kind share a slug: the table has a unique index on the kind and `public_slug`, a column that holds the slug while
the entry is published or scheduled and nothing otherwise, on all four databases. A draft, an entry waiting for
review and an entry in the Trash keep the slug their author asked for, whoever else has it: they take no slug away
from anyone. A post and a page may share a slug.

Whether a slug is taken is the database's to say, and it is asked: which slugs are taken is a comparison the
database makes, the way its unique index makes it. For the slugs the package writes (lowercase letters, digits and
hyphens) every database agrees. For a slug that something else stored with a capital or an accent they don't:
PostgreSQL and SQLite hold `Hello`, `héllo` and `hello` for three slugs, MySQL and MariaDB for one. So on those two
an entry published as `hello` beside a stored `Hello` is given `hello-2`, at its first save
(`a_slug_another_spelling_holds_is_taken_where_the_database_says_so`). Which entry a slug finds is narrower: the
entry whose public slug is that slug letter for letter, on every database (see "Reading what is published").

- Left empty, the slug is made from the title, by Spatie's sluggable package: `Crème brûlée` is `creme-brulee`,
  `Привет, мир` is `privet-mir`, punctuation is dropped. A title that leaves nothing, such as `!!!`, gives `post` or
  `page`. A slug made from a title is cut at 186 characters, which leaves room for a number.
- A slug that is typed goes through the same making, so `Our Team & Friends!` is `our-team-friends`. It is taken
  whole: one that comes out longer than 200 characters is refused, not cut.
- When an entry is published and another published or scheduled entry of its kind has its slug, it is given a
  number, from 2, as in WordPress: `hello`, `hello-2`, `hello-3`. The entry's slug is from then on the numbered one.
  A typed slug so long that a number doesn't fit is refused with a message that says so.
- A new title leaves the slug as it is. Empty the field to have it made again.
- A slug that something else stored otherwise (an import) stays as it is until someone changes it.
- A published or scheduled entry stays at its address through every save that sends its slug as the form showed
  it: a mended title moves nothing. That holds for a row whose address is not its slug, which only something else
  can have stored (see the import below): its form says under which slug it is published, and it moves to its
  slug's address when someone changes the slug, and then only
  (`a_published_entry_keeps_its_address_until_its_slug_is_changed`).

Which slugs are taken is asked in one query however many entries share a title, and not at all for an entry that
isn't being published. Twenty numbers are tried; past those the slug ends in a few characters made from the time of
the save. When two saves at the same moment choose the same slug, the index refuses the second: that person is
told, and saves again. The more arrive together, the more are sent back: of eight adds of one title, published in
the same moment, a review saw two to five added on PostgreSQL and one or two on MySQL and MariaDB, the others
sent back to their forms with that message, and never two rows with one public slug.

Left as it is: scheduled entries hold their slugs, so whoever may publish can use the numbers up. The reviewer had
an author schedule twenty-one posts called "Summer Sale" for 2031; the editor's "Summer Sale", published that day,
came out as `summer-sale-hpb10e2i4o`. The editor can type another slug. Nothing here limits how many entries one
person schedules under one title.

A row written through `Entry` gets its `public_slug` from its status and its slug as it is written. A row that an
import writes straight into the table is public once its status is `publish` and its `public_slug` is set. Its
address is its `public_slug`, whatever its `slug` says: that is what `find_published` finds it by, and what a page
that links to it writes into the link.

## Pages

A page has a parent and an order among its siblings. Pages go ten levels deep: a save or a move that would make an
eleventh level is refused with a message that says so, and the parent picker offers the pages that have room.

A move holds the moved page's own row and no other, as a save of anything does: nothing locks the tree. So two
moves at the same moment can each put a page under the other, or make an eleventh level, as they can in
WordPress, and whoever sends two moves at once can do it at will. The reviewer measured it (review f2, debug
build): two pages each moved under the other in the same moment were left in a loop in 13, 14 and 13 of 20 tries
on PostgreSQL, MySQL and MariaDB; three pages in 19 or 20 of 20; twelve levels in 16 of 20. Someone who holds
`edit_pages` and `delete_pages` alone looped two of their own pages in three tries, and deleting one of them left
the other as its own parent with an editor's published page under it.

What that costs is the shape of the tree, and nothing else: the package reads the tree in one pass over the pages,
goes no deeper than the limit and passes each page once, so a screen takes time in step with the number of pages
whatever shape the rows are in (`a_tree_in_any_shape_opens_and_can_be_mended`,
`a_walk_costs_no_more_for_the_worst_shape_of_tree`); the pages of a loop are offered in the picker like any top
page, and each can be moved again. A parent that isn't there, or isn't a page, is read as no parent: the page is a
top page, and saving its form makes it one in the table.

A page keeps the parent it has among its choices, so its form saves as it is shown. A page can stand under a
parent that would not be offered to it: one its author isn't shown (a deleted page's children go to its parent,
whoever they belong to), one in the Trash, or one that two moves at once left it too deep under. Such a parent is
offered to that page alone, and one the person isn't shown is offered without its title, as "(a page you are not
shown)" (`a_page_left_under_a_parent_its_author_is_not_shown_saves_as_shown`).

An application that builds a menu from `parent_id` reads rows that may be in any of those shapes, and should walk
them the same way: stop at a depth, and at a page already passed.

## Reading what is published

The application's pages use two functions. Both hand out entries that are published and whose date has come, and
nothing else: no draft, no entry waiting for review, none from the Trash, none scheduled for later, and no row
under a status this version doesn't know.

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

`text` there is the application's own escaping (`&`, `<`, `>`, `"`, `'`), or its template engine's.

**Escape everything but the body.** The title, the excerpt, the slug and whatever else a page prints of an entry
are text, and a row that something else wrote can hold anything in them: `site/src/pages.rs` shows it, and
`site/tests/pages.rs` plants such a row.

**Link an entry by its `public_slug`, as one segment of a path.** That is the name `find_published` finds it by;
`slug` is what its author asked for, and is the same for every entry the admin wrote. In a link it is
percent-encoded, as any text put into a path is: `site/src/pages.rs` has the few lines, and
`the_home_page_links_each_entry_by_the_address_it_answers_at` follows each link for stored addresses with a space,
`?`, `#`, `%`, `/` and an accent in them.

**The body is HTML, printed as it is stored, and it is not always filtered.** As in WordPress, whoever holds the
admin's `unfiltered_html` capability saves the HTML they wrote, scripts and styles included: as installed, an
administrator and an editor. They are trusted with the site's pages, and what they write runs in every visitor's
browser. Everyone else's body (an author's, a contributor's) is filtered by the admin before this package is handed
it, by `otwdesign_admin::filter_html`: see "Formatted text" in the admin's README for what is kept.
`ADMIN_UNFILTERED_HTML=false` filters everyone's. So a stored body was written by someone trusted with the site,
or by the filter (`a_body_is_stored_as_its_writer_may_write_it_and_the_rest_as_text`). Two things follow:

- Give `unfiltered_html` only to people you would hand the site's templates to. Taking it away from a role
  filters what that role saves from then on, and changes nothing already stored.
- An entry written to the table by anything else, such as an import or the application's own code, is stored as
  written. Filter its body with `otwdesign_admin::filter_html` first, unless its writer is trusted as an editor is.

- `published(kind)` is a query, newest first, so a page takes what it shows: add `.limit(..)`, `.offset(..)` or a
  `.filter(..)` of your own, then `.get()`; `.count()` is the number for a pager. Don't `.get()` every entry with
  its body to show ten titles.
- `find_published(kind, slug)` is one entry or `None`. An entry is found under its public slug's own spelling and
  no other, on all four databases: MySQL and MariaDB hold `Summer-Sale` and `summér-sale` for the slug
  `summer-sale`, and MariaDB `summer-sale ` with a space after it too, and the row they find is held against the
  slug that was asked for before it is handed out. So one entry answers at one address, and no two entries at
  one. A slug that something else stored with a capital or an accent has a page under that spelling
  (`an_entry_is_found_under_its_public_slugs_own_spelling_and_no_other`). The slug is compared as it is handed
  in: a route that takes it from an address hands in what the framework decoded.
- Neither hands out an entry before its date, whatever wrote the row and however its date is spelled, and
  `.count()` counts what `.get()` hands out. PostgreSQL, MySQL and MariaDB keep a date as a moment. SQLite keeps
  it as text and compares it as text: there a date in another spelling than the framework's makes the row one
  this version doesn't know, which is public never (see "Rows this version doesn't know").
- Neither is ever an error for what a row holds: a row the package can't read is left out.
- A route that shows entries is the application's, with the application's rules. These functions check no
  permission: what they hand out is public.
- A page that caches what it shows should remember that a scheduled entry appears by the clock, with no event to
  clear a cache on.
- `Entry` is a Laravel model, for an application that needs more: `parent_id` and `menu_order` to build a menu of
  pages, `author_id` for a byline. Queries of the application's own that don't start from `published` see every
  entry, drafts included. They are also where a row of a type this version doesn't know is an error: the model
  can't read one, and the package's own screens and functions never ask for one.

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
| Adding a post as a draft | 5 (6 on MySQL, which reads the new row back) |
| Adding a post that is published | 6 (7 on MySQL): one more, for the slugs that are taken |
| Saving a post | 8; 9 when it is published under a slug it didn't have; and one more when the form says what it showed |
| Adding a page under another | 6 (7 on MySQL) |
| Moving a page under another | 11 |
| Moving entries to the Trash | 10 at most: one statement for each status among them |
| Restoring entries, or deleting posts for good | 8 |
| Deleting pages for good | 9, and one more for each page that takes their children: 10 when they had one parent |

The numbers don't grow with the number of entries, authors or pages, and `tests/queries.rs` holds each to its
number. A save's count includes what the admin itself reads of the form before it hands the save on, and the
account and its grants read again inside the transaction.

A bulk action reads the ticked entries twice, which is the one query each has more than before the second review:
once with nothing held, to find the entries that are the person's to act on, and once to hold those. A row this
version doesn't know, moved to the Trash, takes a statement of its own.

Three costs do grow, each inside one query:

- The counts above a list are one grouped query over the entries of the kind that the person is shown.
- A page's form reads the id, title and parent of every page, to offer the parents and to keep a page from being put
  under itself or too deep. A save that moves a page under another reads them once more, after it holds the page.
  Neither holds them: see "Pages". What is then done with them takes time in step with their number. Left as it
  is: every page form carries every page's title, and whoever can add pages can make that large. The reviewer
  measured a release build with 100,000 pages of 200-character titles: one form is 22 MB and takes 0.27 s, and
  sixteen asked for at once took the process from 29 MB to 1.17 GB and a visitor's home page to 1.3 s.
- The list never reads a body. An edit screen and a save read the one entry's.

Nothing is cached or kept between requests.

With a `before` callback on Spatie's registrar, or wildcard permissions, the admin asks Spatie about each
capability by itself (see "What a request costs" in its README), once in a request. A list and a form then ask
about the four capabilities for editing, and a bulk action about the three for deleting and one for editing. A
change asks again inside its transaction, of the account as it is then: the same ones, `access_admin`, and for a
bulk action the list's capability.

## What is logged

Adding, saving, trashing, restoring and deleting an entry each leave a line through `tracing`, at `info`, with the
actor's id, the entry's id, the kind and the status or action, and nothing that was typed. When deleted pages had
child pages, one more line for each page that took some says which deleted pages they were under, which page they
went to and how many they were. They are counted and not named, since a page may have any number of them: each is
found afterwards under its new parent, with the time of the deletion as its `updated_at`. A change runs to its end and leaves its line whatever becomes of the
request: a client that hangs up while its add, its save or its bulk action is on its way stops neither. A change
that is refused leaves no line (`tests/record.rs`).

Left as it is: the line is written by the process, after the change is kept. A process that is killed between the
two leaves the change without its line: the reviewer killed the process eight times under load, and 14 of 7,244
adds that were kept had no line. And since a change is carried out after its sender has left, a client that sends
many and leaves has them all carried out one after the other: nothing here bounds how many wait (the reviewer sent
3,000 abandoned saves of one entry; 406 were carried out, and a visitor's page was never slower than 0.05 s; a
later review sent 800 saves of 300 kB each and left after 0.6 s: 575 were carried out, and a visitor's page took
1.2 s at worst). A limit on requests in front of the admin is the application's to set.

## Databases

Everything here runs on SQLite, PostgreSQL, MySQL and MariaDB, and the tests run on all four. MySQL and MariaDB read
`Publish` and `publish` as one text. A status and a kind are compared by their own spelling as well, so a row that
something else stored under `Publish` is public on no database and is the draft described under "Statuses", and a
row under a kind of its own is in neither screen. On SQLite one writer works at a time, whatever the rows.

### What a change holds

A change holds the rows of the entries it changes: the entry a form saves, and the ticked entries that are the
person's to act on. When pages are deleted, one more statement gives their child pages a new parent, and holds each
child as it writes it.

- **Nobody holds a row by ticking it.** A bulk action and a save first read with nothing held, by what the person
  held when the request arrived, and hold only rows that are theirs to act on. The rule is then asked again, of the
  held row and of what the person holds now. Before, every ticked row was held first: a contributor ticking two
  hundred of an editor's hidden drafts, twenty requests at a time, changed nothing and kept the editor's actions
  waiting up to 5.1 s and a visitor's page 3.0 s on PostgreSQL (measured here, debug build, the reviewer's probe);
  now 0.06 s and 0.02 s. `a_row_is_held_only_once_it_is_the_persons_and_rows_are_held_in_key_order` reads it from
  the statements sent, and `tests/concurrency.py` has another session hold a hidden row while a contributor ticks
  it, and then ticks forty posts of their own: the answers come back while it is still held.
- **Rows are held in the order of their keys, on every database**, so two changes over the same entries never
  each wait for a row the other has. PostgreSQL holds rows in the order a read returns them. MySQL and MariaDB hold
  every row a statement passes on its way, a write's as well as a read's, and choose that way themselves: there the
  read that holds rows and every write of rows named by their keys is told to go by the key, and then passes the
  rows it names and no others. Without either, bulk actions over the same posts ended each other: with eight
  people each ticking a hundred of two hundred posts fifteen times (debug build), the server ended 78
  transactions on PostgreSQL with the order left out, and 48 on MySQL and 137 on MariaDB with the order asked
  for and the writes left to choose their way, and answered 12, 5 and 22 of 120 actions with an error. With
  both, none on any of the three. That load is a round of `tests/concurrency.py`, which reads the server's own
  count of deadlocks, and `a_row_is_held_only_once_it_is_the_persons_and_rows_are_held_in_key_order` reads the
  order and the way from the statements sent, on each database.
- **One statement names its rows by what they are, and not by their keys:** the one that gives a deleted page's
  child pages to its parent. A page may have more children than a statement takes values (32,766 on SQLite, 65,535
  on the three servers), and while that statement named each child, whoever may add pages could make a page of
  someone else's impossible to delete. Now it names the page they are under. On PostgreSQL it asks for them in the
  order of their keys; on MySQL and MariaDB it is told to go by the index on the parent, and so passes the pages
  under the deleted ones and no others. What it can't do is hold the children before the page above them is held.
  So a deletion and another change over those children can each hold a row the other asks for next, and the
  database then ends one of the two, which is run again (the next point). Measured on a debug build, with
  `a_page_deleted_while_its_child_pages_are_changed` of `tests/concurrency.py` (a page with two hundred child pages
  deleted while five other people trash, restore and save those children, forty times on each server): the server
  ended 42 transactions on PostgreSQL, 35 on MySQL and 38 on MariaDB, each was run again, and none of the 1,000
  requests on each server was answered with an error; every child stood under the deleted page's parent.
- **A change the database ends is run again**, up to three times, from the start, reading again everything that
  decides it. That is a second line: bulk actions over the same entries, in the order of their keys, never need
  it. Two things do. One is what a unique index does on MySQL and MariaDB when several changes publish under one
  slug in the same moment and one of them is taken back. The other is a deletion of pages while their child pages
  are being changed, as said above. A change the database goes on ending is answered with an error and has changed
  nothing (`a_change_the_database_ends_is_run_again_up_to_three_times` hands a change SQLite's own refusal once,
  twice, three and four times).

Left as it is: a page put under a page that is deleted in the same moment keeps that parent, and is read from
then on as a top page.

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

The admin is a path dependency: clone its repository beside this folder, as `laravel-admin-rust`.
The workflow in `.github/workflows/ci.yml` checks the admin out at the commit this package was last tested
against, `31a36a1` of its `main`. Left as it is: that pin is moved by hand when the admin moves, and the job
can't run until the secret it reads the admin with exists. The workflow has never run.

`./test-all.sh` runs everything CI runs: a check of its own start script, `cargo fmt`, `cargo clippy`, the Rust
tests on SQLite, PostgreSQL, MySQL and MariaDB, and a check of requests sent at the same moment
(`tests/concurrency.py`) against the small application in `site/` on each of the three servers. The servers are
containers from `tests/databases.yml`: the Compose project `content-tests`, on ports 54771, 33771 and 33772 of
this machine. No variable names another project or port.

`./test-all.sh --quick` is the part of it that needs no Docker, a few minutes long: format, lint, the Rust tests on
SQLite and a reading of what the crate would publish. Run it before a push, and the whole script before a release.

The script never starts, stops or removes a container. It asks for all three running and healthy, and otherwise
prints how to start them and stops:

```sh
docker compose -p content-tests -f tests/databases.yml up -d --wait      # before
./test-all.sh
docker compose -p content-tests -f tests/databases.yml down --volumes    # when you are done
```

Those servers take no password. Their ports are published on this machine's own address, 127.0.0.1, so nothing
on the network reaches them. Another container on the same Docker engine does: while the tests ran, the reviewer
reached the PostgreSQL server from a container at `host.docker.internal:54771`, as a superuser. Keep nothing in
them that a container you run shouldn't read, and remove them when the tests are done.

The script makes and drops the databases `content_tests` and `content_e2e`, and the copies of the first that the
framework makes (`content_tests_<number>` and `content_tests_unit_<number>`). It touches no other, and two runs at
once would share those names.

A plain `cargo test` runs on SQLite in memory. To run it on a server, name a database on it:

```sh
CONTENT_TEST_DATABASE_URL=mysql://root@127.0.0.1:33771/content_tests cargo test --workspace
```

Run that way, by hand, it leaves the framework's copies of the database on the server: `./test-all.sh` is what
drops them.

To look at the screens in a browser:

```sh
E2E_PASSWORD='<a password you choose>' ./e2e/serve.sh
```

Then open http://127.0.0.1:8771/admin and sign in as `admin@example.test`, `editor@example.test`,
`author@example.test`, `contributor@example.test` or `subscriber@example.test` with that password. The script
empties the database it runs on. So it runs on its own SQLite file, or, with `E2E_DATABASE` set to `postgres`,
`mysql` or `mariadb`, on the database named `content_e2e` on that server of `tests/databases.yml`, and on nothing
else: it takes no address and no port, and stops when `E2E_DATABASE_URL` is set. It starts the binary that cargo
reports it built.

There are no browser tests in this version: the screens are the admin's own pages, which its browser tests cover.

## License

GNU General Public License, version 2 or (at your option) any later version; see [LICENSE](LICENSE) and
[NOTICE](NOTICE). Copyright 2026 OTW SRL.

This package is built with OTW Admin, which is under that licence because the editor it ships for formatted
text, TinyMCE, is; so this package is too. Two things follow for an application, as the admin's README says.
Built with these crates and handed to someone else, the application's program is under the GPL too; running it on
your own servers hands it to nobody. And some crates the framework itself is built with are under the Apache
License 2.0 alone, which goes with version 3 of the GPL and not with version 2, so such a program is distributed
under version 3 or later.
