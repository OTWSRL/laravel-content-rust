# OTW Content for Laravel Rust

The content of a site, for [OTW Admin](https://crates.io/crates/otwdesign-laravel-admin), the WordPress-style admin panel for
[Laravel Rust](https://laravel.com/rust), as a package. It adds a Posts screen and a Pages screen to the admin, with
WordPress's statuses, its five roles' rights and its wording, files posts under categories and tags, and brings what is
published to the site.

Posts and pages are the two types of content it comes with. An application, or another package, adds types of its own in a few
lines: documents, products, events ("[Content types](#content-types)").

What it leaves out is listed [at the end](#not-in-this-version). Laravel Rust is itself in beta (0.7), so expect changes.

What is published gets to visitors in one of two ways. [A theme draws the site](#a-theme-draws-the-site): one line in the
application, and posts, pages, lists, a feed and a sitemap are there. Or the application has pages of its own, which
[read content](#reading-what-is-published) through `published`, `find_published` and the functions beside them, and show it
however they like. Without a theme the package has screens in the admin and nothing else, and no page of the site's.

Who may do what is [Spatie's](https://github.com/spatie/laravel-permission-rust) to say, as everywhere in the admin:
each capability here is a Spatie permission, and every check asks the admin, which asks Spatie. Slugs are made by
[Spatie's sluggable package](https://github.com/spatie/laravel-sluggable-rust), and categories and tags are kept in
[Spatie's tags package](https://github.com/spatie/laravel-tags-rust): in its tables, written through its calls.

## Installing

The admin comes first: install it as [its README](https://crates.io/crates/otwdesign-laravel-admin) says, with
Spatie's tables migrated. Then add the crate:

```toml
[dependencies]
otwdesign-laravel-content = "0.4"
```

This crate and the admin are built on `laravel-rust` 0.7, and the application has to be on 0.7 too, with that one
framework in its lock file: the admin's README says under "Installing" when a lock file holds two, which doesn't
compile, and the step that puts it right.

Register the provider beside the admin's own in `src/app.rs`, with the same user type:

```rust
.with_providers(|providers| {
    providers.add(otwdesign_admin::service_provider::<User>());
    providers.add(otwdesign_content::service_provider::<User>());
})
```

The provider brings its migrations and Spatie's sluggable and tags providers along. The admin's provider is the
application's to add, with whatever middleware it puts on its admin.

Then:

```sh
cargo run -- migrate              # creates content_entries, content_terms, content_state, content_revisions, content_autosaves, content_settings, content_old_addresses, content_templates, content_changes, content_menus, content_menu_places and content_menu_items, and Spatie's tags and taggables
cargo run -- admin:install        # creates the capabilities below and gives them to the roles
```

Where the application runs as production, which is what it does when `APP_ENV` is not set, `migrate` asks before
it runs: `migrate --force` is the command for a deployment. The application needs its `APP_KEY` there too (`cargo
run -- key:generate --show` prints one to set): without it every admin page is an error, though the application
starts. Every copy of the application that serves the same site has the same key. It also needs the framework's
`APP_URL`, the address the site is reached at (in production a request under another host name is answered with a
bare `400`), and `DB_CONNECTION`, the database driver it was built with: the admin's README, "Installing", says
what each does when it is left out.

There are nine migrations. The first makes the table `content_entries`, and is never edited: a change to a
table is a migration of its own, with a test that runs it on a table as the earlier ones left it, rows included.

The second is such a change, for MySQL and MariaDB. There a table takes the character set of the database it is made
in, and the first migration named none: in a database whose set is `utf8mb3` or `latin1`, a title or a body with
an emoji in it was answered with an error (or, on a server told not to be strict, stored as `?`). The second
migration converts the table to `utf8mb4` when the table or one of its text columns is in another set:

- every row reads afterwards as it did before, and the table then takes any character;
- a converted column gets the next size of column up where it is a `TEXT` kind (the body `LONGTEXT`, the
  excerpt `MEDIUMTEXT`), as these servers do when they convert, and one collation is named for every text
  column: the one the columns that are `utf8mb4` already have, so that none of those is changed; with no such
  column, the table's own when the table is `utf8mb4`; and otherwise none, which gives the columns the
  collation the server gives `utf8mb4`;
- where the text columns that are `utf8mb4` already have more than one collation among them and another
  column is in another character set, there is no one collation to name. The migration then changes nothing
  and stops, naming the columns to convert by hand (`alter table content_entries modify ...`); after that,
  `migrate` has nothing left to do there;
- where every text column is `utf8mb4` already and only the table's own default is another character set,
  the default is set and no column or row is rewritten;
- the table is rewritten, which on a large table takes as long as copying it;
- a table whose rows are in InnoDB's `COMPACT` or `REDUNDANT` format is given `DYNAMIC` rows in the same
  statement, which is what both servers give a new table unless told otherwise. In those two formats an index
  holds 767 bytes of a column, the unique index on the public slug needs 800 in `utf8mb4`, and the conversion
  alone is refused there, on every run of `migrate`;
- a table that is in `utf8mb4` already is left exactly as it is, whatever collation its owner chose and whatever
  the server's `sql_mode` says, and so is every table on PostgreSQL and SQLite, where the migration sends
  nothing. (It asks for the character sets by name and not with a pattern, which a server with
  `NO_BACKSLASH_ESCAPES` reads as matching nothing.)

`the_table_holds_any_character_whatever_set_its_database_has` runs the migration's own function on a table put back
into each of the two sets, with a row in it. `migrate` itself was run by hand on MySQL 8.4 and MariaDB 11.4, on
databases created `utf8mb3` and `latin1`, in strict mode: the emoji that was refused before is stored after, the
row from before reads the same, and a second `migrate` finds nothing to do. Before 0.1.1 it was run so on both
servers on thirty tables as 0.1.0's own `migrate` left them, with rows in them: ten other character sets,
`COMPACT`, `REDUNDANT` and `COMPRESSED` rows, outside strict mode, with `NO_BACKSLASH_ESCAPES` and `ANSI`, and
the tables of mixed columns described above. If the table holds two public slugs
that the old collation told apart and the new one doesn't (`hello` and `Hello` under a `_bin` collation), the
server refuses the conversion with its duplicate-entry error and leaves the table as it was: change one of the
two, and run `migrate` again.

The third is for categories and tags. It makes `content_terms`, a row for each category and tag with what Spatie's
tables have no place for: a parent, a description, a slug that is unique, and which category is the default. It makes
`content_state`, of one row, which every change of the tree of categories holds. And it
makes Spatie's own two tables, `tags` and `taggables`, by that package's own function, when the database has
neither:

- an application that uses Spatie's tags already keeps its tables as they are, and its own tags beside these. The
  package's have types of their own, `content_category` and `content_tag`: a tag of any other type is on none of its
  screens, in none of its suggestions and in no page, and nothing here renames or deletes it. The application's own
  migration for them has to come first by its name, as one of a date before `2026_12_25` does; one of a later date
  that calls `spatie_tags::migrate` finds the tables made, and fails: take that call out;
- where a table named `tags` or `taggables` is something else's, or only one of the two is there, or one named `content_terms` or
  `content_state` is the application's own, the migration changes nothing and stops. That table needs another name, and on
  PostgreSQL and SQLite so do its indexes, which `migrate` names: rename them with all their rows, and run `migrate` again
  (`tables_of_the_applications_own_make_way_as_it_is_said`);
- a run that was cut short, by a stopped deployment say, may have left tables behind on MySQL and MariaDB, which keep each
  one as it is made. The next run drops none of them, since another copy of the application may be making them at this
  moment: it stops, and says which there are and what to do. Of Spatie's two tables one alone is such a one too; the
  indexes the second one lacks are made.

The fourth adds a column to `content_entries`, `featured_media`: see "Upgrading from 0.1" for what that takes on a
table with entries in it.

The fifth is for what entries said before and what somebody types ("Earlier versions, and what is typed"). It adds three
columns to `content_entries` and one to `content_state`, and then makes `content_revisions` and `content_autosaves`.
Where the application has a table by one of those two names it changes nothing and stops, and says what to do, as the
third does. The columns come first since they wait for whoever is at the entries, and that is where a run is most likely
to be cut short: the next run goes on there by itself, also on MySQL and MariaDB. One that was cut short later leaves a
table on those two, and the next one says what to do (`a_run_that_was_cut_short_is_made_good_wherever_it_ended` ends one
after each of its statements).

The sixth and the seventh make one table each and change no other: `content_settings`, for Settings → Reading, and
`content_old_addresses`, for [the addresses that entries had before](#an-address-that-an-entry-had-before). Where the database has a
table by that name they change nothing and stop, and say what to do, as the third does. The second of the two names its entries in
a foreign key, so on the three servers it waits for a save that is on its way. On PostgreSQL and SQLite whoever reads meanwhile reads
on. On MySQL and MariaDB whoever comes to the entries after it waits behind it, for as long as that save takes
(`whoever_reads_and_saves_while_the_table_is_made_is_let_through`).

The eighth is for [a theme](#a-theme-draws-the-site), and a site without one never asks what it makes. It adds eight columns to
the one row of `content_settings`, and makes two tables: `content_templates`, for the template that was chosen for a page, and
`content_changes`, of sixty-four rows, by which every copy of a site knows that something was changed. It stops in the way of the
third where the database has a table by one of the two names, and waits for a save as the seventh does.

The ninth is for [menus](#menus), and makes three tables: `content_menus`, `content_menu_places` and `content_menu_items`. It
stops in the way of the third where one of the names is taken (`tests/menus_migrated.rs` has an application's own table there, and
a run that was cut short after each of its statements). None of the three points at a table that was there, so nobody waits for
it and it waits for nobody (`nobody_waits_for_the_tables_and_they_wait_for_nobody`).

A site with [a search for visitors](#a-search-for-visitors) gets one migration more, which makes the table `content_search`. Any
other has neither (`a_site_without_a_search_has_no_table_and_asks_nothing_more`).

Neither the tables, their indexes nor a migration's own name, which `migrate` writes into the application's
database, says whose the package is: see "Under another name" in the admin's README.

`admin:install` can run any number of times, as the admin's README says. If the application already has Spatie
permissions under one of the names below, such as `edit_posts`, it stops and names them: see "Installing" there.

The users' key must be an integer, as the admin asks: with any other key the application does not compile. An entry keeps its author's key in `author_id`.

### Settings

| Variable | Default | What it sets |
| --- | --- | --- |
| `CONTENT_TIMEZONE` | the site's | The time zone a publish date is typed and shown in, such as `Europe/Rome`. Unset, it is the admin's, `ADMIN_TIMEZONE`. |
| `CONTENT_LOCALE` | `en` | The language the names of categories and tags are stored under, such as `it` or `pt-BR`. |
| `CONTENT_REVISIONS` | `25` | How many earlier versions of an entry are kept: a number, `none` or `all`. Anything else stops the application when it starts. |
| `CONTENT_POST_ADDRESS` | with a theme `/blog/{slug}` | Where the site shows a post: see "Where the site shows an entry, and previews". Without it, and without a theme, nothing links there. |
| `CONTENT_PAGE_ADDRESS` | with a theme `/{path}` | The same for a page: `/{slug}`, or `/{path}` with the pages above it, see "Pages under others". |
| `CONTENT_CATEGORY_ADDRESS` | with a theme `/category/{slug}` | Where a theme lists the posts of a category. A site without a theme says here where its own list is, if it has one: a [menu](#menus) then links to it. |
| `CONTENT_TAG_ADDRESS` | with a theme `/tag/{slug}` | The same for the posts with a tag. |

A type that was added says in the code where the site shows it ("Content types").

Laravel has no time zone setting of its own, so the site's is the admin's: `ADMIN_TIMEZONE` alone is enough for every package.
Entries are stored with a moment in time, so changing either later
changes how each date reads and moves none; the month an entry is filed under in the list is set when the entry is
saved, and an address that lists a month finds the entries it found before. A name that the time zone database doesn't have stops the application when it starts. The check is that
database's own, so the odd names it holds, such as `Factory`, pass.

Spatie's tags package keeps a name for each language, and is asked for one on every call. This version of the package
knows one language for the whole site, and that is `CONTENT_LOCALE`: letters, digits, `-` and `_`, thirty-five
at most, or the application doesn't start. Choose it once, before the first category. Changed later, a name stored
under the old one is still shown, and is searched and sorted by no more until it is saved again. The two settings
of Spatie's package, `TAGS_TABLE` and `TAGS_MORPH_NAME`, are followed.

### The size of a body

A body may be 500,000 characters of HTML, and the table holds that many on SQLite, PostgreSQL, MySQL and MariaDB
whatever the characters are: on MySQL and MariaDB that is the second migration's doing where the database is not
`utf8mb4` (see "Installing"). Laravel reads a request of up to 2 MB, and the form sends a body as it is written:
half a million characters fit in any script (499,990 emoji, the widest characters there are, make a request of
2,000,122 bytes, sent from Chromium and stored whole). A quote, a backslash and a line end take one byte more in
the request, so a body near its limit in both ways, wide characters and a great many of those, can pass 2 MB: such
a request is answered `413` by the framework before the admin sees it, and a client that is still sending may see
the connection close in place of the answer. A site that meets that raises the limit on the admin:

```rust
use laravel::http::middleware::LimitBody;

providers.add(otwdesign_admin::service_provider::<User>().middleware(LimitBody::megabytes(8)));
```

The middleware stands on every route of the admin, and the raised limit is for the forms that carry a body:
adding and saving a post or a page (and a record of any other list the admin has). The admin keeps the forms
that need no such room small whatever the application gives it: signing in and out, the password asked for
again and a person's own profile take 64 kB, and a bulk action a full page of ticked rows. And it takes a change
longer than 64 kB only from someone who is signed in: anyone else is answered `413` before the body is read,
at the sign-in page as at every other address of the admin. What stays: someone signed in to the application,
whatever they may do in the admin, can have a body read up to the raised limit before they are refused. (The
admin's README, "The application's own rules", says the same; `a_raised_limit_is_for_the_forms_that_carry_a_body`
sends both.)

### A body is kept only as it was written

A body is HTML that a page prints as it is stored. Cut short inside a tag it is no longer safe, whoever wrote it:
the tag is left open, and someone's next text can finish it with a handler of their own, a script on the site.
That is so for a body the admin's filter wrote (an Author's or a Contributor's as installed) and for one an Editor
saved: an Editor's change to a Contributor's post is a body that holds what the Contributor wrote. A database can
store something else than it was sent. MySQL and MariaDB cut a text that doesn't fit its column or its
connection's character set, outside strict mode and, for a statement with `IGNORE`, in it; a column in the
character set `tis620` stores another character in place of one above U+FFFF, and that character can be a `<`.

The table as this package makes it holds every body the form takes, in `utf8mb4`, and both servers start in strict
mode. Neither is this package's to keep that way: the table is its owner's to change, and a connection is the
application's. No setting answers for one text. So a change that writes a body reads it back from the row, inside
its own transaction and right after the row is written, with one statement: the server's SHA-256 of what the row
holds, held in the application against the SHA-256 of the body that was sent
(`otwdesign_admin::stored_as_written`). Where the two differ the change is undone, nothing of the save is kept,
and the form comes back with the body's own error: "Body was not saved: the database could not store this text as
it was written. It is too long for where it is kept, or has a character that can't be kept there, and formatted
text that is cut short or changed isn't safe to show." A body that fits is stored, in strict mode and outside it.
In strict mode a body that doesn't fit is the server's own refusal before anything is read back: an error,
with nothing stored.

- **What is read back, and what it costs:** a body a change writes, whoever makes the change: every add with a
  body, and every save whose body is not the one the entry held. That is one statement more on MySQL, MariaDB and
  PostgreSQL for such a change, and none on SQLite, which keeps what it is handed. Nothing is read back for a save
  that leaves the body as the entry holds it, by anyone, nor for a change with no body
  (`a_body_a_change_writes_costs_one_statement_where_it_is_read_back` holds each of those numbers).
- **A body a save leaves alone is not written.** The statement names no body then: written again, it would be read
  again by the connection of the moment, with nobody reading it back. On connections that don't carry an emoji a
  change of the title once stored `????` in its place on MariaDB; the body stays as it is now, whoever saves
  (`a_body_a_save_leaves_alone_is_not_written`). In a row this version doesn't know (something else wrote it) every
  column is written, and the body then read back
  (`a_row_this_version_does_not_know_has_its_body_written_and_read_back`).
- **Nothing is remembered, and nothing is asked of a server's settings.** The body is read on the connection
  that wrote it, so the rest of the pool plays no part. There is nothing here to fill, and nothing that holds.
- **The screens tell the admin that they check** (`Resource::checks_what_it_stored`). A screen that didn't would
  be handed no formatted text at all, from anyone.
- **Who it turns away:** anyone, an Editor and an Administrator too, for a body the database did not hold as
  written. What they wrote comes back in the form.
- **A table whose engine undoes nothing.** The package makes its table in the server's default engine, InnoDB on
  both servers, and its changes count on transactions. Should the owner have made it MyISAM, an add that is
  undone removes its row first, and a save writes back the body the row held; the other columns of that save
  stay as written, as everything does on such a table.

`a_body_is_read_back_where_it_was_written` puts every connection of the tests' pool outside strict mode and has an
author and an editor add and save a body that fits: stored, and read back once each; a save that leaves the body
alone reads nothing. In `a_body_the_row_does_not_hold_as_written_is_not_kept` the connections say they speak
`latin1`, in strict mode, and the server stores other characters for an accented letter without an error: refused
for the author and for the editor, nothing stored, the entry as it was, on MySQL and on MariaDB. In
`a_body_the_connection_cannot_carry_is_not_kept` they speak `utf8mb3` outside strict mode: MariaDB and MySQL 8.0.19
would store `????` where an emoji stood, and an author's and an editor's add are refused; MySQL 8.4 refuses the statement.
And in `an_editors_change_to_an_authors_body_is_read_back_too` the connections read their statements as `utf8mb3`: an
editor's change to an author's stored body, with an emoji the connection doesn't carry, is refused on MariaDB and MySQL
8.0.19 with the entry as it was and the old body written back first; on MySQL 8.4 it is the server's error.

### Bodies that were stored before 0.1.1

Under 0.1.0, on MySQL or MariaDB outside strict mode, a body that didn't fit was stored cut, and it is still in
the table: until a person finishes it, what a page prints after it can be read as part of what it left open, which isn't safe
to show. `content:cut-bodies` lists the entries whose body may end unfinished (inside a
tag, an attribute or a comment, or inside the content of a style, a script or the like), one a line on standard
output: the id, the type, the status and the title, each of the last three as a quoted string, so that nothing a
row holds is read by the terminal or makes a line of its own, and what to do with it. It reads every row of the table:
the sizes first, twenty at a time by key, and then the bodies in groups of at most 8 MB together. It changes nothing,
and ends with 1 when it lists any and with 0 when there are none.

| The line ends with | What to do |
| --- | --- |
| `open it` | Open the entry in the admin, find the last tag, comment, style or script of the body on the Text tab, the one that is never finished, finish it or take it out, and save. Do it as someone who may write any HTML (an Editor, an Administrator): a change by anyone else is filtered whole, and takes the scripts, frames and classes out of a body an Editor wrote. |
| `restore it from the Trash first, or delete it for good` | An entry in the Trash has no form. |
| `in the database: …` | No form can: no screen opens an entry of that type or number (a key of nought or less), the body is larger than a form sends back (over 2 MB as it is sent, where a quote, a backslash and a line end take two bytes), too large for the command to read (over 8 MB), or no text at all. |

**No save finishes a body by itself**: a save of the title leaves the body as it stands, and the entry on the list. A
change to the body that leaves its end open is refused, whoever makes it. A body with an SVG picture, a formula, a select, a template or a frameset in it can be listed and
be whole: a browser reads some of what stands inside those another way, and the command names it when either way ends
unfinished. Look at its end and leave it.

## Upgrading from 0.4

- **Run `migrate` before the new program answers.** It makes six tables and adds columns to `content_settings` ("Installing").
  Until `content_old_addresses` is there an address that leads nowhere is an error page in place of a `404`, and so is a save that ends the address of a published entry, which
  changes nothing. Everything else answers (`before_the_migration_only_what_needs_the_table_fails`). The old program goes on
  working beside the table, as it does while a deployment replaces one copy after another; an address that a save of its ends isn't
  kept.
- **An address that an entry had before leads to it** ("An address that an entry had before"). A page that asks `find_page` and sends
  on where the answer says `moved` does so for these too, with nothing to change. One that asks `find_published` is as it was. Nothing
  is kept of addresses that ended before this version.
- **It costs one statement** where `find_page` finds nothing, and one in a save that ends an address. A page of the site that finds its
  entry costs what it did, and so does every screen of the admin and every other save. A test of yours that counts the statements
  of a `404` finds it.
- **`Kind` has more than two values.** An application adds types of its own ("Content types"), so a `match` on a `Kind` needs an
  arm for the others: `_ => …`. And a struct of yours that derives `Validate` with a field of the type `Kind` takes a `String`
  there and asks `Kind::named(&name)`, which is `None` for what no type is called.
- **An application can hear of every change,** by one event ("Hearing of every change"). Nothing has to be set for it.
- **A site can have a theme** ("A theme draws the site"). Until the application names one nothing is different: no address is
  answered, no setting is there, and no page and no save runs a statement more. To go over to one, take out the routes that it is
  to answer, and run `admin:install`.
- **Menus are put together in the admin** ("Menus"), where a site has a theme or names a place for one. On every other site nothing
  is different. Once a place is named, a deletion for good asks whether a menu has what goes: `migrate` has to have run by then
  (`before_the_migration_only_what_needs_the_tables_fails`).
- **A site can have a search for visitors** ("A search for visitors"). Until the application switches it on nothing is different: no
  table, no address, and no statement more at a save.
- **Code that builds a `ContentConfig` field by field** has two more to fill in, `category_address` and `tag_address`.
- **The package is called Content** in its texts. The menus are still Posts and Pages, and no name in your code is another.

## Upgrading from 0.3

- **It needs the admin's 0.4.** Change the lines of all the admin's packages in your `Cargo.toml` at once: each is made for one
  version of the admin.
- **The list of pages is a tree,** as in WordPress: each page after the one it is under, by its order number and then by its title,
  where it had the latest first. One click on "Date" shows them so again, and a second the oldest first. A site with more than
  2,000 pages keeps the list it has ("Pages"). A test of yours that goes by the order of the list, or by a dash in the name of a
  category, finds neither: the dashes are the admin's now, and the row says its `level`.
- **A list in a category or with a tag takes one short statement more where it has no limit, or one above a hundred, and on SQLite
  always** ("Categories and tags on the site"). A test of yours that counts the statements of such a page finds it.

## Upgrading from 0.2

- **Run `migrate`, and then `admin:install`.** `migrate` makes one table, `content_settings`, and changes no other. Where the
  database has a table of that name already it stops, leaves yours as it is, and names it. The new program also answers before
  either has run: only Settings → Reading is missing until then.
- **Settings → Reading is new,** with WordPress's "Discourage search engines from indexing this site" ("Discouraging search engines"). It is off, and no answer of the site's is different until somebody ticks it. `admin:install`, run again, gives the Administrator the capability `manage_reading_settings`: until then nobody sees the screen. A server asks the database one short statement for it as it starts, and one in a minute that somebody visits the site in, ticked or not.
- **The Dashboard has two boxes,** At a Glance and Activity ("On the Dashboard"). Nothing has to be set for them.
- **An entry can be given to another author,** in the "Author" box of its form, by whoever may edit other people's. And whoever
  deletes a user is asked who gets what that user wrote.
- **Whoever adds an entry stays in its form,** as in WordPress, where the list came next. A test of yours that goes by that
  finds `{admin}/posts/7/edit` in place of `{admin}/posts`.
- **The page says what became of an entry,** such as "Post published." or "Post draft updated.", where it said "Post added." and
  "Post updated.": see "Statuses, dates and the Trash".
- **`CONTENT_TIMEZONE` is empty unless it is set, and then the site's zone counts,** the admin's `ADMIN_TIMEZONE`, which is UTC
  unless it is set. A site that sets `CONTENT_TIMEZONE` goes on by it. Code that reads `ContentConfig::timezone` finds it empty
  where nothing is set, and gets the zone from `otwdesign_admin::time_zone()`.
- **A bulk action that came to nothing leaves the list as it stands,** with what is ticked. A program that sends one is answered `409` where
  another change was in the way, or `504` where time ran out, and no longer sent to the list with a `302` as after one that was made.
  The error log has a line of one whose time ran out ("What is logged").
- **"Move to Trash" is on an entry's form and under its row,** for whoever may delete the entry. Before, it was among the
  list's bulk actions alone.
- **The list has a box only beside what this person may delete.** Before, "Select all" chose other people's entries as well,
  and the whole action was refused.
- **A change that the database ended to let another through is made again up to five times, no longer three,** within the eight seconds it has, and also where the database's error comes inside the error of a library that a box of another package wrote its row with: that was an error page.

## Upgrading from 0.1

What changes for a site that ran 0.1.0 or 0.1.1. Everything else works as it did. The first thirteen points are new to
a site on 0.1.1, which has done the rest. What stands under "Upgrading from 0.3" and "Upgrading from 0.2" is new to both.

- **A site on MariaDB before 10.6 moves its server first.** The framework asks for 10.6 now, since its `upsert` fails on an earlier one: see the admin's notes, "Upgrading from 0.1".
- **It needs the admin's 0.4 and `laravel-rust` 0.7.** The application's own lines for both say so, and Spatie's crates are moved to the framework with the step in the admin's README, "Installing". See the admin's notes on what changes with them ("Upgrading from 0.1").
- **Run `migrate` and then `admin:install`, both, before the first page.** Until `migrate` has run the new program can't read an entry: the forms of posts and pages in the admin are errors, and so are the site's own pages of them. The old one goes on working beside the new tables, as it does while a deployment replaces one copy after another; a post it saves meanwhile is under no category, what it saves is not in the history, and who wrote those words is shown as a dash. On the three servers `migrate` waits for whoever is reading or writing `content_entries` at that moment, and whoever comes after waits behind it: on a busy site, run it while no long query or backup is at the table.
- **Posts have categories and tags.** `migrate` makes their tables (see "Installing" for a database that has a table named `tags` already), and `admin:install`, run again, gives the Administrator and the Editor the new capability `manage_categories`: until then nobody sees the Categories and Tags screens. The log warns that the site had no default category and has one again, and that some posts have none: after this update both are as they should be. A post from before is under no category, and shows a dash in the list, until it is saved: then it is put under the default one, like any post saved without a category. Nothing goes through the old posts until somebody deletes a category that is the only one of more than fifty posts, the application takes one away through its model, or `content:file-posts` is run: each puts every post without a category under the default one, the old ones too.
- **Posts and pages have a featured image,** where the application has a library of files in the admin, such as `otwdesign-laravel-media` ("Featured images"). `migrate` adds the column for it, `featured_media`, and every entry from before has none. No row is written for it, however many entries there are: PostgreSQL, MySQL 8, MariaDB and SQLite each note a new column that may be empty, and leave the rows as they lie (`tests/upgrade.rs` asks each whether the table is still the one it was). This step alone took under 0.1 s on each of the four on a table of 100,000 entries, as it did with 20,000. A table that was given a full-text index or `COMPRESSED` rows on MySQL or MariaDB is the exception: the server copies it then.
- **The Posts menu has four entries,** All Posts, Add Post, Categories and Tags, as WordPress's does. That is the admin's `MenuItem::under`.
- **Posts and pages have a history** ("Earlier versions, and what is typed"). `migrate` makes two tables, `content_revisions` and `content_autosaves`, and adds three columns to `content_entries` and one to `content_state`, each of which may be empty: no row is written for them, and none of the entries' tables is copied (`tests/before_revisions.rs` asks each database). A save that is on its way as `migrate` begins is made, and so is the migration. A database that has another table by one of those two names is left as it is: the migration stops, names it, and says what to do.
- **Entries from before have no earlier versions.** The first save that changes the words of one keeps what it said until then. Who wrote that is known where the entry was never changed since it was added; elsewhere the version has a dash for its writer, and the date of the entry's last change.
- **What is typed is kept every minute** while a form has unsaved words, and a new post or page becomes a draft with the first of them. Nothing has to be set for it.
- **The admin can link to the site's posts and pages, and preview them** ("Where the site shows an entry, and previews"). Nothing changes until `CONTENT_POST_ADDRESS` or `CONTENT_PAGE_ADDRESS` is set. Code that builds a `ContentConfig` field by field has four more to fill in.
- **A save that changes the title, the text or the excerpt costs one statement more,** and opening an entry's form one. Every change costs two more on PostgreSQL and four on MySQL and MariaDB, which tell the server how long it has: one that takes more than eight seconds is ended there. A post costs what its categories and tags take besides: the tables under "What a page costs" have each number.
- **A query of the application's own that inserts into `content_entries` without naming its columns has to name them.**
- **A connection that speaks `latin1` or `utf8mb3` is one the panel works over on MariaDB.** What the package compares to the letter it compares as bytes there and on MySQL; the comparison it made before named a collation that MariaDB refuses on such a connection, and every list, form and public page was an error. A body with a character such a connection can't carry is refused, as before.
- **`migrate` converts a table of 0.1.0.** A second migration converts `content_entries` to `utf8mb4` on MySQL and MariaDB when the table or one of its text columns is in another character set, and does nothing otherwise or on PostgreSQL and SQLite. No column that is `utf8mb4` already is given another collation: the columns that are converted take the collation those have, or with none such the table's own, and in a table that is in another character set throughout the one the server gives `utf8mb4`. Where the `utf8mb4` columns have more than one collation among them and another column is in another character set, the migration changes nothing and stops, naming the columns to convert by hand. It rewrites the table, which takes as long as a copy of it, and gives a table whose rows are `COMPACT` or `REDUNDANT` the `DYNAMIC` format, which the index on the public slug needs in `utf8mb4`.
- **It needs a user model with an integer key.** See the admin's own notes: the admin no longer compiles with a text key.
- **A body still takes 500,000 characters and an excerpt 16,000.** The admin's own default for a formatted text went down to 16,000; posts and pages name their own limit, and their columns hold it at four bytes a character on every database. A body or an excerpt already stored that is longer still opens, and is saved as it is while it is sent back unchanged.
- **A page's parent is found by searching.** The form is sent the page's own parent and one page of the pages its editor is shown, with a search box, where 0.1.0 sent every page. A move is refused when it would put a page under itself or more than ten levels deep, as before, and now also when the page, or a page above the new parent, was moved while it was saved: save again.
- **A published entry keeps its address until its slug is changed.** A save that sends the slug back as it is stored no longer moves the public address; the form shows the address where it differs from the slug.
- **An entry is found under its public slug's own spelling only.** On MySQL and MariaDB, `find_published` answered for other capitals, accents and a trailing space in 0.1.0. It answers for none of them now.
- **One change costs a statement more than in 0.1.0, on MySQL, MariaDB and PostgreSQL:** a change that writes a body (an add with a body, and a save whose body is not the one the entry held), whoever makes it, reads the body back from the row it wrote. A save that leaves the body alone costs what it did, for everyone, and writes no body; SQLite is asked nothing. A page added under a parent costs six (seven on MySQL) and a move eleven, as before; everything else costs what it did or less ("What a page costs").
- **A body is kept only as it was written, whoever wrote it.** After the row is written the body is read back, and where the database holds anything else (a body cut because it didn't fit its column or its connection's character set, or a character stored as another) the save is undone and the form comes back with the body's own error, for an Editor and an Administrator as for an Author. 0.1.0 stored what the database made of it. Nothing changes for a body that fits, in strict mode or outside it.
- **Run `content:cut-bodies` once after the update, on MySQL or MariaDB.** It lists the entries whose body may end unfinished (inside a tag, a comment, or the content of a style or a script), which is what 0.1.0 left where a server outside strict mode cut a body, and says of each what to do. It changes nothing, and no save finishes such a body by itself: an Editor or an Administrator opens it, finds the tag, comment, style or script that is never finished on the Text tab, finishes it or takes it out, and saves. It can name a whole body with an SVG picture in it.
- **A body that ends unfinished is refused where it is typed, whoever saves.** One that ends inside a tag, a comment, a style or a script goes back to the form with everything that was typed, and a word that names the piece that is never finished. 0.1.0 stored it as it was for an Administrator and an Editor, and for anyone else dropped the open piece and everything after a forgotten quote. A stored body sent back unchanged is never refused.
- **A page of a loop can be moved under another page.** Where 0.1.0, an import or two moves at once left pages in a loop, a page of it is moved out to the top or under any page that has room; two moves at once no longer make such a loop.
- **A save that sends a body back as it is stored is refused as out of date when the body was changed meanwhile**, for someone whose own HTML is filtered. 0.1.0 stored the old body again.
- **A draft whose stored slug is empty is published under a slug made from its title.** 0.1.0 published it at no address.
- **Deleting a page logs how many child pages went to its parent, not their keys.** The line for each deleted entry no longer has `children=`; a line of its own gives the count.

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
| `manage_categories` | see the Categories and Tags screens, and add, change and delete there; add a category from a post's form | yes | yes | | | |
| `edit_pages`, `edit_others_pages`, `publish_pages`, `edit_published_pages`, `delete_pages`, `delete_others_pages`, `delete_published_pages` | the same seven things for pages | yes | yes | | | |
| `edit_docs`, `edit_others_docs`, `publish_docs`, `edit_published_docs`, `delete_docs`, `delete_others_docs`, `delete_published_docs` | the same seven things for a type that was added with the key `docs`, and so for each | yes | yes | | | |
| `manage_reading_settings` | see Settings → Reading, and save it | yes | | | | |
| `edit_theme_options` | see Appearance → Theme and Appearance → Menus, and save there. The first is there where the site has [a theme](#a-theme-draws-the-site), the second where it has a place for [a menu](#menus) | yes | | | | |

So, as in WordPress:

- An **administrator** and an **editor** do everything to every post and page. The settings are the administrator's
  alone: WordPress asks for `manage_options` there, and this package for a capability of its own.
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
- The author of an entry is whoever added it. Whoever holds `edit_others_posts` (for a page `edit_others_pages`) has an
  "Author" box on the form, as in WordPress, and gives the entry to somebody else there: the box has the present author, and
  finds everybody by name who may write such an entry (`edit_posts`, `edit_pages`). By address it finds only for somebody who is
  shown addresses (`list_users`). Everybody else is shown the author's name, and what a request of theirs says of an author
  counts for nothing. Both are asked again inside the change, whoever gives and whoever gets it, once it holds the entry
  (`a_save_goes_by_who_may_once_it_has_what_it_waited_for`). An author who may not write any more, or is gone, keeps the
  entry until somebody else is chosen. An open form knows the author by name: where an entry goes from one of two people who
  have the same name to the other, a form that was opened before gives it back when it is saved, and nobody is told
  (`a_form_gives_the_entry_back_to_the_first_of_two_with_one_name`).
- Filing a post, by ticking categories and by typing tags, is part of editing it and takes nothing more, as in
  WordPress: a contributor makes a new tag by typing it on a draft of their own. `manage_categories` is for the two
  screens, and for "+ Add Category" on a post's form, which an author's and a contributor's don't have. It is asked
  again inside each change, once the change holds what it is about to change
  (`only_who_manages_categories_comes_to_the_two_screens`,
  `a_category_is_added_from_a_posts_form_by_whoever_manages_categories`).

The same rules decide at every door: what the list shows shut, what the edit screen opens, what a save writes and
what each bulk action does to each ticked entry. A bulk action in which one ticked entry is not the person's to
delete is refused whole, and changes nothing. The list has a box only beside what they may delete, as WordPress's has, so
"Select all" chooses nothing that is refused (`a_list_has_a_box_beside_what_the_role_may_delete_and_no_other`).

A ticked entry is named by its key as a number is written: digits, and nothing else. White space around it is
the form's and not the key's, as for every field the admin reads, so ` 7` names entry 7; another spelling of the
number (`07`, `+7`, `7.0`) names nobody, and the action is refused whole. Either way the rules above are asked
of the entry that was found (`an_id_a_view_and_a_search_are_taken_as_what_they_are`).

### What a person is shown

Someone who may not edit other people's entries is shown their own, and what the public can read anyway: other
people's published entries, shut. Other people's drafts, entries waiting for review, scheduled entries and entries
in the Trash are not theirs to read. They are in none of the list's rows, its counts, its months, its search or the
parent picker, and at the edit screen and in a bulk action they answer exactly as an entry that isn't there. (In
WordPress a contributor sees the titles of everyone's drafts in the list. Here a title that isn't public is shown
only to those who may edit the entry.) Published goes by the entry itself: in a type whose entries stand under each other, one
that is published under a draft is among these, though it isn't on the site yet.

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
taken away, or while their password was set anew, is refused. So is one whose sender's session was ended meanwhile,
with the sessions in the database (the admin's `Access::now`; its README says why the other stores can't be asked:
"Where your own code asks again"). What it asks again is all that the request was
asked on its way in: that the account may enter the admin (`access_admin`), the screen's own capability
(`edit_posts` for an add and a save; `edit_posts` and `delete_posts` for a bulk action, whose controls sit on the
list), and then what the entry asks of whoever changes it
(`a_change_asks_again_what_let_it_into_the_admin_and_onto_the_screen` takes each from a role while a change
waits). A request that only reads goes by what was read when it arrived.

What lets a body through as it was written is asked again too. The admin filters a body, or passes it on with
its scripts, by whether the account held `unfiltered_html` when the request arrived, and hands this package a
finished body. An add or a save whose body came through on that right is refused, with a `403`, when the account
no longer holds it once the change has its rows: an editor made an author while their save waited does not store
one more script (the same test takes `unfiltered_html` at that moment, at an add and at a save, through the admin
and straight at the resource). Sent again, the body is filtered.

A body comes through unfiltered a second way: the admin passes on, as it is, a formatted text that is sent back
exactly as the entry holds it, whoever sends it, so that an author can mend a title under a body an editor wrote.
It decides that from its reading of the entry when the request arrives. Where the sender's own text would be
filtered, the save holds such a body against the entry once more, as the held row has it: when someone changed
the body meanwhile, the save is refused as one whose form is out of date ("... was changed after this form was
opened, so nothing was saved"), and nothing is written. Without that, a script that is cleaned out of an author's post while
the author's save of the old body waits for the row is stored again: in 13 to 17 of 20 tries on each server, in a test.
`what_changed_meanwhile_is_not_undone_by_a_save` cleans the entry at that moment, and
`tests/concurrency.py` holds the row while it is cleaned. Both questions are asked in one place
(`Entered::body_stands`), of the account as it is read behind the row.

A session that ends stops a change that was let in as well: by a new password wherever the sessions are kept, and with
the sessions in the database by signing out, or by anything else that deletes its row. Where that happens while a save, a
bulk action or bringing a version back waits for the entry or for the account, or while an autosave waits for the account, the
change is refused with a `403` and nothing is written. A session whose time ran out meanwhile stops nothing for as long as its row is there.

Left as it is: once a change has its rows and has asked, it doesn't ask again. A save that then waits for one of its
categories, because something else holds it, is made whatever its sender lost meanwhile. So is the first autosave beside an entry
that waits for the entry: it is kept for whoever sent it, for up to eight seconds after their session or their role ended. It
changes nothing of the entry, and nobody else is shown it. And an account that the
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

After a save the page says what became of the entry, as WordPress does: "Post published.", "Post scheduled for: 2027/01/05 at
9:00 am.", "Post submitted." for one that waits for review, "Post draft updated.", and "Post updated." for one that was public
already. "Post published." is said to whoever published it, also where two people save at the same moment. Whoever adds an entry
stays in its form. The form of a scheduled entry calls its status "Scheduled".

The Trash:

- "Move to Trash" is among the list's bulk actions, under each row, and on the form beside "Update": for whoever may
  delete the entry. It leads to the list, which says what was moved. It remembers what the entry was, which decides who may restore it or delete it for good. "Restore"
  gives a draft, whatever the entry was, as WordPress does since 5.6: it is published again by someone who may
  publish, from its form.
- An entry in the Trash has no edit screen and is not public. Restore it first.
- "Delete permanently" deletes only entries that are in the Trash, and "Restore" restores only those. The admin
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
null notehead), and a title made of those is taken. No list of such characters is kept here
(`a_title_is_judged_by_unicodes_groups_and_nothing_else`, over every character there is).

## Slugs

A slug is the entry's name in an address: lowercase letters, digits and hyphens, at most 200 characters.

Only what is public needs an address of its own, as in WordPress. No two published or scheduled entries of one
kind share a slug: the table has a unique index on the kind and `public_slug`, a column that holds the slug while
the entry is published or scheduled and nothing otherwise, on all four databases. A draft, an entry waiting for
review and an entry in the Trash keep the slug their author asked for, whoever else has it: they take no slug away
from anyone. A post and a page may share a slug. In a type that was added and is nested, entries that stand under different ones may
too, and a slug has 180 characters at most ("Entries under each other").

Whether a slug is taken is the database's to say, and it is asked: which slugs are taken is a comparison the
database makes, the way its unique index makes it. For the slugs the package writes (lowercase letters, digits and
hyphens) every database agrees. For a slug that something else stored with a capital or an accent they don't:
PostgreSQL and SQLite hold `Hello`, `héllo` and `hello` for three slugs, MySQL and MariaDB for one. So on those two
an entry published as `hello` beside a stored `Hello` is given `hello-2`, at its first save
(`a_slug_another_spelling_holds_is_taken_where_the_database_says_so`). Which entry a slug finds is narrower: the
entry whose public slug is that slug letter for letter, on every database (see "Reading what is published").

- Left empty, the slug is made from the title (so is a stored slug that is itself empty, which an import can
  leave: kept as it was, it published its entry at no address at all), by Spatie's sluggable package: `Crème brûlée` is `creme-brulee`,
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
the same moment, two to five were added on PostgreSQL in a test and one or two on MySQL and MariaDB, the others
sent back to their forms with that message, and never two rows with one public slug.

Left as it is: scheduled entries hold their slugs, so whoever may publish can use the numbers up. In a test an
author scheduled twenty-one posts called "Summer Sale" for 2031; the editor's "Summer Sale", published that day,
came out as `summer-sale-hpb10e2i4o`. The editor can type another slug. Nothing here limits how many entries one
person schedules under one title.

A row written through `Entry` gets its `public_slug` from its status and its slug as it is written. A row that an
import writes straight into the table is public once its status is `publish` and its `public_slug` is set. Its
address is its `public_slug`, whatever its `slug` says: that is what `find_published` finds it by, and what a page
that links to it writes into the link.

## Pages

A page has a parent and an order among its siblings. Pages go ten levels deep: a save or a move that would make an
eleventh level is refused with a message that says so.

**The list of pages is a tree,** as in WordPress: each page after the one it is under, by its order number and then by its title,
with a dash for every step below the top.

- A page of the list that begins inside a branch shows the pages above it once more, on top, and says "from an earlier page".
  They can be opened. They have no box and no "Move to Trash", so an action of the list is done to the pages this one
  holds and to no other; in WordPress they have both.
- It is a tree in "All", "Published", "Scheduled" and "Trash", and in a month. A search, an order by a column, and the views "Drafts"
  and "Pending" are in a line. WordPress has a search in a line too, with the dashes and the parent's name at each page.
- A page whose parent isn't in the list is at the top. That is so where the parent is in the Trash, and where this person may
  not see it: neither the row nor what a screen reader says tells them that there is one
  (`a_parent_that_somebody_may_not_see_is_not_named`).
- **Above 2,000 pages the list is in a line, the latest first,** as it is for posts. The tree reads where every page stands, one
  small row for each, and that is felt sooner or later. Counted are the pages the person is shown, in the view they are in or
  in "All", whichever is more. The number is known before anything is read for a tree, so above it nothing is
  (`the_tree_has_a_limit_and_costs_nothing_above_it`).
- **What the tree adds to the list**, in milliseconds, beside the same list by date. The medians of 600 pairs of requests to each
  of three lists, asked in turns on 31 December 2026 with an optimised build, beside 20,000 posts, bodies of six kilobytes, and
  the database on the same machine, which was busy with other work:

  | Pages | SQLite | PostgreSQL 17 | PostgreSQL 11 | MySQL 8.4 | MariaDB 10.6 | MariaDB 11.4 |
  | --- | --- | --- | --- | --- | --- | --- |
  | 500 | 1.2 | 0.4 | 0.5 | 1.2 | 1.3 | 1.2 |
  | 1,000 | 2.2 | 0.7 | 0.8 | 1.9 | 1.7 | 1.9 |
  | 2,000 | 4.5 | 1.4 | 1.6 | 3.3 | 3.0 | 3.4 |

  And about ten bytes for each row that is under another, and the rows above a page that begins inside a branch.

**No other request of the admin's reads the tree of pages.** Until 0.1.1 every form of a page read every page and carried every
title, and a move read them all again (the numbers are under "What a page costs"). Now:

- **The parent is found by searching.** A page's form is sent the parent the page has, first, and at most a
  hundred pages to choose from, by title; typing in the search box above them asks for the pages whose title
  holds what was typed. One statement either way, and one answer of a bounded size, however many pages there
  are. The choices are pages the person is shown (see "What a person is shown") that aren't in the Trash, never
  the page itself, and a search finds no other: it is the database that is asked for them, so the pages a person
  isn't shown take none of the hundred places (`a_search_finds_nobody_a_page_they_are_not_shown`).
- **The choices are not what a save is held to.** They are one page of many. A page that is under the page
  being moved, or that has no room under it, may be among them, because leaving those out would mean reading
  what is under the page for every form: the save refuses them, with the same messages as before. And a parent
  sent by hand is judged for what it is: one the person isn't shown, one in the Trash, one that isn't there
  and a post's key all get the one answer "Choose one of the options for Parent.", for one statement each, and
  with nothing held (`a_parent_the_person_is_not_shown_answers_as_one_that_is_not_there`).
- **A save that leaves a page where it is reads no other page**, beyond asking, by its key, whether the parent
  it has is a page that is there.
- **A page added under a parent holds nothing.** One statement, holding nothing, walks up from the asked
  parent, a page at a time and eleven at most. The add is judged by that answer (whether the parent is the
  person's to choose, and whether the line would make an eleventh level), and the page is written. It costs
  what it did in 0.1.0: six statements, seven on MySQL. A parent that is refused costs that one statement
  (`a_parent_the_person_is_not_shown_answers_as_one_that_is_not_there` reads from the statements sent that an
  add, refused or made, holds no row). What an add that holds nothing leaves open is under "Left as it is",
  below.
- **A move has one order.** With nothing held it looks: the same walk up from the asked parent, and a count
  of the levels of pages under the page being moved. Everything is judged by that answer: whether the parent
  is the person's to choose, whether the page itself is in that line (it would go under itself), and whether
  the line and what is under the page would together make an eleventh level. Whoever is refused there has
  held no row of anyone's. Only then is anything held, and all of it in one statement: the page itself and
  the pages of the line, by their keys and in the order of their keys, through the same function a bulk
  action holds its rows with (`bulk::rows_held_by_key`; every change of this package that holds more than one
  row holds them through it, and a save that moves nothing holds its one row). That is ten rows at most: the
  page and a line of nine, a longer line having been refused at the look. Behind the hold the rows are
  compared with what the look read: the page's own parent, and every pointer of the line. The parent is asked
  once more whether it is one to choose, and the levels under the page are counted once more, since a page
  may have been put under it meanwhile. Where the page or a page of the line was moved or deleted between
  the look and the hold, the save lets go of everything and starts again from its look, three times in all,
  and is then told "This page, or a page above that parent, was moved while this was saved. Nothing was
  changed: save again."

  With one order there is nothing for the server to end. Two orders are enough for it: in a test, where a move held its
  own page first and the line second and an add held the same line, adds under a deep page had MySQL end 10 of 12
  moves of a page of that line with two senders, and 12 of 12 with four. As it is now, on a release build, 23 December
  2026, on PostgreSQL, MySQL and MariaDB: beside a flood of such adds on 1, 2, 4 and 16 connections all 12 of an
  editor's moves were made each time, the slowest in 0.28 s; of one move and eight adds in the same moment, thirty times,
  all 30 moves and 240 adds were made; beside a flood of one account's moves of its own pages between two pages of
  that line all 12 were made, the slowest in 0.52 s; and no deadlock on this table in any of them. (MySQL's own
  count is not nought at sixteen senders. Its log of every deadlock, switched on for one such run, named
  sixteen, each between two writes of the host's rate limiter to its `cache` table, and none on
  `content_entries`.) `allowed_adds_beside_an_editors_moves`, `moves_beside_an_editors_bulk_actions` and
  `pages_moved_under_each_other` of `tests/concurrency.py` run adds, moves, bulk actions and moves that cross
  beside each other and read the server's own count of deadlocks, which stays where it was;
  `a_parent_that_is_refused_holds_nothing` holds the top of a line while refused requests are answered, and
  `a_line_that_changes_while_it_is_waited_for_is_not_taken` changes the line, then the parent, and then what
  is under the moved page, while a move waits for it.

  Why not one lock for the whole tree, which would be simpler to reason about: there is no row of this
  package's to hold for a kind without a new table; a named lock on MySQL and MariaDB belongs to a session
  and not to a transaction, so it outlives a change that ends badly; and it would make every move of a kind
  wait for every other, where now two moves wait for each other only when a page is in both their lines.
- **The levels under a moved page are counted with no walk down.** The statement joins a page to the pages that
  name it as their parent, nine times, in the order written; each step asks for rows by the page they are
  under and by nothing else, so each goes by the index on the parent (MySQL and MariaDB are told to), and the
  work is one look for each page under the moved one and each level. It replaces a walk whose every step had a
  second condition beside the parent: SQLite chose that condition's index, passed every page of the site for
  every page it found, and one move of a page with fifty thousand child pages held the database for fourteen
  minutes, visitors' pages answering with an error meanwhile. The same move now takes 0.02 s there (the
  numbers are under "What a page costs"). The moved page itself is left out of the count at every step.

**Two moves at once leave no loop, and make no eleventh level.** Two moves that would each put a page under
the other both ask for both pages, in the order of the keys: one waits for the other, then finds its own page
moved and looks again, and at that look finds itself in the line. One of them is refused, and no page becomes
its own ancestor. The same holds for a line two moves at once would make deeper than ten levels. With nothing
held, 13 to 20 of 20 such tries made a loop on each server; `pages_moved_under_each_other`
sends two pages each under the other, three in a ring and two lines of five levels each under the other's end,
and a single loop, eleventh level or deadlock is a round that ended wrong. More races
(forty rounds of each on each server, release build, 23 December 2026): moves against moves in five shapes,
no page above itself, no eleventh level, every request answered, and no deadlock. Run against 0.1.0 the same
rounds end with pages above themselves. On SQLite one change is written at a time, and the question does not
arise.

**What a move's hold costs others**, measured (release build, 23 December 2026; an account with `edit_pages`
alone moving sixteen draft pages of its own between two pages of one section as fast as sixteen connections
send, 490 to 680 moves made in a run; an editor meanwhile moving a page of that section, saving another
without moving it, and running bulk actions over the section and four of the flood's pages, twelve of each):

| | PostgreSQL | MySQL | MariaDB |
| --- | --- | --- | --- |
| The editor's slowest move, of 12 made | 0.09 s | 0.69 s | 0.10 s |
| The editor's slowest save, of 12 made | 0.04 s | 0.48 s | 0.05 s |
| The editor's slowest bulk action, of 12 made | 0.08 s | 0.16 s | 0.06 s |
| A visitor's front page meanwhile, the slowest | 0.04 s | 0.26 s | 0.04 s |
| The same four with four connections | 0.05, 0.04, 0.13, 0.05 s | 0.11, 0.04, 0.09, 0.06 s | 0.04, 0.07, 0.04, 0.02 s |

- **Who can take the hold:** whoever may save a page they are shown, for a parent they are shown. A refused
  parent holds nothing.
- **Whom it makes wait, and how long:** another change that asks for one of those rows (a move through that
  line, a save or a bulk action of one of those pages), for the time of one save: the numbers above. A
  visitor's page asks for no held row; what it shares with a waiting change is the pool of connections.
- **What releases it:** the end of the move's transaction. A move whose client is gone still runs to its end,
  as every change does: cut while it waited for a row another session held, it went on waiting, was made when
  that session let go, and then held nothing. So a move waits as long as whatever holds a row of its line: a
  change of this package for milliseconds, and something else for eight seconds at most
  (see "A change has eight seconds", under "What a change holds").
- **What it costs:** ten rows held at most, and eleven statements in all, as in 0.1.0.

A save that moves nothing, a deletion, an added page and everything about posts ask for no line
(`a_move_waits_for_the_line_above_its_parent_and_an_add_for_nothing`: an add under a page whose line is held
is answered while it is held, and a move there waits).

**Left as it is**, each measured on 23 December 2026:

- **An add beside a move can make an eleventh level.** An add holds nothing, so a page added under the
  deepest page of a line, in the same moment that line is moved a level down, is added where it was allowed
  when it looked. In forty rounds of each of three such races that happened in 9, 7 and 7 on PostgreSQL, 19,
  12 and 10 on MySQL and 15, 2 and 5 on MariaDB. It takes two people or one person twice; no loop comes of
  it; the page opens, is listed and published like any other, and can be moved up. Holding the line for an
  add would let one account's adds end every move of that line, which is worse.
- **Someone who owns a page above other people's pages can keep moves under those pages from being made** by
  moving their own page over and over: each such move changes the line, and a move below it starts again
  from its look, three times. With sixteen connections moving one page between two parents, 1 of an editor's
  20 moves under a page below it was told to save again on PostgreSQL, 12 on MySQL and 16 on MariaDB; with
  four connections 1, 3 and none. Nothing is changed or shown by it, the editor's pages added there were all
  made (20 of 20, each server), and what stops it is moving that page from above them or putting it in the
  Trash, which whoever may edit other people's pages can.
  Closing it needs the changed line held as it is found, which is the second order again.
- **The isolation level is each server's own default**: read committed on PostgreSQL, repeatable read on MySQL
  and MariaDB, and SQLite's one writer. With PostgreSQL's database set to `repeatable read`, the count of the
  levels under a moved page reads what the transaction saw when it began, and two moves at once can make an
  eleventh level: in 5, 10 and 10 of forty rounds of the three races where a page is put under a page that
  is being moved (and an add beside a move in 28, 10 and 15). No page came above itself in any round. The
  framework's own session store answered 3 of the run's requests with an error page there ("could not
  serialize access", on its `sessions` table). With
  `serializable` on any server nothing here was run: use the default.

Rows written by something else, or by 0.1.0, can still be in any shape: a loop, a line deeper than ten levels, a
parent that isn't there or isn't a page. Every reading is bounded whatever the rows say: the walk up stops one
level past the limit, what reads its answer passes each page once, and the count of levels goes nine joins
down and no further (`a_tree_in_any_shape_opens_and_can_be_mended`). Every screen opens on such rows, and the
pages of a loop are among the choices like any other page. A page of a loop is moved out of it to the top, or
under any page outside the loop that has room for it with the pages that then come under it: its own row is
left out of the count, so round a loop the count ends where it comes back to the page, and the move opens the
loop.
A parent that isn't there, or isn't a page, is read as no parent: the page is a top page, and saving its form
makes it one in the table.

## Content types

Posts and pages are two types of content, and every application has them. It adds more in its code, and so does a package that
it uses: documents, products, events. In WordPress this is `register_post_type`.

```rust
use otwdesign_content::{ContentType, RegistersContent};

.with_services(|app| {
    app.content().content_type(
        ContentType::new("docs", "Docs").singular("Doc").icon("book").nested().at("/docs/{path}"),
    );
})
```

A package does so in the `register` of its own provider. It makes no difference whether that runs before this package's or after
it. An application can also say it where it adds this package: `service_provider::<User>().content_type(..)`. Then run
`admin:install`, which makes the type's seven capabilities and gives them to the Administrator and the Editor
("[What each role can do](#what-each-role-can-do)").

From then on the type has what posts have: a menu with "All Docs" and "Add Doc", a list with its views, its search and its bulk
actions, a form with the editor, [earlier versions](#earlier-versions-and-what-is-typed), the Trash, a preview, its line in At a
Glance, and the boxes and columns of other packages, which name its screens by its key: `app.admin().extend("docs", ..)`. It has
no categories and no tags. `site/src/docs.rs` in this repository is a package with three types, and `site/src/pages.rs` has what
their pages share.

| What is said of it | What that does | Without it |
| --- | --- | --- |
| `new("docs", "Docs")` | The key, and what its entries are called at the head of a list. Within a sentence the admin writes that small, but for a word such as "FAQ". | |
| `.singular("Doc")` | What one is called: "Add Doc", "Doc published." | One is called as many are. |
| `.icon("book")`, `.order(26)` | Its icon, of the admin's set, and its place in the menu. Posts have 5 and pages 20. | The icon of posts, and 25. |
| `.nested()` | Entries stand under each other: "[Entries under each other](#entries-under-each-other)". | Each stands alone. |
| `.at("/docs/{path}")` | Where the site shows one, and so where the admin links to. `{slug}` in place of `{path}` where the type isn't nested. | It has no page on the site, and nothing links there. |
| `.previews(page)` | The function that the site draws one with, for a [preview](#where-the-site-shows-an-entry-and-previews). [A theme](#a-theme-draws-the-site) draws both itself. | Without a theme there is no preview. |
| `.checks(check)` | Says whether an entry may be saved: "[Checked before it is saved](#checked-before-it-is-saved)". | Nobody asks. |
| `.read_only()` | A program writes the entries: "[Written by a program](#written-by-a-program)". | People write them. |
| `.searchable(false)` | [The search for visitors](#a-search-for-visitors) doesn't find the entries: the questions of a list, say, or the texts of a footer. | It finds them, where the application has one. |

- **The key is for good.** It is a small letter, then small letters, digits and `_`, twenty at most: the type's name in the table,
  the address of its screens (`{admin}/docs`) and a part of its capabilities' names (`edit_docs`).
- **What is wrong with a type stops the application as it starts,** and the message says what to write: a key that is none, or
  `post`, `page`, `posts` or `pages`; one that two packages say; one whose screens something else in the admin has already; an
  address that is none (`what_is_wrong_with_a_type_is_said_with_what_to_write`, `a_type_has_its_address_in_the_admin_to_itself`).
- **`Kind::own("docs")` goes wherever a kind does:** `published(Kind::own("docs"))`, `find_published`, `in_brief`, `next_to`. The
  entries of all types are in `content_entries`, and none is found by another's kind.
- **A type that nobody says any more keeps its entries.** They have no screen in the admin. Said again, it has them again
  (`a_type_that_is_said_again_has_its_entries_again`).
- **An application without a type of its own pays nothing for it:** no statement, and no byte in a page
  (`without_a_type_of_its_own_nothing_is_added`).

### Entries under each other

With `.nested()` the form has "Parent" and "Order" and the list is a tree, as with [pages](#pages), ten levels deep at most. Three
things are otherwise than with pages, whose ways are WordPress's and stay as they are:

- **The same name can stand under two entries:** `guides/install` and `api/install`. A second one under the same entry gets a
  number, `install-2`. An entry that is moved takes its name along, or a number where that name is taken there
  (`a_name_is_an_entrys_own_among_those_under_the_same_parent`).
- **An entry is found from the top down,** each part of its address among what stands under the one before. So everything in the
  address counts, where a page is found by the last part alone (`an_entry_is_found_from_the_top_down_by_one_statement`).
- **What stands under an entry that isn't public isn't on the site either:** under a draft, one that is planned for later, one in
  the Trash. Its form and its row in the list say so, "“Guides” is a draft", and name the one above to whoever may see it. Once
  that one is published they are all on the site, and nobody has to save them
  (`what_stands_under_one_that_is_not_public_is_not_on_the_site`, `the_form_and_the_list_say_why_an_entry_is_not_on_the_site`).

An entry that is deleted hands those under it to the one above it, each with its name, or a number where that name is taken there.
That is so where a program deletes it through the model too, and not where a query does
(`what_stood_under_a_deleted_entry_goes_up_with_its_name`, `a_program_that_deletes_an_entry_leaves_none_behind`).

`Entry::public_slug` of an entry under another one is no part of an address. It has the key of the one above before the slug,
`12/install`, so that the table's unique index holds two of one name apart. For a link ask `path_of`, or one of the functions below.

**A type can become nested later,** and nothing has to be done for it. One that was nested and isn't any more needs one statement:

```sql
update content_entries set parent_id = null,
    public_slug = case when public_slug is null then null else slug end
    where type = 'docs';
```

Where two of them would have the same address then, the database refuses the statement and nothing is changed: give one of the two
another slug first.

### Where the site shows them

One function finds what is at an address, whatever it is:

```rust
use otwdesign_content::{Found, Kind, find_by_path};

/// `GET /docs/{*path}`
pub async fn show(request: Request) -> laravel::Result<Response> {
    let asked = request.path().strip_prefix("/docs/").unwrap_or_default();
    let Some(Found { entry, path, moved, .. }) = find_by_path(&[Kind::own("docs")], asked).await? else {
        laravel::abort!(404);
    };
    if moved {
        return Ok(Redirect::to(address(&path)?).into_response());
    }
    // …
}
```

`address` is the one of "[Pages under others](#pages-under-others)", with `/docs/{path}` in it. `moved` says that the entry was
asked for at an address that it had before: "[An address that an entry had before](#an-address-that-an-entry-had-before)".

**Several types can share an address, and the pages with them.** Say the same `.at(..)` for each, and hand all of them to the
function: `find_by_path(&[Kind::Page, Kind::own("docs"), Kind::own("reference")], ..)`. It is one statement, however many there
are. At the top of a shared address the admin gives no name twice: a slug that a page has counts as taken for a document too
(`types_at_one_address_share_the_names_at_its_top`). Two that are saved in the same moment can both have it, and so can what a
program writes past the admin. The first of the kinds you hand in has the address then, each time
(`types_at_one_address_at_once`).

| For | Ask | What it costs |
| --- | --- | --- |
| The entry at an address | `find_by_path(&kinds, path)` | One statement: 0.1 to 0.5 ms at the top, 0.7 to 1.6 ms ten levels deep. Where nothing is there, one more. |
| A list, with its addresses | `published(kind)`, then `paths_of(&briefs)` | One statement each. Ten in brief take 0.8 to 2 ms, where ten posts take 0.2 to 0.5: of each entry it is asked whether all above it are public. |
| The contents of a handbook, its "previous" and "next", a sitemap | `tree_of(kind)` | One statement for the whole type: 10 to 23 ms for 2,000 entries. Keep what you make of it. |
| A menu whose entries somebody chose | `links_to(&ids)` | One statement, whatever they are and wherever they stand: 0.5 to 0.9 ms for twenty. |
| One entry in hand | `path_of(&entry)` | None at the top, one statement for any other. |

The times are medians of 300 calls, the least and the most of the four databases, beside 20,000 posts and 2,000 entries of the
type: debug builds of 2 January 2027, with the database on the same machine.

### Written by a program

A reference that is made from the source, or texts that are kept in files, are entries that nobody types. `.read_only()` says so:

- **The admin shows them and changes none.** They are in the list, and each opens in its form, which has every field as it is and
  says why. There is no "Add", no Trash, no earlier version and no box to tick, and a request that somebody makes by hand is
  refused at each of those doors (`no_door_of_the_admin_changes_an_entry`).
- **The boxes of other packages are filled in there as ever,** what a search engine is told of the text, say. A save stores those
  alone, and nothing of the entry, its date included (`what_another_package_keeps_of_an_entry_is_saved_and_told_of`).
- **Two things still write to such an entry,** and they are about something else: whoever deletes a user can give what that user
  wrote to somebody else, and a file that is given another address has it written anew in every text
  (`a_user_who_goes_and_a_file_that_moves_are_seen_to_as_everywhere`).

The program writes through the model. Entries of every other type can be written so too:

```rust
use laravel::model::{create, update};
use otwdesign_content::{Entry, Kind, Status};

let mut entry = create!(Entry {
    kind: Kind::own("reference"),
    title: "find_by_path",
    slug: "find-by-path",
    body: "<p>Finds an entry by its path.</p>",
    status: Status::Publish,
    author_id: 0,
    published_at: laravel::now().timestamp(),
})
.await?;
update!(entry { body: "<p>Finds the entry at a path.</p>" }).await?;
entry.delete().await?;
```

- **What follows from these is seen to:** the public slug, the address that a change ends, those who stood under an entry that is
  deleted, and the [event](#hearing-of-every-change). A query of your own (`Entry::insert`, `Entry::query().delete()`) does none
  of that (`a_program_writes_them_through_the_model`).
- **`author_id`** is the key of one of the site's users, or 0 for nobody, which the list shows as a dash.
- **The slug** is the program's to choose: small letters, digits and hyphens. One that another public entry has in that place is
  refused by the database, and `laravel::db::is_unique_violation(&error)` tells. In a type that was added, an entry whose slug no
  address can have, one with a `/` in it, isn't published (`an_entry_is_not_published_under_a_slug_that_no_address_has`).
- **The body is printed as it is.** What comes from somebody whom you wouldn't trust with the site's pages goes through
  `otwdesign_admin::filter_html` first.
- **What a person wrote** stays to be found under "Revisions" where the program calls `keep_version(&entry)` before it changes the
  entry: see "[Earlier versions](#earlier-versions-and-what-is-typed)".

### Checked before it is saved

A site can refuse an entry for reasons of its own: a link that leads nowhere, a text without a heading, a word that the house
doesn't use.

```rust
use otwdesign_admin::Invalid;
use otwdesign_content::{ContentType, Unsaved};

ContentType::new("docs", "Docs").checks(async |doc: Unsaved| {
    Ok(match links::first_that_leads_nowhere(&doc.body).await? {
        Some(link) => Err(Invalid::field("body", format!("The link to {link} leads nowhere."))),
        None => Ok(()),
    })
})
```

For posts and pages, and for a type of another package's, the application says it where it adds this package:
`service_provider::<User>().checks(Kind::Post, links::lead_somewhere)`.

- **It is asked once for each save in the admin,** with the entry as it would be stored. An earlier version that is put back is such
  a save. What it refuses isn't saved, and the person finds why at the field, with everything they typed still there
  (`what_it_refuses_is_not_saved_and_said_where_it_belongs`).
- **Nothing is held meanwhile,** so it can read what it likes and nobody waits for it but whoever saves
  (`nothing_is_held_while_it_is_asked`). What it read can be otherwise by the time the entry is stored: what has to hold in that
  moment belongs to the database, or to a listener inside the change.
- **Nobody asks it** about what is kept while somebody types, about the actions of the list, or about what a program writes
  (`it_is_asked_of_nothing_else`).
- **A link to a heading** leads somewhere when `headings(&entry.body)` has one with that `id`. Those are the ids that the pages of a
  [theme](#a-theme-draws-the-site) have: a heading's own, or one that is made of its words.
- **Where it fails nothing is saved,** and the log says why.

## Categories and tags

Posts are filed as in WordPress. **Posts › Categories** and **Posts › Tags** list them, with how many published posts
each has, and add, change and delete them, the form for a new one at the left of the list. A post's form has a box
of categories to tick, each under its parent, and a box of tags to type, which suggests names from the second letter
and offers the most used ones. The list of posts shows both, and is narrowed to a category and those under it. Pages
have neither.

- **They are Spatie's tags**, of the types `content_category` and `content_tag`, on entries under the name
  `content_entry`. Other code that reads Spatie's tables sees them. Their rows are written through Spatie's package and
  nowhere else.
  What Spatie keeps no place for is in `content_terms`, a row for each, which goes when the tag goes.
- **The list of categories is a tree,** as the list of pages is ("Pages"), however many there are: they are read whole for
  every list and form that shows them. A search and an order by a column show them in a line.
- **"+ Add Category"** under the box of categories opens a name and a list of parents, as in WordPress. The new
  category is made there and then, as on the Categories screen and by the same rules, and stands ticked in the box.
  The post is put under it when the post is saved, and nothing else on the form is sent or changed. One name is one
  category, a comma in it included, where WordPress makes one of each part; and a name that is taken is refused in
  words, where WordPress adds nothing and says nothing.
- **The default category.** A post that is saved with no category ticked is put under the default one. It is made
  when it is first needed, as "Uncategorized"; it can be renamed and moved, and not deleted. Where none is marked as the
  default, one that has that name or its slug is it, and no second is made. Its row has no "Delete",
  as in WordPress, nor has its own screen, and a bulk action that includes it leaves it and says so
  (`the_default_category_is_offered_no_delete_on_its_row_nor_on_its_screen`).
- **Deleting a category deletes no post.** The categories under it go to its parent, and the posts that had no
  other category to the default one (`a_deleted_category_leaves_its_children_to_its_parent_and_its_posts_to_the_default`).
  Deleting a tag takes it off its posts. Up to fifty such posts are filed in the deletion itself. Where there are more
  the deletion is answered at once and says that its posts are being put under the default one: that goes on beside
  everything else, fifty posts at a time, as work of the copy of the application that was asked, and rests as long as it
  works. It goes through every post that has no category, those from before this version too. When that copy is stopped
  meanwhile, or the database is away, it is written down that some are left, and whoever opens the posts, a
  post or the categories next, a minute later at the earliest, has it go on. Until its turn comes such a post is under
  no category. Its form shows it under the default one already, which a save gives it as well, and
  `cargo run -- content:file-posts` files them all at any time. A post that the database refuses, by a trigger of the
  application's say, keeps no other from its category: it is left without one, and the log names it
  (`a_post_that_is_refused_keeps_no_other_from_its_category`). What the database refuses every post, with a full disk say,
  is no post's own: after a few it stops, says so, and what is left is gone on with as above.
- **What other records of the application carry is left.** An application may put one of these tags on records of its
  own as well, or on a page. Such a category or tag isn't deleted from here, since those would lose it, and the notice
  names it (`a_tag_on_a_page_is_left`).
- **The slug is the address.** It is made of the name when none is typed, is the only one of its kind (a category and
  a tag may share one), and stays when the name changes. Spatie's own table has a slug beside each name, which that
  package makes again with every new name: read this package's.
- **A name names one tag.** `Rust`, `rust` and ` RUST ` typed on a post are the one tag; two categories of one name are
  allowed under different parents, as "Local" under Sport and under Business. So are two names that look the same: a
  character that nobody sees, a no-break space or two spaces, and an accent that was typed by itself make no other name
  (`a_name_that_looks_like_another_is_that_one`). It is stored as it was typed, but for two things: more spaces than one are one,
  and a character that nobody sees is left out, since it would break its address in two or carry a text of its own
  (`nobody_hides_anything_in_a_name`). Such a character stays where it has the one before it written otherwise: a letter of
  Persian that isn't joined to the next, a sign in colours, a Chinese character in another of its forms, two pictures that
  are drawn as one, an Arabic word that is drawn out. The name is the same one without it, so a family is found by its three
  people (`what_makes_another_picture_makes_another_name`). A name has room for eight of these, and such a form of a Chinese
  character takes four: with more of them it would hold a text, so what is beyond is left out
  (`a_name_has_no_room_for_a_text_that_nobody_sees`). The flags of England, Scotland and Wales are a black flag with letters
  that aren't drawn, and are names of their own; any other such letters are left out. A name of which nothing can be seen is refused. A name in ASCII that no tag has stands
  for the tag in ASCII with the same slug, as in WordPress: `C++` for `C`, until somebody adds `C++` on the Tags screen,
  and from then on each is its own; a slug that had to be cut, at 186 characters, stands for none but its own name's. In
  any other script a name nobody has is a new tag: `北京` and `背景` make one
  slug, and are two words, the second at `bei-jing-2` (`a_name_in_any_script_is_its_own_tag`). A tag's name has no
  comma in it, since commas are what separates tags where they are typed. One that something else gave a comma is left
  as it is: a post's form doesn't show it, and a save leaves it on the post.
- **Limits:** 50 categories and tags together on a post, 200 characters of a name and of a slug, 5,000 of a
  description, ten levels of categories. Each is refused in words at its field, with everything that was typed kept.
- **What an application's own code files** follows Spatie's API on the entry (`post.taggable()`, `HasTags`). Give the
  type when the tags of a post are replaced: `sync_with_type(&ids, Some("content_tag"))`. The plain `sync` takes the
  categories off as well. A tag of these two types that is made, renamed or given another type through Spatie's `Tag`
  has the row in `content_terms` that is right for it once the application's change is kept, with an address
  made of its name; one that is given a type of the application's own is in no page and on no screen, and its row stays, so
  that it has its address again if it comes back. What this
  package writes for it is written after that change, never inside it, and can't make it fail. The application waits for it, a
  moment for each tag. While something holds the table (an index that is being made), it waits five seconds, once; and for many
  tags together, such as an import of ten thousand in one change, it waits five seconds as well
  (`a_pause_begins_after_one_that_is_slow_or_many_that_are_not`). What it makes in the next half minute is left without a
  row, which the log says: run `content:mend-tags` then. A listener of the
  application's that makes or renames a tag inside a change of this package's (`listen_at_dispatch`) has its row with
  that change, and a post that was given the same name in its box carries that tag.
- **A model of the application's own over Spatie's table** (`Tags::for_model`) is heard as `Tag` is when it is named in a
  service provider: `otwdesign_content::listen::<Label>(app.events());`.
- **A tag without the row that is right for it** is one that a query wrote or changed, that such a model made with nobody
  told, or that wasn't come to because an earlier listener of the application's failed after the same change. The Tags
  screen and a post that carries it show it; it has no address, and the box doesn't suggest it. It is given its row by the
  first who types its name on a post, or saves it on its screen, or by `cargo run -- content:mend-tags`, which does it for all of
  them. Of several with one name whoever types it gets one, the first with the very name
  (`one_of_many_tags_of_one_name_is_taken_in`). The screens say in the log that there are some, once a minute at most.
- **`content:mend-tags` only adds.** It can be run while the site is, and any number of times, but not while a backup is being
  put back: rows made meanwhile are in the way of the backup's, whose addresses, parents and descriptions somebody wrote. That
  is why nothing of it begins by itself. It counts what is left of tags and entries that are gone, links between them included, and takes that away with
  `--forget` alone, each looked at once more behind a lock. Where that is most of what there is, as with half a backup, it
  refuses, and does it with `--forget --most` (`entries_that_are_on_their_way_back_keep_what_they_carry`).
- **An entry that the application deletes inside a long transaction of its own** has what it carries taken off in it, one link
  a statement, each by its whole key, so that nobody else waits (`a_post_deleted_in_a_long_transaction_stops_nobody`). MySQL
  leaves one case: where that link is the first on a page of its index, it holds the end of the page before as well.
  If that is where the links of new posts go, whoever adds one meanwhile is told after eight seconds that it took too long.
  It takes a category newer than every other tag in use, a post with tags that only it has, and the edge of a page
  between them: 2 of 1,500 deletions laid out so. MariaDB held it in none of 1,500, and PostgreSQL holds no such place. So keep a
  transaction that deletes posts short.
- **On MySQL and MariaDB such a transaction can keep changes of other entries' words waiting,** until it is through. The
  database takes an entry's earlier versions along with it, and these two lock the place where they look for them. The next
  version of the entries beside it, in the order of their numbers, goes into that place: of the nearest older one that has
  versions, of those without versions between that one and the deleted one (all older ones, where none of them has), and of
  the newer ones up to the next that has versions (all newer ones, where none has). So on a site where no entry has versions
  yet, right after the update, that is every other entry. Where the deleted one has versions itself, only the newer ones wait.
  - Whoever changes the title, the text or the excerpt of one of these meanwhile is told after eight seconds that it took too
    long and that nothing was changed. What they typed stays in the form, and can be sent again once the transaction is
    through.
  - The place of what somebody types and hasn't saved is locked in the same way, between the entries somebody has such
    words of: for every entry, where nobody has any. The form says that it can't be kept, and tries again a minute later.
  - Adding an entry, and a save that leaves the three texts as they were, wait for none of this, nor do entries outside
    that place (`changed_words_wait_for_a_deletion_beside_them_and_for_no_other`).
  - To avoid it, an application deletes entries in a short transaction of their own, and does what takes long before or
    after it. That goes for a deletion through the model as for one by a query, which besides leaves the links to the
    entry's tags (`content:mend-tags --forget`). A deletion in the admin has eight seconds at
    most. PostgreSQL locks no such place. On SQLite, which has one writer, every save waits for any transaction that writes.
- **A number that is given again.** Where a tag was deleted without looking after foreign keys and the numbers began anew, or where
  a backup has put back `content_terms` and not yet `tags`, a new category or tag would get the number of one whose row is there.
  This package makes none then, and says so in words: the row may be on its way back. If it isn't, `content:mend-tags --forget`
  takes it away, with the links of posts to that number and what was under it: the next one has nothing of it
  (`a_number_that_is_given_again_brings_nothing_with_it`, `what_is_forgotten_leaves_nothing_under_its_number`). Links that records
  of the application's own still have to a number of which this package has no row stay: nobody can tell whose tag that was. The
  next one with that number is on those records, and isn't deleted while it is. The same goes for
  the default category: where only its row is there, no other becomes the default, since the backup's would lose its place
  (`a_default_category_on_its_way_back_keeps_its_place`). So a post without a category, and a deletion that leaves posts without
  one, are refused in these words until the backup is through or the row is taken away. What the application makes itself gets the number at once, and nothing of the
  row, but what Spatie's own table says is on an entry is on it: posts of the one that is gone, still in `taggables` under
  that number, are under the new one, as in every use of Spatie's package. So run `--forget` after such an import and before
  the application makes any. And keep the application from making any while a backup is being put back: it takes a number
  that the backup's own has, so the restore of `tags` stops there, with this package or without it, and has to be begun again.
  A category that a query writes into `tags` under such a number looks to `content:mend-tags` like one that a query renamed: it has
  the address, the posts and what was under the one that is gone. Run `--forget` before such a query too.
- **A category that the application deletes, or gives another type, through its model** leaves the posts that had no other
  under none. That is written down once its change is kept, as work of its own that the application doesn't wait for, and
  tried again for a minute where something is in the way (`a_category_that_is_taken_away_is_written_down_whatever_else_goes_on`).
  Whoever opens the posts, a post or the categories a minute later or more has them put under the default one
  (`posts_whose_category_the_application_took_away_are_filed_again`). So give the posts their new category first, and delete the
  old one then: a post that gets it later than that is under both, as in WordPress, which puts posts under the default one in the
  deletion itself. Nobody hears of a query that takes a category away. Nor is it written down when the application is killed in the
  moment after its change, or when a listener of its own that waits for the same commit fails, after which the framework runs no
  other. Run `content:file-posts` after any of these: the log says so, once a minute at most, when a post without a category is
  listed (`the_log_says_when_posts_have_no_category_and_nobody_files_them`). Nothing files such posts by itself, since a backup
  that is being put back looks the same. Where it was the default category, a post that needs one next makes it again, and the
  log says then to run that (`the_log_says_when_the_default_category_was_lost`).
- **An entry deleted through its model** (`post.delete()`) is taken off its tags in the same change. A deletion that reads
  no model, such as a query's `delete()`, leaves Spatie's rows of it behind: call `post.taggable().detach_all()` for each
  entry first, or run `content:mend-tags --forget`. Such a row is counted nowhere and shown nowhere. A tag that somebody puts
  on the entry while the application's transaction goes on is taken off it as well, on MySQL and MariaDB once that is through
  (`a_tag_put_on_a_post_that_is_being_deleted_goes_with_it`): not where a listener of the application's that waits for the same
  commit fails first, after which the framework runs no other. `--forget` takes that one.
- **A name nobody can read,** which only something else can have written into Spatie's table (text that isn't JSON, half
  of an emoji), closes no screen. The tag is found by no name, can be deleted, and is refused another name in words
  (`a_name_that_cannot_be_read_closes_nothing_and_can_be_deleted`).

Left as it is:

- **A tag renamed while a post's form is open** makes that form out of date: the save says so and changes nothing,
  since the name in the box is no longer the tag's.
- **Two tags can come to share a name**, when both are renamed to it in the same moment, or one is while a post
  that types it is saved, or two are added in the same moment with different slugs typed, or the application makes one of
  its own, in a change of its own, in the moment somebody types it. Their slugs differ, and either can be renamed or
  deleted. Two that are typed on posts in the same moment are one, whatever other names have the address
  (`a_tag_that_is_made_meanwhile_is_not_made_beside_it`).
- **On SQLite, capitals outside the Latin alphabet are letters of their own** where tags are searched and suggested:
  `éc` doesn't find `Éclair` there. The three servers find it.
- **A name is found by the language it was written for.** After `CONTENT_LOCALE` is changed on a site whose tags have
  names in both languages, or after a query renamed tags, run `cargo run -- content:mend-tags`: until then one that is typed
  by its new name may be made again.
- **Whoever may write a post may make any number of tags**, fifty a post and save, as in WordPress. They cost the site
  the row and nobody a wait ("What a page costs").

## Featured images

The form of a post and of a page has a "Featured image" box, the last at its side, where the application has a library
of files in the admin: `otwdesign-laravel-media`, or any other package's or the application's own. This package knows
the library only through the admin (see "A file of the library, in a form of your own" in the admin's README), so
neither has to be installed for the other. Without a library there is no box, no query and nothing of it in the page.

- **Set featured image** opens the library on its pictures, where one can be uploaded too, and is the button there that
  takes the one chosen, as in WordPress. The box then shows the picture, with **Replace** and **Remove featured image**.
  It is saved with the entry.
- **Who has the box:** whoever may choose from the library, which for Media's is whoever holds `upload_files`: as in
  WordPress an administrator, an editor and an author, and not a contributor. Anyone else saves the entry with the
  image it has, and an image sent by hand is dropped.
- **What is saved** is the library's id of the picture, in the column `featured_media`, WordPress's name for it in its
  REST API. When it is another than the entry has, the admin asks the library again: an id that names nothing there, or
  a file that is no picture, is refused at the box, "Choose a picture for Featured image from the library." An image
  that is left as it is isn't asked about, so an author can save a post whose image an editor chose.
- **A picture that is deleted from the library** leaves its id in the column. The entry has no featured image from then
  on, for whoever reads it as below: the library answers with nothing for that id. The form opens with the box empty,
  and saving it empties the column. WordPress empties every entry's at the deletion; here the library doesn't know who
  keeps its ids. Media never gives the id to a later file, so an entry shows no other picture in its place.
- **Two people with the entry open:** an image that was chosen, replaced or removed since a form with the box was
  opened makes that form out of date, like any other field. The save says so and changes nothing.
- **The library's ids have to be whole numbers.** Media's are. With a library that names its files by something else,
  the box says that none of them can be an entry's featured image.

The list of posts has no column for it, as WordPress's has none.

## Earlier versions, and what is typed

What the title, the text and the excerpt of an entry said before a save changed them is kept, with who wrote it and
when. The Publish box says how many there are ("Revisions: 7 Browse"), and the link leads to WordPress's screen: a
slider with Previous and Next, "Compare any two revisions", what was taken out and put in, and "Restore This
Revision". The screen is the admin's own ("Earlier versions of a record" in its README); this package keeps the words.

- **A save that changes none of the three leaves nothing.** The status, the address, the date, the author, the parent,
  the categories, the tags and the featured image are part of no version, and restoring one touches none of them.
- **A version has the name of whoever wrote its words,** who isn't always the entry's author: an editor adds an entry for somebody
  else, or gives one away (`the_words_of_a_new_entry_are_of_whoever_typed_them`).
- **A version is made by a save of the form,** and by a restored version, which is one. What the application's own code writes over
  is kept where that code asks for it: `keep_version(&entry).await?` before the change, inside its transaction. It is for a program
  that brings texts from somewhere else and finds that a person has changed one (`a_program_keeps_what_it_writes_over`).
- **A version is what was replaced.** The words an entry has now are kept once, in the entry. WordPress stores each new
  version as well, so there the latest one is there twice, and counts.
- **Restoring is a save**, by the person who presses the button: with their rights at that moment, their filter (an
  Author who restores what an Editor wrote gets it as if they had typed it), the check that a text isn't cut, and
  "was changed after this screen was opened" when somebody was quicker. It leaves a version itself, so it can be undone.
- **Who wrote it** is known for what was written through the forms. Each row notes a mark of the three texts with the
  name (`written_mark`, eight bytes of their SHA-256). Where the application's own code has written the entry since,
  the mark doesn't fit, and the version has a dash and the date of the entry's last change: not a wrong name.
- **`CONTENT_REVISIONS` are kept of each entry**, twenty-five unless you say otherwise. What is beyond that is deleted a
  moment after the save, in the background, the oldest first; until then the admin shows and counts no more than the
  setting says. Where something else holds one of them for longer than eight seconds they are left, the log says so, and
  the next save of a text of that entry has them deleted. With `none` a save keeps nothing. With `all` nothing is ever
  deleted: mind that the text of an entry may be 500,000 characters long, and somebody who may edit it can save it as
  often as they like.
- **A lowered setting** is what the screens go by at once. The rows it leaves over are deleted the next time somebody
  saves a changed text, by background work that goes through all entries and rests between them, or right away by
  `content:prune-revisions`, which says how many it deleted and can run while the site does.

While somebody types, the form is kept once a minute (**autosave**), and nothing is sent of a form nobody types in.

- **Nothing of the entry changes by it, in any status**, and nothing the site shows. What is typed is kept beside the
  entry, one row for each person and entry in `content_autosaves`. WordPress writes a person's own draft itself; here a
  draft is written by its Save button alone, so an autosave can't make a save in another window "changed meanwhile".
- **A new post or page becomes a draft** with the first autosave that has some words in it, and the form goes on as that
  draft's. It has no slug yet (the first save makes one of the title it has then) and is shown as "(no title)" until it
  has one. A post is under the default category.
- **It is its person's alone.** WordPress shows an autosave to everyone who may edit the entry; here nobody else is told
  that there is one.
- **It is news until the entry's words are newer.** Whoever opens an entry with a newer autosave of their own is told so,
  with a link to see it beside the entry and to restore it. A save by its person ends it.
- **It is judged as a save is:** by the same rights at that moment, and through the same filter. An entry whose form a
  person has lost (it was published, trashed, given to somebody else) takes nothing more from them, and shows them
  nothing of what they typed.

Everything of an entry goes with it when it is deleted, whoever deletes it: the two tables name the entry in a foreign
key of the database's own, so an application's own `delete` takes them along too. (Not where the database is told to
look after no foreign keys, as with `foreign_key_checks = 0` on MySQL: then delete the rows of both tables by
`entry_id`.) What `published` and `find_published` hand out never has a word of either table in it.

A version is shown only as it was kept. Where a table's column was made shorter than the one this package made, a
database outside strict mode can cut what is copied, and a text cut inside a tag is not safe to show. Each row of both
tables has the mark of its three texts, and one that doesn't fit is an error, and nobody is shown or restores it
(`words_that_were_changed_on_their_way_are_shown_to_nobody`).

## An address that changed, in every text

A site that moves to another address, or its pictures to another storage, still has the old address in what people wrote.
Whoever looks through the texts of all packages, as the media library does with `media:move --texts`, finds these here: the
bodies, excerpts and titles of posts and pages, in the Trash too, their earlier versions, what was typed and not saved, and
the descriptions of categories and tags. ("The texts a package keeps, and whoever looks through all of them", in the admin's
README, is how a command of your own does it.)

- **A text is written only if it is still the one that was read**, and it is read back behind the same lock, as a save is. One that
  the database would keep otherwise, or cut, stays as it was, and the log says so.
- **Nobody edited it.** Its date, its writer and its history stay as they were: no earlier version is added, since the
  earlier ones are changed too.
- Somebody who has the entry open at that moment is told on saving that it was changed since, and nothing is written over.
- **Nothing else is told of the change.** What your application does when an entry is saved, a search index for one, isn't done.
  Build such an index anew afterwards.

`tests/texts.rs` holds it.

## A theme draws the site

Name a theme, and what is published is on the site. No route, no template and no query of the application's is needed for it:

```rust
providers.add(otwdesign_content::service_provider::<User>().theme(otwdesign_content::theme!("themes/aurora")));
```

```sh
cargo run -- make:theme aurora    # writes a small theme that works, and says what the application still needs
cargo run -- migrate
cargo run -- admin:install        # gives the Administrator `edit_theme_options`
cargo run -- theme:check          # draws every kind of page, and says what is wrong with its file and its line
```

A theme is a folder of HTML templates and styles with a `theme.json`. Whoever makes one needs HTML and CSS and no Rust. The folder
is built into the program, so a server needs the program and nothing else. While `APP_DEBUG` is on its files are read from the
folder, and a change shows at the next reload.

A theme for others is a crate that hands it out, and its site says `.theme(aurora::theme())`:

```rust
pub fn theme() -> otwdesign_content::Theme {
    otwdesign_content::theme!("theme")
}
```

A site that names no theme has none of this: no address, no screen, no query, and not a byte of a page
(`a_host_without_a_theme_has_no_page_of_ours`). It draws its pages itself, as the chapters behind this one say.

### What is where

| Address | What is there | To have it elsewhere |
| --- | --- | --- |
| `/` | The latest posts, or a page that was chosen for it | |
| `/blog/hello` | A post | `CONTENT_POST_ADDRESS="/news/{slug}"` |
| `/about/team` | A page, below those it stands under | `CONTENT_PAGE_ADDRESS`, and with `/{slug}` it is at its own name alone: `/team` |
| `/category/news`, `/tag/rust` | The posts of a category and of those below it; the posts with a tag | `CONTENT_CATEGORY_ADDRESS`, `CONTENT_TAG_ADDRESS` |
| `/docs/install`, `/docs` | An entry of a [type that was added](#content-types), and the list of them | `.at("/docs/{path}")` |
| `/search?s=water` | What visitors find, where the application has [a search](#a-search-for-visitors) | `Search::new().at("/find")` |
| `/feed` | The ten latest posts, as RSS | |
| `/sitemap.xml`, `/robots.txt` | Every address that a search engine may find, ten thousand in a file | |
| `/vendor/theme/…` | The files in the theme's folder `assets` | |

- **The application comes first.** The theme answers where no route and no file in `public/` does, so a shop, a form or a page
  that no theme knows is a route as ever (`what_the_host_and_its_files_answer_stays_theirs`). A new application has a route for
  `/`, a `public/robots.txt`, and maybe a fallback: take out those that the theme is to answer. `make:theme` and `theme:check`
  name them. A folder in `public/` with the name of a page is no harm: the page is there (`a_file_in_public_comes_before_what_the_site_has_there`).
- **What runs in front of the whole application runs in front of these pages too:** the global middleware,
  `middleware.append(..)`. So that is where a header for security belongs, or the word (nonce) of a Content Security Policy. The
  `web` group doesn't run here: it gives each visitor a session and a cookie
  (`what_runs_in_front_of_everything_runs_in_front_of_the_pages_too`).
- **Each page has one address.** `/Blog/Hello/` leads to `/blog/hello`, and a page that is asked for by its last name alone to its
  whole path (`a_page_has_one_address_and_every_other_spelling_leads_there`). [An address that an entry had
  before](#an-address-that-an-entry-had-before) leads to the one it has now.
- **What isn't public is at no address,** in no list and no number of one, in no menu, in no feed and in no sitemap, and nobody is
  told that it is there (`what_is_not_public_is_at_no_address`, `no_page_says_a_word_of_what_is_not_public`,
  `nobody_is_told_of_an_entry_that_is_not_on_the_site`).
- **Whatever the site names leads somewhere.** An entry that another program stored with a slug that no address has, none at all
  or one with a `/` in it, is in no list, no menu, no feed and no sitemap (`whatever_is_on_the_site_leads_somewhere`). A page of a
  list shows one fewer then.
- **Types that share an address have one list there,** that of the type that was added first
  (`types_at_one_address_are_one_part_of_the_site`).
- **The admin leads to these pages and shows a draft in them:** View and Preview are there without another line. An entry that the
  application draws itself has its preview handed over as [below](#where-the-site-shows-an-entry-and-previews), and that comes
  before the theme's (`a_preview_is_drawn_by_what_draws_the_page`).
- **On another host** (`CONTENT_POST_ADDRESS="https://www.example.com/blog/{slug}"`, and the same for pages) the site is an
  application of its own beside this one, on the same database. This one shows nothing of it then. Both name the theme: here are
  its settings, and here is where the other hears that something was changed
  (`an_application_that_has_only_the_admin_shows_nothing_of_the_site`).

### What is chosen in the admin

| Where | What | Who |
| --- | --- | --- |
| Appearance → Theme | The site's title, tagline, logo and icon, and the settings that the theme has | `edit_theme_options` |
| Appearance → [Menus](#menus) | The menus, and which of the theme's places each is shown at | `edit_theme_options` |
| Settings → Reading | What the front page is, which page has the latest posts then, and how many posts a list has | `manage_reading_settings` |
| The box "Template" on the form of a page | One of the templates that the theme offers for it, where it offers any | whoever may edit the page |

A page that was chosen for the front and isn't public any more leaves the latest posts there, and the screen keeps the choice
(`a_front_page_that_is_taken_back_leaves_the_latest_posts_there`). A program that sets a site up chooses it with
`choose_front_page(Some(home.id), Some(news.id))` (`a_program_chooses_the_front_page`). What was chosen for a theme is kept by its name, also through
an update and beside another theme (`what_was_chosen_outlives_a_change_of_the_theme`).

### How a theme is made

`make:theme` writes one to begin with. Its folder:

```
themes/aurora/
  theme.json        its name, its menus, its settings, the templates to choose for a page
  layout.html       the frame around every page
  index.html        any page that has no template of its own
  single.html       a post
  page.html         a page
  search.html       what was found
  404.html          an address where nothing is
  parts/            what several templates share
  assets/           styles, scripts, fonts, pictures
  lang/de.json      its words in another language
```

Nothing of it but `index.html` has to be there. For each page the site takes the first template that the theme has, in WordPress's
order (`a_page_takes_the_first_template_that_is_there_as_wordpress_does`):

| The page | Its templates |
| --- | --- |
| The front page | `front-page`, then `home`, `index`; where a page was chosen, `front-page`, then as for a page |
| The latest posts, where the front page is another | `home`, `index` |
| A post | `single-post-{slug}`, `single-post`, `single`, `singular`, `index` |
| A page | the one that was chosen on its form, `page-{slug}`, `page`, `singular`, `index` |
| An entry of the type `docs` | `single-docs-{slug}`, `single-docs`, `single`, `singular`, `index` |
| The list of that type | `archive-docs`, `archive`, `index` |
| A category, a tag | `category-{slug}`, `category`, `archive`, `index`; `tag-{slug}`, `tag`, and so on |
| The search for visitors, with what was found and before anybody looks for anything | `search`, `index` |
| An address where nothing is | `404`, `index` |

The templates are written as all templates of the framework are, and each of them is given:

| Name | What it has |
| --- | --- |
| `site` | `title`, `tagline`, `logo`, `url`, `posts_url`, `feed_url`, `language`, `direction`, `year` |
| `here` | `kind`, `title`, `url`, `classes`, `breadcrumbs`, `tree` |
| `entry`, and each of `entries` | `title`, `url`, `body`, `excerpt`, `image`, `date`, `updated`, `author`, `categories`, `tags`, `type`, `type_title`, `previous`, `next`, `children`, `headings`, `edit_url` and a few more |
| `pagination` | `current`, `last`, `total`, `previous`, `next`, `pages` |
| `term` | `name`, `url`, `description`, `slug`, `kind`, `children` |
| `search` | `url`, `text`, `type`, `busy`; on a site without a search it is nothing |
| `menus`, `theme` | each [menu](#menus) by its place in `theme.json`, and each setting by its name |
| the theme's functions | `head()`, `foot()`, `before_entry()`, `after_entry()`; `asset("theme.css")`, `image(entry.image)`, `latest(3)`, `categories()`, `tags(20)`, `absolute(entry.url)`; `__("Older posts")`, `trans_choice(..)` |

- **A name that isn't there is an error that says what there is,** also where it stands in an `if`. While somebody works it is on
  the page, and on a server it is in the log and the visitor sees the page for errors (`a_mistake_in_a_part_is_told_where_it_is`,
  `a_visitor_is_told_nothing_of_it_and_the_log_everything`). One in `theme.json` stops the application as it starts, and says the
  line and what to write (`a_mistake_in_theme_json_stops_the_start`).
- **What a template doesn't ask for isn't read from the database.** A list that prints no author asks for none.
- **`entry.excerpt` is what somebody typed, or the first 55 words of the text,** 400 characters at most and without its tags. In those a `·`
  stands between two parts, such as a heading and what is under it, where the first has no sign at its end.
- **The files in `assets` are sent compressed, and a style sheet without its comments**
  (`a_style_is_sent_compressed_and_without_its_comments`). One that begins with `/*!` stays. With `APP_DEBUG=true` a browser is
  given the file as it is.
- **The head is complete** with `head()`: title and description, the address that search engines keep, what a shared link shows,
  the feed, the icon, and a CSS variable for each colour of `theme.json`
  (`the_head_says_what_search_engines_and_shared_links_need`).
- **`theme:check` draws every kind of page** with what a real site has sooner or later, such as a post without a title, a word as
  long as a line, twenty-one entries in a list and a language from the right, and asks no database for it
  (`a_site_checks_its_theme_and_asks_no_database`). It ends with 1 when something is wrong. A crate does the same in a test:
  `theme().check().unwrap()`. Both commands are in debug builds alone: whoever makes a theme has the sources.

**One template of somebody else's theme** is replaced by a file of the same name in `resources/views/vendor/theme`. The rest stays
the theme's. One that the theme doesn't have is taken too: `single-docs.html` for a type of your own. The folder has to be where the
program runs; with `.theme(a_theme::theme().with(laravel::embed!("resources/views/vendor/theme")))` its files are built into the
program, and a server needs nothing else (`the_templates_of_the_site_come_with_the_program`). Then a style sheet or a script of your
own lies in `assets` beside them, and `{{ asset("shop.css") }}` gives its address.

### A page is drawn once

What was drawn is kept in memory and sent again, to everybody, until something that a visitor sees is changed. Each visit asks the
database one short question: how many changes there have been (`a_page_that_is_kept_is_one_small_question`). A change adds one to
that number in its own transaction, so every copy of the site knows of it at the next visit, and a change that was made and not
yet kept is missed by none (`what_one_copy_of_the_site_changes_the_other_shows_at_its_next_visit`,
`a_change_that_is_kept_late_is_missed_by_no_page`).

- **A browser keeps the page too, and asks each time** whether it is still the same. Where it is, the answer is a `304` without a
  text. So does a proxy: the pages go out with `Cache-Control: public, no-cache` and an `ETag`. They are compressed once, with
  Brotli or gzip, for whoever takes them so.
- **Whatever is changed in the admin shows at once,** and what a program changes through the models too. An entry that is planned
  is there at its minute (`a_planned_post_is_there_at_its_minute`). What nobody tells of, such as an author's new name, a row
  that was changed by hand or a database that was put back to an earlier day, shows after ten minutes at the most
  (`no_page_is_older_than_ten_minutes`, `a_database_that_was_put_back_has_its_pages_kept_again`).
- **The entries of a list are counted once for all its pages,** in every language: whoever comes to the second page of a
  category, or to the thousandth of the posts, asks for what is on it alone (`a_list_is_counted_once_for_all_its_pages`). The
  number is kept beside the pages and goes with them: at the next change, at the minute of a planned entry, and after ten
  minutes (`a_planned_post_is_counted_from_its_minute_on_in_every_copy`). What is on a page is held against it, so one whose
  entries were deleted by hand is a `404` and no page of nothing (`a_page_is_gone_with_its_entries_whoever_deleted_them`).
  4,000 such numbers are kept at the most, beside the 24 MB.
- **While the database has no answer there is no page,** not even one that is kept: it may have been taken back since
  (`while_the_database_has_no_answer_there_is_no_page_and_then_it_is_back`).
- **A program that writes past the models** calls `otwdesign_content::redraw_pages().await?` at the end of its transaction.
- **The pages take 24 MB at the most** in each running copy, which is about a thousand of them. Those that nobody asked for in a
  while make room for others. A page that many ask for at the same moment is drawn once for all of them
  (`a_page_is_drawn_once_for_all_who_wait_for_it`).
- **A visitor gets no cookie and has no session.** Who is looking is asked only where the browser has the session's cookie and the
  page has an Edit link or a part for each visit, and that leaves the session as it was (`looking_at_a_page_signs_nobody_in`,
  `a_visitor_with_a_session_costs_what_it_takes_to_know_them`).

**Never kept:** a preview; the page of somebody who is given an Edit link, which is `private, no-store`; a page on which a package
has a part for each visit; a page with the nonce of a Content Security Policy in it; and an address where nothing is, since there
are as many of those as somebody can think of.

**The Edit link** is `entry.edit_url`, and only whoever is signed in and may edit that entry is given one
(`whoever_may_edit_what_they_look_at_is_given_its_link`, `whoever_loses_the_right_loses_the_link_at_the_next_visit`).

### A page of your own in the theme's frame

```rust
use otwdesign_content::in_theme;

/// `GET /contact`
async fn contact(request: Request) -> laravel::Result<Response> {
    in_theme(request, "Contact", view("contact", data! { topics => ["Orders", "Something else"] })).await
}
```

The template is the application's, begins with `{% extends "theme::layout.html" %}`, and is given what the theme's own are. It is
drawn for this request and kept for nobody, so a form can be in it (`a_form_in_it_belongs_to_whoever_asked`).

### An answer of your own that is kept like a page

Some answers aren't pages and are as much the same for everybody: a list of the site's pages for an app, its texts as Markdown.
`kept_like_a_page` keeps one as the site's pages are kept: it is made once, and sent until something that a visitor sees is changed.

```rust
use otwdesign_content::{Kind, kept_like_a_page, tree_of};

/// `GET /pages.json`
async fn pages(request: Request) -> laravel::Result<Response> {
    kept_like_a_page(&request, "application/json", || async {
        let pages = tree_of(Kind::Page).await?;
        let addresses: Vec<String> = pages.into_iter().map(|page| format!("/{}", page.path)).collect();

        Ok(Some(serde_json::to_string(&addresses)?))
    })
    .await
}
```

- **Nothing of who asks may be in it,** since the next visitor is sent the same. It is one answer for each path, each content type
  and each language. What stands behind a `?` makes no other one.
- **The handler needs no line** for the `ETag` and the `304`, for Brotli and gzip, for `HEAD`, for all who ask at the same moment,
  or for search engines that are discouraged. A visit costs the one short question that a page does
  (`an_answer_is_made_once_and_then_it_is_one_small_question`).
- **It shares the 24 MB with the pages.** One of more than 2 MB is sent and not kept: it would take the place of a hundred of them
  (`what_would_take_the_place_of_a_hundred_pages_is_sent_and_not_kept`).
- **`None` is a `404`,** and isn't kept.
- **Inside a transaction** it is made for that request alone, since a change may still be undone
  (`what_is_made_inside_a_change_is_for_whoever_made_it`).

`site/src/themed.rs` has one.

### Something of the site that many answers of yours need

A search of your own is another answer for each visitor, and each needs the same list of all pages. `remembered` reads that once, and
has it in memory until something that a visitor sees is changed:

```rust
use otwdesign_content::{Kind, PageInTree, remembered, tree_of};

struct AllPages(Vec<PageInTree>);

let pages = remembered(|| async { Ok(AllPages(tree_of(Kind::Page).await?)) }).await?;
```

- **One value of each type,** in each language. So give what you read a type of its own, and always read the same into it, with
  nothing in it of who asks.
- **It costs the one short question that a kept page does,** in place of what you read
  (`what_was_read_of_the_site_is_remembered_until_something_is_changed`). Inside a transaction it is read for that call alone.
- **It takes memory in each copy of the application,** beside the 24 MB of the pages: 64 values at the most, those that are asked for.
  So it is for a list, and not for the texts of all entries.
- **One reads for all who ask at the same moment,** also right after a change (`fifty_who_ask_right_after_a_change_read_it_once`). Where
  that one fails or breaks off, each of the others reads for itself.

### What other packages put on the pages

Every theme prints four places: in the head, at the end of the page, before the text of an entry and behind it. A package puts
something there, and knows nothing of the theme:

```rust
use otwdesign_content::{Place, RegistersContent, ShownPage};

// A provider's `register`.
app.content().place(Place::AfterEntry, share);

async fn share(page: ShownPage) -> laravel::Result<Option<Html>> {
    let Some(post) = page.entry().filter(|entry| entry.kind == Kind::Post) else {
        return Ok(None);
    };

    Ok(Some(view("share::links", data! { title => post.title, url => page.url() }).render()?))
}
```

- **It is drawn with the page and kept with it.** When what it shows is changed the package calls `redraw_pages()`, and where it
  is right until a moment that is known beforehand, `Part::from(html).until(moment)` says so.
- **`place_for_each_visit`** is for what each visitor sees otherwise. Its page is made ready at every visit and no proxy keeps it.
  Where a script can fetch the same thing, the page stays as quick as any other.
- **What fails, or takes more than three seconds, is left out** and told to the log. The page is there all the same, and is drawn
  again a minute later (`a_page_without_a_part_that_failed_is_kept_for_a_minute`,
  `a_part_that_never_comes_keeps_its_page_for_three_seconds_and_no_other`).

`site/src/seo.rs` and `site/src/reader.rs` are two such packages, and `site/src/themed.rs` is a whole site with a theme, a form of
its own and types of another package.

### Scripts in a text

Somebody with `unfiltered_html`, an Administrator or an Editor as installed, can write scripts and embed things from other sites
in an entry, as in WordPress. On the pages of a theme they run. So whoever takes over an Editor's account can have a script run
for every visitor. One line takes them out as a page is drawn, whoever wrote them: videos from other sites and forms go with them,
and what is stored stays as it is (`the_scripts_of_a_text_run_unless_the_site_says_no`):

```rust
otwdesign_content::service_provider::<User>().theme(otwdesign_content::theme!("themes/aurora")).without_scripts()
```

An application without a theme doesn't start with that line, since nothing would take them out of its own pages
(`nobody_counts_on_texts_without_scripts_where_no_theme_takes_them_out`): print `otwdesign_admin::filter_html(&entry.body)` there.

## Menus

Under Appearance → Menus somebody puts the links of the site together, as in WordPress: pages, posts, entries of other types,
categories, tags, the site's own pages and links of their own, in an order and below each other. Each menu is shown at the places
that are chosen for it. [A theme](#a-theme-draws-the-site) has such places, and an application names others. Where a site has one,
the screen is there for whoever holds `edit_theme_options`.

**A theme** names its places in `theme.json`, and its templates print `menus.top`. Until somebody has put a menu there, the first
place has the first ten pages that stand under no other, in their order
(`until_there_is_a_menu_the_first_place_has_the_first_ten_pages`), and the others are empty.

**A site that draws its pages itself** names the places in a provider, and asks for a menu where it prints it:

```rust
use otwdesign_content::{RegistersContent, menu};

// A provider's `register`. The screen calls the places so.
app.content().menu_place("top", "At the top").menu_place("foot", "At the foot");

// A page. What leads to it is marked; `menu("top").await?` marks nothing.
let items = menu("top").at(request.path()).await?;
```

An item has a `title`, a `url`, `new_tab`, `current` (it leads to this very page), `active` (to this page or to one that this page
is under, or an item below it does) and the `children` below it. `site/src/pages.rs` prints two menus so. A package that shows a
menu of its own names a place for it in the same way, and whoever uses the package fills it.

- **An item leads to the record, and not to an address.** It has the title and the address that the page has now, after another
  title, another slug or a move, and the words that somebody gave it in place of the title stay
  (`an_item_goes_along_with_what_it_leads_to`).
- **What visitors can't see isn't in the menu,** and what stands below it takes its place: a draft, a page that is planned or in the
  Trash, a tag that no published post has (`what_visitors_cannot_see_is_not_there_and_what_stands_below_it_takes_its_place`). The
  screen shows the item and says why it isn't on the site. Once the page is public, so is its item.
- **What is deleted for good leaves every menu in the same change,** and what stood below it moves up
  (`what_is_deleted_for_good_leaves_the_menus_it_is_in`). A query that deletes a row tells nobody ("Hearing of every change"): no
  visitor sees its item either, the screen says that what it led to is gone, and the next save leaves it out.
- **A word without an address** is a heading for what stands below it, and is there as long as something is. Its `url` is empty: print
  it without a link. `theme:check` calls an `<a>` with an empty `href` a mistake.
- **A link of one's own** begins with `https://`, `http://`, `mailto:` or `tel:`, and one on this site with `/`, `#` or `?`. No other
  is saved, however it is written, and what is stored is judged again before a page is given it
  (`what_cannot_be_kept_is_said_beside_its_field_and_nothing_is_saved`,
  `an_address_that_something_else_stored_is_looked_at_before_a_page_has_it`).
- **A menu has 200 items at the most, on five levels,** and a site as many menus as it likes. No two have one name.
- **Whoever saves a menu after somebody else did is told,** and so is whoever gives a place a menu that somebody else has given another
  one meanwhile. Nothing of what they did is lost: they look at the other one, and save theirs in its place
  (`whoever_saves_second_is_told_and_loses_nothing`, `a_place_is_taken_from_nobody_who_was_not_seen_there`).
- **Nobody is shown more than the admin's lists show them.** What can be added is, of each type, what the person's own list has without
  the Trash, and what is published where they can't open that list (`a_box_shows_nobody_more_than_the_lists_of_the_admin_do`). Of an
  item that leads to something else they are told its type and not its title
  (`an_item_says_why_visitors_do_not_see_it_and_to_whom_it_may`). The words that somebody gave an item belong to the menu, and
  everybody at this screen reads them.
- **An item is moved with the mouse, a finger or the keyboard.** A finger takes it at its six points, so that a long menu can still be
  scrolled. The arrow keys move it while the arrow on its right has the focus, and when it is open it has WordPress's links: Up one,
  Down one, Under the one before it, Out from under the one above it, To the top.
- **A menu belongs to the site.** With another theme a place of the same name keeps its menu, and the others are still there to be given
  a place (`a_place_that_this_theme_does_not_have_keeps_its_menu`). So a name stays as it is, in `theme.json` and in `menu_place`.
  Where both have one, it is one place, and is called as the theme calls it.
- **A site without a theme offers what it has said an address of:** entries by `CONTENT_POST_ADDRESS`, `CONTENT_PAGE_ADDRESS` and the
  `.at(..)` of a type, categories and tags by `CONTENT_CATEGORY_ADDRESS` and `CONTENT_TAG_ADDRESS`, its front page, and links
  (`what_the_site_has_not_said_an_address_of_is_not_there`).
- **A page that shows a menu is right at once,** whoever changes it: a page of a theme is drawn anew
  (`the_pages_of_a_theme_show_each_change_at_once`), and `menu` reads what there is.
- **A program makes a menu with `NewMenu`:** the example of a site, a package that is set up, an import. The three tables are no
  interface, and their columns may change.
- **`NewMenuItem::posts()` leads to the front page until somebody chooses a page as the homepage:** there the latest posts are on a new
  site. A menu with `front()` and `posts()` has the same page twice then, and marks both as the one somebody is on. So a menu that a
  new site begins with has one of the two.

```rust
use otwdesign_content::{NewMenu, NewMenuItem};

NewMenu::called("Main menu")
    .shown_at("top")
    .items([
        NewMenuItem::front(),
        NewMenuItem::entry(about.id).children([NewMenuItem::entry(team.id).called("Who we are")]),
        NewMenuItem::posts(),
        NewMenuItem::list("docs"),
        NewMenuItem::heading("More").children([
            NewMenuItem::term(news.id),
            NewMenuItem::link("Our shop", "https://shop.example.org").in_a_new_tab(),
        ]),
    ])
    .create_once()
    .await?;
```

It goes through what the screen's save goes through, and the rows are the same
(`a_program_makes_the_menu_that_somebody_would_have_made_on_the_screen`). What is wrong is an error that names each item and says
why, and nothing is kept: also an item that leads to nothing, which the screen leaves out and tells the person of
(`what_is_wrong_is_said_of_each_item_and_nothing_is_kept`). Inside a transaction of yours it is kept or undone with the rest, and
comes behind what that does with entries, categories and tags; elsewhere it has one of its own.

`create_once` is for a program that runs at each start or with each deployment. It makes nothing where a menu has the name, or where
each of its places has ever had one. So what somebody has done since stays: another name, another menu at the place, or none because
they took this one off or deleted it (`what_somebody_has_done_since_stays_at_each_start`). `create` says instead that the name or the
place is taken. Neither changes a menu that is there.

**What menus cost.** A page of a theme that is kept asks nothing for them. After a change the page that comes first reads all menus of
the site in one statement, each item with the title and the address of what it leads to, and in a second one the addresses of those that
stand under another entry; the pages after it ask for neither. Where the first place has no menu, one statement brings the first ten
pages. It is the same however many items there are
(`menus_take_one_statement_for_all_pages_and_one_more_for_entries_under_others`). On a site without a theme each `menu(..)` is these
one or two statements for its own place. What the screen, a save and a deletion run is under
[What a page costs](#what-a-page-costs), and `tests/menu_costs.rs` holds it.

Measured on 2 January 2027 on the machine and in the way that the pages of a site were (at the end of
[What a page costs](#what-a-page-costs)), with 20,000 posts, 9,000 pages in the Trash and menus of 200 items each: the version before there were menus and this one in turns, 25 times for a
page, 150 for a deletion of one page and 30 for one of fifty. In the middle it took

| | SQLite | PostgreSQL 17 | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- | --- | --- |
| A post, drawn without a menu and with two | 1.6, 5.6 ms | 5.9, 9.6 ms | 8.9, 13.8 ms | 5.8, 10.9 ms |
| The same, kept | 0.1, 0.1 ms | 0.3, 0.3 ms | 0.4, 0.4 ms | 0.4, 0.5 ms |
| One page deleted for good, before and now | 52.1, 51.2 ms | 10.0, 10.4 ms | 28.1, 28.8 ms | 24.9, 25.5 ms |
| Fifty at once, before and now | 38.1, 37.5 ms | 11.0, 11.6 ms | 40.3, 43.3 ms | 22.5, 21.9 ms |
| A menu, saved | 3.6 ms | 10.0 ms | 10.2 ms | 12.2 ms |
| The screen with a menu | 7.2 ms | 6.5 ms | 7.6 ms | 7.5 ms |
| Its box of posts: the latest, a search, all of them | 2, 56, 99 ms | 2, 13, 16 ms | 3, 73, 153 ms | 3, 69, 159 ms |

A page with both menus is 52 KB, and 9 KB without them. Whether a menu was made at all is asked within the statement of the site's
settings, and costs it 1 to 83 µs.

The screen has a script and a stylesheet of its own: 11.3 and 2.7 KB compressed, 36.7 and 10.3 KB as they are. They bring moving by
the mouse, a finger and the keyboard with them and need no library. No other page of the admin loads them, and no page of the site.

## A search for visitors

One more line on the provider, and visitors find what is published:

```rust
use otwdesign_content::{Search, theme};

otwdesign_content::service_provider::<User>().theme(theme!("themes/aurora")).search(Search::new())
```

```sh
cargo run -- migrate           # makes the table content_search
cargo run -- content:search    # writes the words of every entry that is there already
```

Run `migrate` before the new program answers: until the table is there, whoever saves something public in the admin gets an error with
nothing changed, and whoever searches gets one too (`without_the_table_the_command_says_what_comes_first`). `content:search` can run
while the site is used.

From then on each save writes the words of its entry. An application without that line has nothing of it: no table, no address,
no statement more at a save, and next to none of its code in the program (`a_site_without_a_search_has_no_table_and_asks_nothing_more`,
`a_site_without_a_search_has_no_page_for_it`).

**Run `content:search` again when the search was off for a while,** and not only the first time. What was saved meanwhile is found by the
words that it had before, until the command has run (`what_was_saved_while_the_search_was_off_is_put_right`). Nothing says so by
itself: a search that finds too little has no line in the log.

### What is found

- **Only what is public, at the moment of the search.** A draft, an entry in the Trash, one that is scheduled for later and one that
  stands under any of those are neither found nor counted (`nothing_is_found_or_counted_that_is_not_public`). A scheduled entry is
  found from its time on, and one under a page that is published again at once, with nothing having run for it
  (`an_entry_under_one_that_is_not_public_is_found_once_that_one_is`).
- **Posts, pages, and each type that was added.** `.searchable(false)` leaves out a type where it is added, and `Search::new().without(Kind::Page)`
  leaves one out for this application. The page of a theme shows those that have an address on the site.
- **By the title, the text and the excerpt.** Names of categories, tags and authors aren't looked in, nor is what a page shows around
  its text, nor what nobody reads there: a comment in the HTML, a script, the description of a picture.
- **Every word has to be there.** The last one may be the beginning of one, from its third letter on: `garden wat` finds "water garden",
  for whoever searches while they type. Capitals and accents make no difference, and no word is too common or too short to be one
  (`every_word_has_to_be_there_and_the_title_counts_the_most`). Where nothing has all the words, they are tried without their
  endings, one letter shorter and then up to three: `gardens` finds "garden".
- **The title counts the most:** first what has all the words in its title, then what has some of them there, then what says them often or
  in a heading, and among equals the newest.
- **What isn't a letter or a digit stands between two words.** `"`, `-`, `*`, `&` and `:` mean nothing, and no word that somebody types
  is one of the database's own (`signs_mean_nothing`). So `C++` looks for "c", and `.env` for "env".
- **Names out of code are found whole and by their parts.** `Admin::menu`, `content_menu_items` and `HttpClient` are found as they are
  written, as one word (`httpclient`), and by each part, `menu` or `client`. What has the name as it was typed comes before what only
  has its parts. The end of a part is none: `lient` finds nothing (`names_are_found_whole_and_by_their_parts`).
- **Chinese, Japanese, Korean, Thai, Lao, Khmer and Burmese** are found by every two characters that stand side by side, since nothing
  there says where a word ends: `東京` finds "東京の天気". It also finds what has the two characters by chance: `京都` finds "東京都". Each
  database does so in the same way, and none needs a plugin for it (`a_language_without_spaces_finds_what_it_says`).
- **Of what was typed** 120 characters and eight words are looked at, and of a word forty letters.

### The page of a theme

It is at `/search`, or where `Search::new().at("/find")` says, and the words are in `?s=`, as in WordPress. A form for it in the
theme's `layout.html`:

```html
{% if search %}
    <form action="{{ search.url }}" role="search">
        <input type="search" name="s" value="{{ search.text }}" aria-label="{{ __("Search") }}" required>
        <button>{{ __("Search") }}</button>
    </form>
{% endif %}
```

The theme's `search.html` draws what was found, and where it has none, `index.html` does. It is a list as the others are, `entries`
with its `pagination`, and the `excerpt` of each entry is the piece of its text around the words, with each of them in a `<mark>`. That is HTML
already, and those marks are the only tags in it, whatever the entry says
(`a_result_shows_the_words_where_they_stand`, `what_was_typed_is_a_text_wherever_it_stands`). A `·` stands in it where a heading, an
item of a list or another part of the text ends without a sign of its own. `entry.type_title` says what an entry is, such as
"Post" or the `singular` of a type of yours. `site/themes/aurora/search.html` is one. A hidden field, `<input type="hidden" name="type" value="docs">`, keeps a form to one type.

- **`/search` is the search's from then on.** A page of yours with that address gives way: say `.at(..)`, or give the page another.
  A route of the application's own comes first, as everywhere (`a_page_of_the_applications_own_knows_what_was_looked_for`).
- **There are ten pages of results at most.** `pagination.total` says how many were found in all, which may be more.
- **Nothing of it is kept and nothing is indexed.** The page of a search goes to whoever asked, with `Cache-Control: private, no-store`, and
  it tells search engines `noindex` (`nothing_of_a_search_is_kept`). The page with the empty form is kept as every other.
- **What somebody looked for stands in the address,** as with every search by a form like this. So it is in the access log of whatever stands in
  front of the site, and in the browser's history. This package writes it into no log, and hands it to the database as a value,
  beside the statement and not in it (`nobody_is_told_what_was_looked_for`). A database server that is told to log its statements,
  the slow ones say, logs their values too.

### Too many searches at once

A search by a common word goes through thousands of entries, so it may cost the other visitors only so much. Each copy of the
application makes four searches at a time, and never more than half as many as it has connections to the database: the pages keep theirs
(`only_a_few_search_at_a_time`, `a_small_application_searches_too`). Sixty-four more wait for two seconds at most, and whoever comes behind them is told at once. The database itself ends a statement that takes three seconds
(`the_database_ends_what_takes_too_long`), and a place is free again when the database is through with it, not when the
visitor has gone (`a_place_is_free_again_when_the_database_is_through`).

Whoever finds no place is told "Too many searches at the moment. Try again in a moment.", on a page of the theme, where
`search.busy` is true (`too_many_searches_are_said_on_a_page_of_the_theme`).

- **The log says that somebody was turned away,** once a minute at most and with the reason, and nothing of what they looked for.
- **That answer is a `429` with a `Retry-After`, and it says that the site is busy with searches.** It doesn't say that this visitor
  asked too often, which is what a `429` in the log of a proxy is easily taken for.
- **The places are everybody's.** Somebody who asks again and again by a common word can keep others from searching for as
  long as they go on, though never from reading the pages. Against that a site limits how often one address may search: in front of
  the application, where a proxy or a CDN does it, or by a middleware in front of everything:

  ```rust
  use laravel::http::{Next, Request, Response, middleware};
  use laravel::http::middleware::Throttle;

  /// Thirty searches a minute for each visitor.
  #[middleware]
  async fn few_searches(request: Request, next: Next) -> laravel::Result<Response> {
      if request.path() != "/search" {
          return Ok(next.run(request).await);
      }

      Throttle::per_minute(30).bucket("searches").handle(request, next).await
  }

  .with_middleware(|middleware, _| {
      middleware.append(few_searches);
  })
  ```

  Its `429` is the framework's own page and not one of the theme's (`a_site_gives_each_visitor_so_many_searches`). And it goes by
  the address that the framework knows. Behind a proxy that the application wasn't told to trust (`trust_proxies`) that is the
  proxy's: all visitors count as one, and the limit is everybody's together.

### A page or an answer of your own

What the page of a theme shows is there for any program, in an application without a theme too:

```rust
use laravel::prelude::*;
use otwdesign_content::{Kind, search_for};

#[laravel::query]
pub struct Looking {
    s: Option<String>,
    page: Option<u64>,
}

/// `GET /find?s=…`
pub async fn find(Query(looking): Query<Looking>) -> laravel::Result<View> {
    let search = search_for(looking.s.as_deref().unwrap_or_default()).kind(Kind::Post);
    let text = search.text().to_owned();
    let Some(found) = search.page(looking.page.unwrap_or(1)).await? else {
        laravel::abort!(404);
    };

    Ok(view("find", data! { text => text, found => found }))
}
```

```html
<form action="/find"><input type="search" name="s" value="{{ text }}" aria-label="Search"></form>
<h1>{{ found.total }} found</h1>
{% for result in found.entries %}
    <h2><a href="/blog/{{ result.path }}">{{ result.entry.title }}</a></h2>
    <p>{{ result.piece.marked|safe }}</p>
{% endfor %}
```

(`a_page_of_the_applications_own_shows_what_is_found` is this page.) `.kind(..)` once more adds a type, without it every type is looked
in, `.per_page(20)` is the most a page may have, and with `.any_word()` one of the words is enough.
`result.piece.heading` names the heading that the words stand under, for a link that leads there. `.keys()` in place of `.page(..)` hands out the
keys alone, a thousand at most, for an application that reads and orders the entries itself. Where there is no place the error is
`SearchIsBusy`: handed on by `?` it is the same `429`, and `error.is::<SearchIsBusy>()` is for who says it on a page.

### `content:search`

The command goes through all entries, the newest first, and writes the words of each that has none or others, a few at a time and each few in a
change of their own. So the site is used meanwhile. A run that was cut short has done what it has done, and the next one goes on with the
rest. It says how many were missing, and ends with `1` where some are left (`an_entry_that_is_refused_is_left_and_said`). Before
`migrate` has made the table it says that, and ends with `1` too (`without_the_table_the_command_says_what_comes_first`).

It is for what was there before the search was switched on, or switched on again; for an entry that a query wrote **past the
model**, of which this package hears nothing (`what_a_query_changed_is_put_right`); for one that a program saved outside of a transaction
where the words could not be written, which that program was told; and for a new version of this package that says to run it.

`content:search --fresh` empties the table first, and writes all of it anew. Until the command is through, visitors find what is written
again already, and nothing else. It is for MySQL and MariaDB, where [the index of the words only grows](#what-the-search-costs).

**Where the disk is slow,** MySQL can be busy with its index for a minute on end, and the command ends with `1` when five entries in a row
found no time. On a disk that writes 25 MB a second it had written the words of 4,900 entries after five minutes. On one of 6 MB a second
it ended after 21 minutes with 5,300 of 21,500 done, and the next time after three minutes with 330 more. Nothing is lost by that, so run
it until it ends with `0`:

```sh
for try in $(seq 30); do ./your-application content:search && break; sleep 60; done
```

That ends after thirty times at the latest: a mistake that no waiting mends, such as no database, ends the command with `1` too.

### What the search costs

Measured on 2 January 2027 with a release build on a server with eight threads and some other work (a load of 1 to 4), each database in a
container on it: 20,000 posts and 2,000 entries of a nested type, of 1,500 to 8,500 letters each, 20,960 of them public. MySQL and MariaDB
had room in memory for both tables (see below). A search took this long in the middle of thirteen times:

| | SQLite | PostgreSQL 17 | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- | --- | --- |
| A word that nearly every entry has | 121 ms | 50 ms | 116 ms | 85 ms |
| One that a tenth have | 18 ms | 8.9 ms | 20 ms | 13 ms |
| One that four entries have | 3.2 ms | 1.2 ms | 4.9 ms | 3.4 ms |
| One that none has | 8.2 ms | 1.2 ms | 7.5 ms | 5.2 ms |
| Eight of them | 144 ms | 60 ms | 224 ms | 158 ms |
| The tenth page | 128 ms | 58 ms | 111 ms | 86 ms |

What takes long is that every entry with the word is counted and put in order. The page of a theme took up to fifteen milliseconds more.
While thirty people searched for such words without a pause, a post that was drawn for the first time took at most 2 ms longer in the
middle and a save 1 ms, and on SQLite the post took 14 in place of 7 ms.

A save of an entry through the model took this long in the middle of 1,200 times, and 95 in a hundred were within what stands in brackets:

| | SQLite | PostgreSQL 17 | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- | --- | --- |
| Without the search | 0.07 ms (0.2) | 1.1 ms (2.4) | 3.1 ms (10.0) | 1.0 ms (2.1) |
| With it | 0.7 ms (33) | 2.5 ms (14) | 4.2 ms (11) | 1.6 ms (3.5) |

On PostgreSQL the words of a few entries wait together until one save puts them all into the index. In two runs of 300 saves that was one in
about sixty, and it took up to 62 ms. An entry of 500,000 letters, the longest that the form takes, took about 0.1 s to save on the three
servers and 0.05 s on SQLite, in place of 2 to 22 ms.

On the disk, for these 22,000 entries:

| | SQLite | PostgreSQL 17 | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- | --- | --- |
| The entries | 133 MB | 86 MB | 176 MB | 176 MB |
| The table of the search | 2 MB | 75 MB | 124 MB | 124 MB |
| Its index | 15 MB | 39 MB | 250 to 800 MB | 250 to 710 MB |
| `content:search` took | 64 s | 46 s | 77 s | 59 s |

**On MySQL and MariaDB the index of the words grows with every save.** What a save or a deletion takes out of an entry stays in the index,
though nobody finds it any more. A hundred saves a day are 36,500 in a year. So many, of these entries and by
four people at once, came to this on a twelve-core machine:

| | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- |
| The index after `content:search` | 801 MB | 709 MB |
| After 36,480 saves | 1,671 MB | 1,303 MB |
| After `content:search --fresh` | 777 MB | 701 MB |
| That took | 36 s | 45 s |

That is 16 to 24 KB for each save, and more where the texts are longer. `--fresh` gives back what has come since, and no more: the same words
of the same entries took from 250 to 800 MB after one filling and another, as the server happened to write them. So leave room for the larger
of the two, and run it when the index is well above that. With `innodb_ft_cache_size = 80000000` in the configuration of MySQL, in place of its
8 MB, the three were 641, 1,178 and 601 MB. How large the index is, whoever has the privilege `PROCESS` is told by:

```sql
select round(sum(file_size) / 1048576) as megabytes
from information_schema.innodb_tablespaces   -- innodb_sys_tablespaces on MariaDB
where name like concat(database(), '/fts%');
```

- **A search is one statement that finds and counts,** one for the texts of the entries that are shown, and one for where they stand where a
  type is nested. Where nothing has all the words the first is asked again without their endings, twice at most. On PostgreSQL one more sets
  the limit of time, within a transaction of their own. It is so however much there is (`a_search_runs_a_fixed_number_of_statements`).
- **A save of a public entry is two statements more,** three on SQLite: the entry is read once more, and its words are written. One that takes an
  entry off the site takes the words out. A draft costs nothing (`a_site_without_a_search_has_no_table_and_asks_nothing_more` counts each).
- **Several copies of an application, or a pooler in front of the database,** share its connections, and each copy makes its own four searches.
  Where a pooler has no more connections to give than those come to, the pages wait behind the searches. A copy with `DB_MAX_CONNECTIONS=4`
  makes two at a time, and one with 2 or 3 makes one.
- **On PostgreSQL a search is a transaction of its own** that sets its limit and is always undone. So with read replicas it goes to the
  connection for writes. It can be made within a change of yours, which stays as it is (`a_search_within_a_change_leaves_the_change_as_it_is`).
- **A save that changes no word writes nothing into the table,** and a change beside the texts, such as giving the entries of one user to
  another, doesn't read them either (`a_change_that_leaves_every_word_writes_nothing`).

What to know of the databases:

- **PostgreSQL** needs a database in UTF8, and `migrate` says so where it isn't one (`an_encoding_without_every_letter_is_refused`).
- **MySQL and MariaDB need room in memory for both tables,** `content_entries` and `content_search`. A word that nearly every entry has is found
  by reading the two, and with the 128 MB that these servers give all their tables as installed (`innodb_buffer_pool_size`) they come from the
  disk at each such search. That took 1.4 s on MySQL and 2.6 s on MariaDB, and more than three on a server with four threads, in place of 0.12
  and 0.09 s. A rare word takes about 4 ms either way. So set it to more than the two have together, here 300 MB, which the server says:

  ```sql
  analyze table content_entries, content_search;

  select round(sum(data_length) / 1048576) as megabytes
  from information_schema.tables
  where table_schema = database() and table_name in ('content_entries', 'content_search');
  ```

  Where it is too small, a search for such a word can go over its three seconds though nobody else is searching. The visitor then reads "Too many
  searches at the moment. Try again in a moment.", a `429` with `Retry-After: 5`, and the log says "a search was turned away …: it took too long".
- **MySQL and MariaDB** find what is committed. A test of yours that saves an entry and looks for it within one transaction, as tests mostly run,
  finds nothing there. And a server that was told an `innodb_ft_min_token_size` above 3, which is what it is as installed, knows no words of one letter.
- **SQLite** has to have FTS5, which the framework's own build of it has.

## Where the site shows an entry, and previews

On a site with [a theme](#a-theme-draws-the-site) all of this is there. Where the site's pages are the application's own, this
package doesn't know where they are until it is told, once for posts and once for pages (a [type that was added](#content-types)
says it with `.at(..)`, and its preview with `.previews(..)`):

```sh
CONTENT_POST_ADDRESS="/blog/{slug}"
CONTENT_PAGE_ADDRESS="/{slug}"
```

(or in code: `.with_config(|config, _| config.section_mut::<ContentConfig>().post_address = Some("/blog/{slug}".into()))`.)
From then on an entry that a visitor finds at that moment has "View" on the list, a permalink under its title and "View
post" in the message after a save. One that isn't public has none of them: a draft, one waiting for review, a scheduled
one, one in the Trash.

`{slug}` is the entry's `public_slug`, encoded as one part of the path. A page is linked to by its own slug alone, as
`find_published` finds it, or with those of the pages above it where you write `{path}`: see "Pages under others". An address
that a browser would write otherwise, or that has neither of the two, stops the application when it starts, with what to
write.

**Previews.** Take the page apart where it has found its entry, and hand the second part over:

```rust
/// `GET /blog/{slug}`: what the public reaches. It stays as it is.
pub async fn post(Params(slug): Params<String>) -> laravel::Result<Html> {
    let Some(post) = find_published(Kind::Post, &slug).await? else {
        laravel::abort!(404);
    };

    show(post).await
}

/// The page itself, of a post that is published or of one that isn't yet.
pub async fn show(post: Entry) -> laravel::Result<Html> { /* … */ }
```

```rust
providers.add(
    otwdesign_content::service_provider::<User>()
        .previews(Kind::Post, pages::show)
        .previews(Kind::Page, pages::show_page),
);
```

Then the Publish box has "Preview", and "Preview Changes" for what is public already, and an entry that isn't public has
"Preview" on the list. The button keeps what is typed (the autosave above) and opens the site's own page with it, in a
tab of its own. The address is one of the admin's, `{admin}/posts/7/preview`, and what is true of every preview is in
the admin's README ("Where a record is seen on the site, and its preview"): it is asked at each request who may edit the
entry, each person sees their own unsaved words and nobody else's, and no cache and no search engine keeps it. The
site's own addresses show no draft, whatever is written behind them.

- **The entry handed over** has the title, the text and the excerpt as they were typed, judged as a save judges them, and
  everything else as it was last saved. It may be a draft: with no title, no slug and a date that means nothing yet. The
  categories and the tags are read by its id as for any entry, `filed(&[post])`, and are the saved ones; the featured
  image is too. The line beside the button says which of these somebody has changed since.
- **It can't be saved.** It holds words that nobody has saved, so `update!` on it, or on any entry while the page is
  drawn, is an error and changes nothing. Count visitors in the route that finds the entry, by a statement
  of its own. (A task that the page starts and leaves behind, `spawn`, isn't seen by this: let it save no entry.)
- **What the pages are drawn behind**, where they can't do without it, goes to `previews_behind(middleware)`: the site's
  Inertia, its content security policy, its language. Not a cache.
- **On another host than the admin's** (`https://www.example.com/blog/{slug}`) there is View and no preview: the page would
  run on the admin's host, which such a site was set apart from.
- **A row this version doesn't know** ("Rows this version doesn't know") has no preview until it has been saved.

`site/` in this repository does it for posts and for pages, with the title, the picture, the excerpt, the text, the
categories and the tags, and for three types of its own.

## Discouraging search engines

Settings → Reading has WordPress's "Discourage search engines from indexing this site", for a site that isn't ready
yet, or is nobody's business. Whoever holds `manage_reading_settings` ticks it, an administrator as installed. As
WordPress says beside it, it is up to search engines to honor this request: it hides nothing from anybody.

While it is ticked, every page of the site is answered with

```
X-Robots-Tag: noindex, nofollow
```

WordPress writes the same words into the page, as a meta tag. A package has no hold on the site's HTML, and to a search
engine the header says the same. **There is nothing to add for it:** the package's provider puts the header on what the
framework's `web` group answers, in front of the group's other middleware.

- **It is put on pages**: answers in HTML, an error page among them. A `304 Not Modified` has it too, so that whoever
  kept the page from before hears of it. Pictures, files, feeds and data go out as they are, as WordPress's meta tag
  isn't on them either, and so do the files in `public/`.
- **A page that is in no group,** as one that a shared cache may keep is, takes it by one line:
  `route.get("/", home).middleware(otwdesign_content::DiscourageSearchEngines)`.
- **A page that should never have it** leaves it out by
  `.without_middleware::<otwdesign_content::DiscourageSearchEngines>()`, and a site that writes the meta tag itself takes
  it off everywhere, in `with_middleware`: `middleware.remove::<otwdesign_content::DiscourageSearchEngines>()`.
- **What a page says to search engines itself** (an `X-Robots-Tag` of its own) stays beside it. Search engines go by the
  stricter of the two.
- **The admin's own pages** don't have it. They are behind the sign-in, and the sign-in page says nothing to search
  engines, ticked or not.
- **With [a theme](#a-theme-draws-the-site)** its pages have the header and the meta tag from the next visit on, in every copy of
  the site, and there is no sitemap until the tick is off again.

A site leaves out its sitemap or its feed, or writes the meta tag, by asking:

```rust
// GET /sitemap.xml
pub async fn sitemap() -> laravel::Result<Response> {
    if otwdesign_content::discourages_search_engines().await? {
        laravel::abort!(404);
    }
    // …
}
```

**No page waits for the database for it.** Each server keeps the setting in memory. It reads it as it starts, in one
statement by a row's key, and again beside a visit when the last time is a minute ago or more: once, however many visit.
The copy it was changed on has it with the next page, and every other one that is visited within about a minute. A copy
that nobody visited for a while answers its first page with what it knew at its last look, and follows from then on.
While nobody visits, nothing is asked, so a database that goes to sleep then is left asleep.

`discourages_search_engines` answers from the same memory, and has it read again in the same way. In a queue worker, a
command, the scheduler and a test, which keep nothing, it asks the database, so that a sitemap a job writes is right:
one statement each time, and an error where the database can't be asked.

What to know:

- **A copy that can't reach the database** goes on with the last it knew. One that never could, because it has just
  started or `migrate` hasn't made the table yet, says nothing to search engines. It is tried again a minute later, and
  not by every visit. The log has a line when it begins to fail and one when it works again. A page that is answered in
  the first moments of a server, before its first look has ended, is without the header too.
- **A cache of pages in front of the site,** a CDN or a proxy, gives out what it kept, with the header or without it, until
  it asks again: purge it after ticking the box, and after taking the tick off. A cache that is middleware of the site's
  own keeps pages without the header when it is added to the `web` group after this package, as `web.append(..)` does,
  and then they have it at once. One that is added with `web.prepend(..)` or to the global middleware stands in front of
  this package's, and keeps the header with the page.
- **An application that runs requests under other connections** (`db::using_connection`, with a database for each
  customer, say) has the setting once for each: a page goes by the connection it ran under, and the first look at it
  begins beside the first page. Switch for the whole application then, with `middleware.append(Customer)`. A switch that
  is in the `web` group stands behind the header, which goes by the application's own connection there. Put the header
  behind it:

  ```rust
  .with_middleware(|middleware, _| {
      middleware.remove::<otwdesign_content::DiscourageSearchEngines>();
      middleware.web(|web| {
          web.append(Customer).append(otwdesign_content::DiscourageSearchEngines);
      });
  })
  ```

- **Don't shut the pages in `robots.txt` as well.** A search engine that may not fetch a page never sees its header, and
  may go on showing the address.
- **A server of the application's own,** made from `Application::into_router`, doesn't look as it starts: its first page
  begins the first look. `discourages_search_engines` asks the database there.
- **In a test** (`APP_ENV=testing`) no page begins a look. A save on the screen counts from the next page on, and
  `app.tick("content:search-engines")` is a look.

## On the Dashboard

WordPress's two boxes, with what this package knows of. The Dashboard waits for neither: they are asked for in one request
behind the page, and one that is slow or fails says so in its place.

- **At a Glance** says how many posts, how many pages and how many entries of each other type are published, for whoever may
  write posts. Each number leads to that list for whoever has it. Drafts, entries that wait for review, scheduled ones and those
  in the Trash are in no number, whoever looks, so it tells nobody of an entry they may not read. While search engines are
  discouraged, **Search engines discouraged** stands under the numbers and leads to Settings → Reading, for whoever may change
  it.
- **Activity** is for everybody who may enter the admin. "Recently Published" has the last five posts. "Publishing Soon" has
  the next five that are scheduled, for whoever writes posts: everybody's for those who may edit other people's posts, and
  their own for the others. A title leads to the post's form for whoever may edit it, and for everyone else to its page on
  the site, where the site has said where that is (`CONTENT_POST_ADDRESS`).

WordPress's also has the latest comments, its version and the theme, and this package has none of the three.

What the one request for both takes with 20,000 posts, on debug builds, medians of 25, for an administrator and for a
reader, who has Activity only. The list of posts, for the administrator, is there to compare with:

| | PostgreSQL | MySQL | MariaDB 10.6 | SQLite |
| --- | --- | --- | --- | --- |
| Both boxes | 18 ms | 39 ms | 26 ms | 212 ms |
| A reader's one box | 4 ms | 6 ms | 10 ms | 4 ms |
| The list of posts | 28 ms | 56 ms | 42 ms | 437 ms |

The time goes to counting what is published. The posts in Activity come straight from an index, however many there are.
SQLite does without that index once `ANALYZE` was run on the file: a reader's box took 178 ms then.

## Boxes and columns of other packages

A package of its own, or the application, may add a box to the form of a post, a page, an entry of another type, a category or a
tag, and columns to their lists: a title and a description for search engines, say. The admin's README says how, under "Adding
to another package's screens", and it needs nothing from this one:

```rust
app.admin().extend("posts", Seo);       // and "pages", "categories", "tags", and the key of a type that was added
```

`site/src/seo.rs` in this repository is a whole one, with its table in `site/database/seo`, and `site/src/pages.rs`
prints what it stored in the head of a post's page. This package does its part in each of its own changes:

- **What is typed into a box** is stored in the change that saves the entry, behind its row, or neither is. A category
  or a tag that was made on the way is undone with it. A change that the database ends and that is made again asks the
  box again.
- **The Trash** leaves it. An entry, a category or a tag that is **deleted for good** takes it along, on its list, and
  where the application deletes one through its model (`Entry`, or Spatie's `Tag`). What a statement of SQL deletes is
  heard of by nobody: a foreign key of the other package's table covers that.
- **Earlier versions, autosaves and previews** are without it. A draft that an autosave makes of a new post has
  nothing in the box until it is saved, and what was typed there is still on the form.
- **"+ Add Category"** on the form of a post has no box; the form beside the list of categories does.

An extension with a box costs the form one statement and one with a column the list one, however many rows it shows.

## Reading what is published

The application's pages use two functions for entries, and a few for the tree of pages, categories and tags. The two hand out entries
that are published and whose date has come, and nothing else: no draft, no entry waiting for review, none from the
Trash, none scheduled for later, and no row under a status this version doesn't know.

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

/// The ten newest posts, each with its body.
let latest = published(Kind::Post).limit(10).get().await?;

/// The same ten for a page that shows no body.
let latest = published(Kind::Post).limit(10).in_brief().await?;
```

A type that was added is read by the same functions, as `Kind::own("docs")`. What is at an address, for it or for several types at
once, `find_by_path` says: see "[Where the site shows them](#where-the-site-shows-them)".

**A list, a menu and a sitemap show no body: read them with `.in_brief()`.** It gives the same entries in the same
order, by as many statements as `.get()` takes, each as a `Brief`: its key and kind, title, `public_slug`, excerpt, author,
parent, place, featured image, and when it was published and last saved. A `Brief` has no `body` at all, where an `Entry`
with its body left out would look like one whose body is empty. A body has up to 500,000 characters, so what this saves
grows with them: five hundred posts of six kilobytes are 3.1 MB with their bodies and 150 kB without. WordPress's nearest
is `'fields'` of `WP_Query`, which leaves the ids alone, or the ids with their parents.

**The post before one and the post after it**, for the foot of its page:

```rust
let beside = published(Kind::Post).next_to(&post).await?;
if let Some(older) = &beside.older {
    // older.title, older.public_slug
}
/// Among the posts of a category and those under it, or with a tag, or by a condition of your own.
let beside = published(Kind::Post).in_category("news").next_to(&post).await?;
```

These are WordPress's `get_previous_post` and `get_next_post` in one call, each a `Brief` or `None`: `older` is the
"previous" one. Of posts published in the same second the one that was added first is the older, as in WordPress since
6.9, so whoever goes from one to the next meets each once. The post itself needn't be public. In a preview a draft has the
public ones on both sides of its date, and what is still to come has the newest one as its older. Both together are one
statement, and in a category or with a tag two, that begin at the post's own place in the order: the oldest of 20,000
posts takes no longer than the newest. WordPress's `$in_same_term` means whatever the post itself is filed under; here the
page names the category. Its `$excluded_terms` has no counterpart: use a `.filter(..)`. Nor is there a list of what is
newer than a date, to take one from, as with `get_adjacent_post` or `date_query`: a list has the newest first, so the
first one newer than a post would be the newest of all, and not the one after it.

`.oldest_first()` turns a list round, for a course that is read from its beginning: WordPress's `'order' => 'ASC'`.
Whichever way a list goes, `older` is older.

### Pages under others

A page that stands under another can have it in its address: `/about/team`, as in WordPress. Three functions know of it.

```rust
use otwdesign_admin::SiteAddress;
use otwdesign_content::{FoundPage, find_page, page_tree, path_of};

/// What no route and no file has: `route.fallback(pages::show)`, after the other routes.
pub async fn show(request: Request) -> laravel::Result<Response> {
    let Some(FoundPage { page, path, moved }) = find_page(request.path()).await? else {
        laravel::abort!(404);
    };
    if moved {
        return Ok(Redirect::to(address(&path)?).into_response());
    }
    // …
}

/// Where a page is, by its path. It percent-encodes each part.
fn address(path: &str) -> laravel::Result<String> {
    let address = SiteAddress::new("/{path}").map_err(laravel::Error::msg)?;
    address.of(path).ok_or_else(|| laravel::Error::msg("a path has no empty part"))
}

/// A menu of every page: each has its title, its path and how deep it is, and comes after the one it stands under.
let menu = page_tree().await?;

/// The path of a page in hand, for a link to it: `about/team`. `None` for a page that isn't public.
let path = path_of(&page).await?;
```

Set `CONTENT_PAGE_ADDRESS="/{path}"` too, and the admin links there. A post stands under none, and `{path}` in its address
stops the start.

- **A page that isn't public is in no path.** Under a draft, a page that is planned or waits for review, or one in the Trash,
  a path begins below it, whatever stands above: under the draft `about`, `team` is at `/team`. That is so in the admin too,
  whoever looks. WordPress keeps the draft's slug in the address. Published, it is in the paths under it from then on, and
  their old addresses lead to the new ones
  (`a_page_above_that_is_not_public_is_never_named`).
- **`find_page` goes by the last part,** which no two public pages share. So a page that was moved is found at its old address
  too, and `moved` says to send whoever asked there on to its `path`. So does the slug a page had before ("An address that an entry
  had before"). What stood before the last part isn't judged: the answer
  is the same whether it named a page that isn't public or one that never was. It takes the path of an address as the request
  has it, percent-encoded or not.
- **Two pages of one name have two slugs,** wherever they stand: the second `team` is `team-2`. WordPress lets them share one
  under two parents.
- **Write no route `/{*path}` for it.** It would come before the files, the admin's style sheet among them. And a page whose
  path begins as another route's does isn't reached: with posts at `/blog/{slug}`, what is under a page `blog` is not.
- **A line without a beginning is no path.** Only something else than this package stores a page above itself, or, but for one
  moment ("Left as it is"), more than ten under each other. Such a page is at its slug alone.

`path_of` asks nothing for a page at the top and one short statement for any other: 0.04 to 0.4 ms, with 500 pages and with
5,000. `find_page` is one statement for a page asked for at its path, and one more where nothing is there. A page under others
that is asked for by its slug alone, as at an address it had before, takes that of `path_of` too. For more than one path ask
`page_tree`: it is one statement for every public page there is, without its body or excerpt, in the order of the menu
(`menu_order`, then the title), and takes up to 3 ms for 500. A site with thousands keeps what it makes of them. In WordPress
these are `get_page_by_path`, `get_page_uri`, and `get_pages` or `wp_list_pages`, whose HTML is the application's own here:
`site/src/pages.rs` has a menu.

### An address that an entry had before

As in WordPress, whoever follows an old link finds the entry where it is now. The address that an entry had while it was public is
kept as it ends: because the entry was renamed, moved, taken back or planned for later, in the admin or by a program that writes
through the model. `find_page` and `find_by_path` answer `moved: true` for it, with the `path` that the entry has now:

```rust
/// `GET /blog/{slug}`
pub async fn post(request: Request) -> laravel::Result<Response> {
    let asked = request.path().strip_prefix("/blog/").unwrap_or_default();
    let Some(Found { entry, path, moved, .. }) = find_by_path(&[Kind::Post], asked).await? else {
        laravel::abort!(404);
    };
    if moved {
        return Ok(Redirect::to(format!("/blog/{path}")).into_response());
    }
    // …
}
```

`find_published` doesn't look there. It is for a page that wants the entry of that slug and nothing else.

- **Send on with a redirect that no browser keeps,** as `Redirect::to` is one. An entry may have its old name again tomorrow, and a
  browser that kept the way would go round in a circle.
- **Every part of a path may be an old one:** after `guides` was renamed to `handbook`, `guides/install` leads to `handbook/install`
  (`an_address_of_a_nested_type_leads_on_from_any_level`).
- **An entry that is there has its address, whoever had it before.** And of two that had the same one after the other, the last has
  it (`a_new_entry_takes_the_address_over_when_it_is_public`, `it_is_the_last_one_who_had_it`).
- **Nobody is told of what isn't on the site now.** The old address of a draft, or of an entry in the Trash, is answered as one that
  never was (`nobody_is_led_to_what_is_not_on_the_site`).
- **An entry that is found costs nothing more,** and an address that leads nowhere one statement. A save that ends an address writes
  one row (`it_is_one_statement_where_nothing_is_found_and_none_where_something_is`).
- **Not kept:** the address of an entry that moves to the Trash, since it has the same slug when it comes back; of those that go up
  as the one above them is deleted; what a query changes; and a slug with letters that no slug of this package has.

### The way to an entry's form

`edit_link` gives the address of an entry's form for somebody who is signed in and would be let in there, and `None` for everybody
else. It is WordPress's `get_edit_post_link`, for an "Edit" on the entry's own page:

```rust
use otwdesign_admin::Access;
use otwdesign_content::edit_link;

let edit = match request.user::<User>().await? {
    Some(user) => edit_link(&Access::for_user(&user).await?, &post).await?,
    // A visitor who isn't signed in costs nothing.
    None => None,
};
```

It goes by the rules that the form goes by, for every type (`it_leads_to_the_form_of_whoever_may_open_it` opens the form for each
role and each state), and asks the database nothing beside what `Access` read of the person. Don't keep a page with such a link for
everybody.

### Categories and tags on the site

Each function is one statement, however much there is. A list in a category or with a tag takes a short one more, for each of
them at most, where it has no limit or one above a hundred, and on SQLite always; its `.count()` does so on SQLite alone.

A tag is among them once a post that is
published has it: whoever may write a post can name a tag, and until the post is approved that name is nobody's to read.
A category is public as it is made, since only whoever holds `manage_categories` makes one.

```rust
use otwdesign_content::{TermKind, categories, filed, find_term, post_counts, tags};

/// The posts of the category at `/category/{slug}`, and of those under it.
let Some(category) = find_term(TermKind::Category, &slug).await? else {
    laravel::abort!(404);
};
let posts = published(Kind::Post).in_category(&slug).limit(10).get().await?;

/// The posts with a tag. The two narrow the same query, and go together.
let tagged = published(Kind::Post).tagged("rust").in_category("news").get().await?;

/// What each post of a list is filed under, by the post's key. For a list in brief: `filed_by_key(&ids)`.
let filed = filed(&posts).await?;

/// Every category with how deep it is, each after the one it is under; the forty-five tags that the most published
/// posts have, by name, as WordPress's cloud shows; and how many published posts each has, by its key.
let tree = categories().await?;
let cloud = tags(45).await?;
let counts = post_counts(&cloud.iter().map(|tag| tag.id).collect::<Vec<_>>()).await?;
```

### Pictures, and what to mind

The featured images of a page of posts, asked of the admin's library, whichever package that came with. Media's reads all of
them in two queries. `featured_media` is an id and no promise: a picture that was deleted isn't among the answer.

```rust
let posts = published(Kind::Post).limit(20).in_brief().await?;
let ids: Vec<i64> = posts.iter().filter_map(|post| post.featured_media).collect();
let pictures = otwdesign_admin::Library::for_visitors(&ids).await?;
for post in &posts {
    if let Some(picture) = post.featured_media.and_then(|id| pictures.get(&id)) {
        // picture.url, picture.alt, picture.width, picture.height, picture.sizes
    }
}
```

A slug that no category or tag has finds nothing, and `in_category` and `tagged` then give no entries: ask
`find_term` first where the page should answer 404. It finds a category whether it has posts or not, as WordPress does,
and a tag that no published post has not at all, where WordPress answers with an empty page under its name. A slug is
compared as it is stored, on every database: `News` doesn't answer for `news`. `site/src/pages.rs` has the pages of a category and of a tag, a post's own links to both, and the
categories with their counts on the home page.

`text` there is the application's own escaping (`&`, `<`, `>`, `"`, `'`), or its template engine's.

**Escape everything but the body.** The title, the excerpt, the slug and whatever else a page prints of an entry
are text, and so are the name and the description of a category and a tag, which whoever may write a post can name.
A row that something else wrote can hold anything in them: `site/src/pages.rs` shows it, and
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
  written. Filter its body with `otwdesign_admin::filter_html` first, unless its writer is trusted as an editor
  is, and check what the row then holds, in the transaction that wrote it:
  `otwdesign_admin::stored_as_written(tx, otwdesign_content::TABLE, "body", "id", id, &body)`. A body is safe to
  print only as it was written ("A body is kept only as it was written").

- `published(kind)` is a query, newest first unless it is told `.oldest_first()`, so a page takes what it shows: add `.limit(..)`, `.offset(..)` or a
  `.filter(..)` of your own, then `.get()`; `.count()` is the number for a pager. `.get()` gives each
  entry whole, with a body of up to 500,000 characters, and `.in_brief()` without it. Take no more entries than the
  page shows (`.limit(..)`), and never all of them.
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
- Neither is ever an error for what a row holds: a row the package can't read is left out. Nor for what an
  address holds: on MySQL and MariaDB, a slug with a character that the table's character set can't write (an
  emoji asked of a table that is still `utf8mb3`, Hebrew of one that is `latin1`, which are tables the second
  migration has not converted) is the slug of no entry, and `find_published` answers `None`. The server refuses
  that comparison in its own words (MySQL's error 3988, MariaDB's 1267), and those two refusals are read as
  "nothing found" there, and where the list and the parent picker are searched for such text;
  `the_table_holds_any_character_whatever_set_its_database_has` asks all three on a table in each set.
- A route that shows entries is the application's, with the application's rules. These functions check no
  permission: what they hand out is public.
- A page that caches what it shows should remember that a scheduled entry appears by the clock, with no event to
  clear a cache on, and that a bulk action of the lists writes its entries in one statement, which raises none of
  the model's events (`Updated<Entry>`, `Deleted<Entry>`) either.
- `Entry` is a Laravel model, for an application that needs more: `author_id` for a byline, say. Queries of the application's own that don't start from `published` see every
  entry, drafts included. They are also where a row of a type this version doesn't know is an error: the model
  can't read one, and the package's own screens and functions never ask for one.

## Hearing of every change

An application that keeps what it made of its content, a menu, a feed, a whole page, has to know when that is no longer true.
`ContentChanged` is one event for every change of an entry, a category or a tag:

```rust
use laravel::event::Event;
use otwdesign_content::{About, ContentChanged, Kind};

.with_events(|events, _| {
    events.listen(async |event: Event<ContentChanged>| {
        if event.public && event.about == About::Entries(Kind::own("docs")) {
            menus::forget().await?;
        }

        Ok(())
    });
})
```

It says what the change is `about`, the `ids` of what changed, what became of them (`change`: added, saved, trashed, restored or
deleted), and whether a visitor may see a difference (`public`), which they don't where drafts alone changed.

- **One change is one event,** however many entries it is about: a bulk action on a thousand posts is one, with a thousand keys
  (`many_at_once_are_one_change`).
- **Whatever makes the change tells of it:** the forms and the actions of the lists, a user's entries that are given to somebody
  else, a file's address that is written anew in the texts, a post that is put under the default category, and a program that
  writes through the model (`what_changes_behind_the_screens_is_told_of`).
- **`listen` is told once the change is kept,** and never of one that wasn't. **`listen_at_dispatch` is told inside the change:** what
  that listener writes is kept or undone with it, and where it fails the change is undone. So a mark that it sets is never missing
  for a change that was made in the admin (`a_listener_inside_the_change_is_part_of_it`). A program that writes through the model has the
  same within a `db::transaction` of its own. Outside of one its entry is written by the time that the listener is told, and stays so where
  that one fails: the program is told of the error (`a_program_has_its_change_undone_within_a_transaction_alone`).
- **A query tells nobody,** as everywhere in Laravel. An import that writes with `Entry::insert` says it itself, in the same
  transaction: `ContentChanged::entries(Kind::Post, Change::Added, ids).dispatch().await?`. So does a query that deletes, with
  `Change::Deleted`: [the menus](#menus) listen to this event as an application does, and without it an item that led to what is gone
  stays in its menu, where only the screen shows it.
- **What changes along isn't named:** the entries under a category that is renamed, or those that stood under a deleted one.
  Autosaves and earlier versions are no content, and the settings and menus of a site are nobody's entry: a menu that is saved is
  told to nobody but the pages of a theme.

## What a page costs

Every admin page runs the admin's own two queries first: the signed-in user, and what they hold.

| Page | Queries | The package's own |
| --- | --- | --- |
| The list of posts, with any view, month or order | 7 | the counts and months, the page of rows, their authors' names, their categories and tags, and the categories for the filter |
| The same with a search, or narrowed to a category, or both | 8 | one more, to count what was found |
| The list of pages | 6 | the first three of those, and where every page stands. That isn't asked where they fit on one page of the list, nor above 2,000 pages: 5. Where `CONTENT_PAGE_ADDRESS` has `{path}`, one more when a public page on it stands under another |
| The same by date or title, or in the views of drafts and of what waits; and with a search | 5; 6 | the first three; and the count |
| A post's add screen | 3 | the categories, for the box and for the parents of a new one |
| A search in the Author box | as the form it is asked of, and two more | who holds the capability, and those of them who are found |
| A post's edit screen | 7 | the entry, its author's name, its categories and tags, the categories to choose from; how many versions it has and the person's own autosave, in one |
| A page's add screen | 3 | one page of parents to choose from |
| A page's edit screen | 6 | the entry, its author's name, its parent and one page of parents to choose from, and the same one of its history. Where the address has `{path}`, one more for a public page that stands under another; and one more where [the theme](#a-theme-draws-the-site) has templates to choose for a page |
| A preview of a post, of a page | 7, 5 | the entry as its edit screen reads it, and once more as the page is given it. With somebody's own unsaved words 8, 6, and one more once those have been replaced or saved. The page's own come on top |
| The compare screen of a post, of a page | 9, 8 | what the edit screen reads, with three for the history in place of its one: at most a hundred versions without their words, the autosave, the names |
| The words of a version there | 7 | what the edit screen reads, and the words in place of its one for the history. Those the entry has: 6 |
| A search in the parent picker | as the form it is asked of | the same statement, narrowed by what was typed |
| Categories, Tags | 4, 5 | the page of rows, how many published posts each has; tags are counted by a statement of their own. The form for a new one, beside the list, takes none more |
| The form of a category, of a tag | 4, 3 | the one that is edited, and for a category those to choose a parent from |
| The names the Tags box suggests | 3 | one statement, for twenty names, or for the forty-five most used |
| The Dashboard | 2 | none |
| Its two boxes, in one request behind it | 5; 3 for a reader | how much is published of each kind; the last five posts; for whoever writes, the next five. Whether search engines are discouraged is in memory |
| Settings → Reading | 3; 5 with a theme | the settings; and with a theme the pages to choose from, and one more where one of those stands under another |
| Appearance → Theme | 3 | the settings. For a logo or an icon that was chosen the library is asked besides |
| Appearance → Menus, with a menu | 8 | every menu and the one that each place shows; its items, and what they lead to: entries, the pages above those, categories and tags |
| The same for a new menu; Manage Locations | 4 | the first two of those |
| What a box of it offers: the latest of a type, all of them, a search | 3, 5, 4 | one page of them; the pages above those on it, for their addresses; and for all of them how many there are |
| Categories and tags there | 3 or 4 | one page of them, and how many there are or how many posts each has |

| Change | Queries |
| --- | --- |
| Adding a post as a draft, under one category and with two tags | 12 (13 on MySQL, which reads the new row back) |
| Adding a post that is published, the same | 13 (14 on MySQL): one more, for the slugs that are taken |
| Adding a post under no category | 9 (10 on MySQL): it is given the default one |
| Saving a post whose categories and tags are left alone, with other words | 12; 13 when it is published under a slug it didn't have; and one more when the form says what it showed. Nothing is written to Spatie's tables |
| The same with the words it had (of status, date, address, image) | one less than that, as before there was a history |
| Putting it under another category, giving it a new tag, or taking some off, with the words it had | 14, 19, 13; and on MySQL and MariaDB one more for each after the first that is taken off |
| What is typed, kept beside a post | 10; 8 beside a page |
| What is typed, made a draft | as adding a post under no category |
| Saving an entry and giving it to somebody else | four more: who it is, their account held, and whether they may write such entries, in two |
| Restoring a version | 14: it reads the entry, the version and the person once, and saves |
| Adding a page under another | 6 (7 on MySQL), as in 0.1.0: the line above the parent is read with nothing held, and nothing is held for it |
| Saving a page where it is | as a post, and one more when it has a parent: whether that is a page that is there |
| Changing the address of an entry that visitors can read: another slug, or a status that takes it off the site | one more, for the address it had |
| Choosing another template for a page | two more: the one it has, and the new one. A new page takes one more, where the theme has any |
| Moving a page under another | 12 with other words, 11 without: the look (the line above the parent, and the levels under the page), the page and the line held in one statement, and the levels counted again behind the hold |
| Moving entries to the Trash | 10 at most, and 11 for posts: one statement for each status among them |
| Restoring pages, posts | 8, 9 |
| Deleting posts for good | 11, and one more for each post: Spatie's package takes the tags off one post at a time |
| Adding, saving, deleting a category | 12 (13 on MySQL), 14, 11; adding one from a post's form is the first of these; deleting takes one more for each category after the first and for each parent that children go to, and two for each post that had no other category, where they are fifty at most |
| Adding, saving, deleting a tag | 9 (10 on MySQL), 12, 8; and one for each tag after the first |
| Deleting pages for good | 9, and one more for each page that takes their children: 10 when they had one parent; on MySQL and MariaDB two more for each |
| Deleting anything for good on a site that shows [menus](#menus) | one more than that, for all that goes at once: whether a menu has some of it. Where one has, three more, and for each such menu one that takes the items out and one for each level that what stood below them comes to. So for one item of one menu five |
| Saving a menu | 11; 12 where it has fewer items than before, and 12 for a new one that is given a place. Its items are written in one statement |
| Choosing the menu of a place; deleting a menu | 8; 10, and one more for each place that showed it |
| A program's [`NewMenu`](#menus), for one place | 8; and at each start after it 1, or 2 where the menu has another name by then |

What [a search for visitors](#what-the-search-costs) adds to a save, on a site that has one, is said there.

A featured image adds no query of this package's to any of them. The form of an entry that has one asks the library for
the file, once, and so does the save that brings another; the lists, a form without one and a save that leaves the
image alone or takes it off ask nothing. What the answer costs is the library's own: Media's is two queries, so a
post's form with a picture is 9 and a page's 8. (Media's reads its storages once more when a form is opened from
another screen, with a picture or without, as it did before: see its README.)

Apart from what the table says of deleting, the numbers don't grow with the number of entries, authors, pages,
categories or tags, and `tests/queries.rs` holds each to its number. What filing a post costs grows with how many
tags it is given in that save: one statement for each it is given, three more for each it is the first to have, and one
more when there is such a one, which looks for a tag that has that name and that nobody told this package of,
since Spatie's package writes them one by one. Fifty is the most. On MySQL and MariaDB each tag a save takes off is a
statement of its own as well: given many in one, they read the whole of a small table and hold it, and nobody could file
a post until that save was through.

On PostgreSQL each change in the table runs two statements more than its number, and on MySQL and MariaDB four: the
server is told how long the change has, by which it is ended there when it takes more than eight seconds ("A change has eight
seconds"). SQLite is asked nothing, and no page is.

One of them is above 0.1.0's besides, on three of the four databases: a change that writes a body (an add with a body, a
save whose body is not the one the entry held, an autosave), by anyone, runs one statement more on MySQL, MariaDB and
PostgreSQL, which reads the body back from the row ("A body is kept only as it was written"). And a save that changes
the title, the text or the excerpt runs one more on every database: it copies what was there into the history, inside
the database, so no text goes there and back for it. Every other number of
a page's is 0.1.0's or below it, and a post's is that and what the table says of its categories and tags. A save's
count includes what the admin itself reads of the form before it hands the save on, and the account and its grants
read again inside the transaction.

A bulk action reads the ticked entries twice:
once with nothing held, to find the entries that are the person's to act on, and once to hold those. A row this
version doesn't know, moved to the Trash, takes a statement of its own.

Three costs do grow, each inside one query:

- The counts above a list are one grouped query over the entries of the kind that the person is shown.
- The parent picker's statement returns a hundred rows at most, and the database goes through the pages the
  person is shown to find them: the first hundred by title, or the ones a search asks for. Nothing of that
  reaches the application but the hundred rows. And a move counts, inside the database, the levels of pages
  under the page being moved: one number comes back, and the work is one look, by the index on the parent, for
  each page under the moved one and each of nine levels.
  Measured on 23 December 2026: a release build, 100,000 draft pages with titles of
  200 characters, all of one account that holds `edit_pages` and nothing else, on a twelve-core machine that was
  doing other work, 0.1.0 with the admin of 0.1.1 against this version.

  | | PostgreSQL, 0.1.0 | PostgreSQL, now | SQLite, 0.1.0 | SQLite, now |
  | --- | --- | --- | --- | --- |
  | One page form | 21 MB, 0.34 s | under 60 kB, 0.07 s | 21 MB, 0.61 s | under 60 kB, 0.29 s |
  | Sixteen forms at once, the slowest | 2.6 s | 0.14 s | 12.6 s | 9.9 s |
  | A visitor's home page meanwhile, at worst | 1.5 s | 0.01 s | 7.7 s | 5.6 s |
  | The process's memory at its peak | 1,395 MB | 41 MB | 1,007 MB | 69 MB |

  And a move, on the same build and the same 100,000 pages, with 50,000 of them child pages of the page that is
  moved under another page (0.1.0 read the tree in the application, so its move is
  not in the table):

  | | PostgreSQL | MySQL | MariaDB | SQLite |
  | --- | --- | --- | --- | --- |
  | The move, with a walk down the tree in place of the count | 0.05 s | 0.07 s | 0.29 s | 14 minutes, every other request answered with an error meanwhile |
  | The move, now | 0.07 s | 0.09 s | 0.07 s | 0.02 s |
  | The look's statement alone, with a line of nine pages above the parent | 0.09 s | 0.03 s | 0.05 s | 0.02 s |
  | The same with 20,000 pages, 10,000 of them under the moved one | 0.02 s | 0.01 s | 0.01 s | 0.004 s |

  On PostgreSQL the count reads the table through once for each level when that many pages are under the moved
  one, and goes by the index for a small family; on the other three it goes by the index on the parent
  throughout. Each is one look for a page and a level, and none multiplies pages by pages. A visitor's page
  asked while such a move ran was answered in 0.01 to 0.02 s on each.

  What a form carries and what the process holds no longer grow with the number of pages, on any database. On
  PostgreSQL the forms no longer keep anyone waiting. Left as it is: on SQLite they still do, at that size. The
  statement goes through the 100,000 pages of that one account to find its hundred, asking of each whether it is
  a row this version knows (see "Rows this version doesn't know"), and sixteen of them at once took as long as
  sixteen one after another and more, with a visitor's page waiting among them. That reading is the list's own:
  the list of pages makes it for its counts and again for its rows, and under the same load cost about twice as
  much (one list 0.82 s; sixteen at once 21 s, and a visitor's page 13 s). A site with a hundred thousand
  entries of one person's belongs on a database server.
- The categories are read whole, their names and what each is under, for the filter above the list of posts, for a
  post's form, and for their own screen, which also reads their descriptions; so are the tags of the site when the
  Tags screen or a suggestion looks for a part of a name, inside the database and with nothing held: Spatie's table has
  no index on names. A tag that is typed on a post is found by its whole name, by an index of this package's own.
  Measured on 26 December 2026 with a release build on the same machine, on a site with 100,000 tags and its database in
  a container (SQLite: a file):

  | | PostgreSQL | MySQL | MariaDB | SQLite |
  | --- | --- | --- | --- | --- |
  | A draft saved with 49 tags nobody has used | 0.05 s | 0.07 s | 0.09 s | 0.02 s |
  | Twelve of those at once, the slowest | 0.2 s | 0.2 s | 0.4 s | 0.6 s |
  | The Tags screen, and a search of it | 0.2 s, 0.2 s | 0.2 s, 0.4 s | 0.2 s, 0.9 s | 0.1 s, 0.2 s |
  | The 45 most used tags, as a visitor's page lists them | 0.07 s | 0.04 s | 0.06 s | 0.1 s |

- Deleting a category reads the posts under it that have no other, and files each with two statements of Spatie's
  in a savepoint, which is two more words with the server: fifty at most in the deletion, during which every other
  change of a category waits for it and no post without one does, and the rest afterwards, fifty in a change.
  Measured as above, while twelve people went on saving posts and somebody asked for the sign-in page: a category that
  was the only one of 20,000 posts, and then one on 20,000 of another 40,000, each of which has another category:

  | | PostgreSQL | MySQL | MariaDB | SQLite |
  | --- | --- | --- | --- | --- |
  | The deletion of the first | 0.02 s | 0.05 s | 0.1 s | 0.03 s |
  | All of its posts under the default category | after 49 s | after 59 s | after 100 s | after 6 s |
  | The deletion of the second | 0.03 s | 0.06 s | 0.1 s | 0.06 s |
  | The slowest save meanwhile | 0.2 s | 0.05 s | 0.2 s | 0.7 s |
  | The slowest sign-in page meanwhile | 0.04 s | 0.04 s | 0.09 s | 0.2 s |
- The list never reads a body. An edit screen and a save read the one entry's.
- A save that changes the words of an entry writes the former ones into its history, so it writes twice what it did
  before there was one. Measured on 26 December 2026 as above, with a text of 500,000 characters that no database can make
  shorter, sixteen windows of one contributor at once for twelve seconds, each sending as fast as it is answered:

  | | PostgreSQL | MySQL | MariaDB | SQLite |
  | --- | --- | --- | --- | --- |
  | Saves of one draft answered, before there was a history | 378 | 377 | 308 | 387 |
  | The same, with 25 versions kept | 295 | 326 | 323 | 380 |
  | A visitor's page meanwhile, at worst, before and now | 0.4 s, 0.6 s | 0.3 s, 0.3 s | 0.4 s, 0.3 s | 0.7 s, 0.5 s |
  | What is typed kept beside one draft, as often | 343 | 284 | 334 | 378 |
  | An editor's save of that draft meanwhile, at worst | 1.0 s | 0.8 s | 0.7 s | 0.8 s |
  | The compare screen of an entry with 10,000 versions, alone | 12 ms | 8 ms | 11 ms | 4 ms |
  | An entry with 2,000 versions of that size, deleted for good | 2.4 s | 0.1 s | 0.1 s | 0.4 s |
  | Twenty entries with 25 versions of 2 MB each, deleted for good | 1.9 s | | 0.1 s | |

  Twenty-five versions of one entry are 50 MB at the very most, and stay that however long somebody goes on saving. The
  room they take on the disk is as small on SQLite (37 MB after a minute and 2,600 saves). On PostgreSQL what is deleted
  takes its room until the server's own vacuum has been, which looks once a minute: after eight minutes and 6,900 saves
  the database had grown to 3.4 GB, and grew more slowly by then; without a history it stood at 0.6 GB after 2,500. That
  room is filled again by what is written later, and only `vacuum full` gives it back to the disk. Whoever may do this
  may as well add 6,900 drafts of that size, which stay. The one row of the table to mind is the deletion there: it is
  one change, which has eight seconds. With `all`, or a number in the thousands, an entry can
  come to have more than can be deleted in that time (some thousands of versions of the largest text); it is then told
  "This took too long", and `delete from content_revisions where entry_id = …`, once or in parts, makes way for it.

Without a theme nothing is cached or kept between requests. With one, [what was drawn is](#a-page-is-drawn-once):

| A page of a site with a theme | Queries | What they are |
| --- | --- | --- |
| Any page that is kept, and the `304` for a browser that has it | 1 | how many changes there have been |
| The same, for somebody who is signed in, where the page has an Edit link | 2 to 5 | that one, their session where it is in the database, who they are and what they may do |
| One that is drawn: the front page, a post, a page | 9, 8, 8 | what its template asks for, here that of the tests, which asks for everything there is. Four of them are of the whole site, its menus among them, and are asked once after each change, whatever page comes first |
| A category, a tag | 10; 12 on SQLite | the same |
| A page of a list that somebody has seen another page of since the last change | 1 less; 2 less on SQLite for a category or a tag | its entries are counted once for all its pages |
| One that is drawn for an editor, with its Edit links | 1 to 4 more | their session, who they are and what they may do. What is known of the whole site isn't asked again |
| The feed, the sitemap, `robots.txt` | 6, 9, 3 | |
| An address where nothing is | 3 to 5 | whether something is there, and whether something was there once |
| A file of the theme | 0 | |

None of these numbers grows with what there is (`the_first_visit_asks_as_many_questions_however_much_there_is`), and
`tests/site_kept.rs` holds each to its number. A theme that prints less asks less.

A change of something that visitors see runs one statement more on a site with a theme, and a change of a draft none
(`a_save_runs_one_statement_more_for_the_site`). A bulk action runs one for all its entries
(`many_entries_at_once_are_one_change`).

Measured on 2 January 2027 with a release build on a twelve-core machine that was doing other work, each server in a container
on it: a site with 20,000 posts, each in one of twelve categories and under two of two hundred tags, and 2,000 entries that
stand under each other. A page is drawn for the first visitor after a change, and those after them are sent what is kept. What
is drawn took this long in the middle of 25 times, and what is kept in the calmest of thirty rounds of 200:

| | SQLite | PostgreSQL 17 | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- | --- | --- |
| A page that is kept | 0.1 ms | 0.5 ms | 0.5 ms | 0.3 ms |
| A post, drawn | 2 ms | 7 ms | 6 ms | 5 ms |
| A page | 1 ms | 5 ms | 5 ms | 4 ms |
| One of the 2,000 that stand under each other | 16 ms | 10 ms | 13 ms | 16 ms |
| The front page | 100 ms | 15 ms | 62 ms | 57 ms |
| Page 1,000 of the posts | 154 ms | 20 ms | 114 ms | 96 ms |
| A category with 1,700 posts | 15 ms | 42 ms | 106 ms | 22 ms |
| A tag with 200 | 7 ms | 75 ms | 8 ms | 7 ms |
| The feed | 2 ms | 5 ms | 5 ms | 4 ms |
| 10,000 addresses of the site map | 420 ms | 110 ms | 380 ms | 320 ms |

A list takes that for the first of its pages that somebody asks for after a change, when its entries are counted. Each other page
of it is drawn without the count. The three servers were measured here while the machine had more to do beside them:

| | SQLite | PostgreSQL 17 | MySQL 8.4 | MariaDB 11.4 |
| --- | --- | --- | --- | --- |
| Page 2 of the posts | 1 ms | 4 ms | 3 ms | 4 ms |
| Page 1,000 of the posts | 45 ms | 14 ms | 38 ms | 38 ms |
| The first page of the category | 2 ms | 5 ms | 4 ms | 10 ms |
| The first page of the tag | 2 ms | 11 ms | 4 ms | 6 ms |

Nearly all the time of a page that is kept is the way to the server and back: a file of the theme, for which nothing is asked,
takes 0.1 ms. What takes long to draw goes through all that is published, for the number of pages below a list and for the site
map. PostgreSQL makes one plan for all categories and tags once a connection has asked for a few of them, and the two take that
long with it; before that it is 20 and 7 ms. The process had 55 to 66 MB in the end.

A change takes the time of its one statement more: 0.2 to 0.4 ms of a save in the admin, which takes 6 to 7 ms on a server, and
0.02 of 0.6 ms on SQLite.

With a `before` callback on Spatie's registrar, or wildcard permissions, the admin asks Spatie about each
capability by itself (see "What a request costs" in its README), once in a request. A list and a form then ask
about the four capabilities for editing, a form also about the library's own where there is a library, and a bulk
action about the three for deleting and one for editing. A
change asks again inside its transaction, of the account as it is then: the same ones, `access_admin`, for a
bulk action the list's capability, and for an add or a save whose body came through on it, `unfiltered_html`.

## What is logged

Adding, saving, trashing, restoring and deleting an entry each leave a line through `tracing`, at `info`, with the
actor's id, the entry's id, the kind and the status or action, and nothing that was typed. The line of a post that
was filed anew also has the keys of the categories and tags it was given (`put`) and lost (`taken`), and the line of an entry
that was given to somebody has whose it was (`author_was`) and whose it is (`author`). Adding, saving
and deleting a category or a tag leave a line each, with its key and its kind, and its slug when it is new: also for
a tag that somebody made by typing it on a post, and for the default category, whose line says `actor=the
application` where it was made for posts that nobody saved. When what was under a deleted category
was given another, one more line says how many categories and posts that were. When deleted pages had
child pages, one more line for each page that took some says which deleted pages they were under, which page they
went to and how many they were. They are counted and not named, since a page may have any number of them: each is
found afterwards under its new parent, with the time of the deletion as its `updated_at`. A restored version is a save, and leaves the save's line. An autosave leaves none, but where it
made a draft: that is an entry that was added. When versions are deleted because `CONTENT_REVISIONS` was lowered, one
line says how many. A change runs to its end and leaves its line whatever becomes of the
request: a client that hangs up while its add, its save or its bulk action is on its way stops neither. A change
that is refused leaves no line (`tests/record.rs`). A bulk action whose time ran out, or of which the database didn't say
whether it was kept, is an error in the log: with who asked for it, what was ticked and what ended it. An application that is told to stop (`SIGTERM`, a deployment's
way) finishes the changes on their way first, whether their clients are still there or not: `tests/concurrency.py`
ends its run by telling the application to stop under a save whose client has left. It waits as long as the
framework's stop does (`SERVER_SHUTDOWN_TIMEOUT`, twenty seconds as it comes); a change that still waits for a row
then is not made, and has changed nothing. (A second signal ends the process at once.) Left as it is: a request that
was still arriving at the signal is answered while its client is there. Should that client leave after all, a page's
save that has to be run again, because somebody moved the page meanwhile, is dropped whole: the framework takes on no
work of its own once it stops.

A menu that is saved or deleted leaves a line with its key and the actor's, how many items it has and how many were left out, and
the places that it is shown at now or is no longer. So do the menus that are chosen for places. What is deleted for good leaves one
line more for each menu that it was taken out of, with the number of items. What somebody typed is in none of them
(`every_change_of_a_menu_leaves_its_line`).

On a site with a theme, what goes wrong while a page is drawn is an error in the log, with the reason and where it is: a mistake in
a template, a part of another package's that failed or took too long (which place, and which function), a signed-in visitor of whom
it can't be read what they may edit, and an answer that couldn't be compressed. The visitor of the first is shown the page for
errors, and the others are sent their page without the part, without the Edit link, and as it is. A visit leaves no line.

Of [a search](#a-search-for-visitors) there is a line when somebody was turned away, once a minute at most, and an error for an entry
whose words `content:search` couldn't write. Neither says what was looked for.

Left as it is: the line is written by the process, after the change is kept. A process that is killed between the
two leaves the change without its line: in a test the process was killed eight times under load, and 14 of 7,244
adds that were kept had no line. And since a change is carried out after its sender has left, a client that sends
many and leaves has them all carried out one after the other: nothing here bounds how many wait (measured: of
3,000 abandoned saves of one entry 406 were carried out, and a visitor's page was never slower than 0.05 s; of
800 saves of 300 kB each, left after 0.6 s, 575 were carried out, and a visitor's page took 1.2 s at worst). A limit
on requests in front of the admin is the application's to set.

## Databases

Everything here runs on SQLite, PostgreSQL, MySQL and MariaDB, and the tests run on all four. The framework asks for
MySQL 8.0.19 and MariaDB 10.6: its `upsert`, which its sessions in the database go through, fails on an earlier one.
MySQL and MariaDB read `Publish` and `publish` as one text. A status and a kind are compared by their own spelling as
well, so a row that something else stored under `Publish` is public on no database and is the draft described under "Statuses", and a
row under a kind of its own is on no screen. On SQLite one writer works at a time, whatever the rows.

### What a change holds

A change of an entry holds the rows of the entries it changes: the entry a form saves, and the ticked entries that are
the person's to act on. When pages are deleted, one more statement gives their child pages a new parent, and holds
each child as it writes it. (On MySQL and MariaDB it is two, however many children there are: their keys are read
first, and each is written by its own. Held by the page they are under, they would keep every new entry waiting,
`a_deletion_that_waits_keeps_no_new_post`.) And a move of a page holds, with its own row and in the same
statement, the line of pages above its new parent: ten rows at most, each fetched by its key (see "Pages"). A page
added under a parent holds nothing.

- **In a nested type that was added, an entry that is added under another holds that one,** together with whoever else does the same,
  so that none is left under one that is deleted in that moment (`a_chapter_deleted_while_others_go_under_it`). It is judged with
  nothing held first, as a move is. And a deletion holds, with the entries it deletes and in the same statement, the ones above them
  that take what stood there (`a_chapter_and_the_one_above_it_deleted_at_once`). Where one of them stands somewhere else by then, it
  looks again (`a_chapter_deleted_while_a_program_changes_what_is_above_it`). Then it holds those that go up, in the order of their
  keys, since each gets a name that is free one level up. Where somebody else takes that name in the same moment, the deletion begins
  again and finds the next one (`a_name_taken_as_it_is_handed_up`). Two moves at once make no loop here either
  (`chapters_moved_under_each_other`), and an entry that is published while the one above it moves is found where that one is then
  (`a_chapter_published_while_the_one_above_it_changes`). Left as with pages: one that is added in the very moment of a move higher
  up can stand eleven deep. It isn't on the site then, and its form says so.
- **Categories and tags are held after the entry, in Spatie's `tags` table, in the order of their keys.** A save that
  changes a post's categories holds those it had and those it gets, and one that changes its tags those it is given
  and loses, with others who file posts (`for share`): posts filed under one category don't wait for each other. A
  save that leaves both alone holds none. Every change of the Categories screen holds the one row of `content_state` for
  itself, and then the rows it changes: so changes of the tree are made one after another, on every copy of the
  application, and none makes a loop or an eleventh level that another couldn't see
  (`categories_moved_under_each_other`). "+ Add Category" on a post's form is one of them: two clicks at once make one
  category (`a_category_added_from_a_posts_form_eight_times_at_once`). No post waits for that row, and a deletion
  holds the default category only when it puts posts under it, and then with others who file posts
  (`a_post_is_saved_while_a_category_is_deleted_slowly`). A change of a tag holds that tag. A category that is deleted
  while a post is put under it is deleted first, and the save is refused, or after, and its deletion files the post
  (`a_category_deleted_while_posts_are_put_under_it`).
- **An entry that is given to somebody holds their account first,** and then the entry, so that nobody is given anything while
  they are deleted. Where something else has the account the save lets go and begins again, for three seconds, and then says so
  (`an_account_that_stays_held_is_said`). A save that leaves the author alone holds no account.
- **Menus are held behind all of these, and the places that show them last,** each in the order of its key. Whoever saves a menu
  first holds what its items lead to, together with others who do (`for share`). So nothing of it is deleted for good in that
  moment: it goes before, and is left out, or after, and the deletion takes it out of the menu
  (`what_is_deleted_as_a_menu_is_saved_is_not_in_it`). A deletion holds what it deletes and then the menus that have some of it. So
  people who save menus, choose places and delete at once wait for each other, and nobody is ended
  (`every_change_holds_places_and_menus_in_one_order`, and `menus_saved_chosen_and_deleted_at_once` of `tests/concurrency.py`).
  Whoever saves one menu keeps nobody waiting who saves another (`a_change_holds_the_rows_it_names_and_no_others`). One thing is
  left: on MySQL and MariaDB a deletion of something in a menu keeps waiting whoever adds items to the menu that was made before
  that one, until the deletion is through.
- **On a site with a theme a change of something public adds one to a number,** by which every copy of the site knows that its
  pages are old. It takes one of sixty-four rows that nobody holds at that moment, so no change waits there for another
  (`a_change_that_is_kept_late_is_missed_by_no_page`). Only the sixty-fifth at once does.
- **Two changes that make the same tag** meet at the index on its slug: one makes it, and the other is run again and
  finds it (`one_new_tag_typed_on_many_posts_at_once`: twelve posts at once with the same three new tags).
- **Nobody holds a row by ticking it.** A bulk action and a save first read with nothing held, by what the person
  held when the request arrived, and hold only rows that are theirs to act on. The rule is then asked again, of the
  held row and of what the person holds now. Measured on PostgreSQL (debug build), while a contributor ticks two
  hundred of an editor's hidden drafts, twenty requests at a time: the editor's actions wait 0.06 s at most, and a
  visitor's page 0.02 s. With every ticked row held first it was 5.1 s and 3.0 s.
  `a_row_is_held_only_once_it_is_the_persons_and_rows_are_held_in_key_order` reads it from
  the statements sent, and `tests/concurrency.py` has another session hold a hidden row while a contributor ticks
  it, and then ticks forty posts of their own: the answers come back while it is still held.
- **What somebody types holds nothing of the entry.** An autosave writes one row that is its person's alone, and holds the
  person's own row in the users' table while it does: somebody who is deleted in that moment leaves nothing. So no save
  waits for what others type, and no autosave for a save, but for the first one beside an entry, which the database's
  foreign key makes wait for a change of that entry that is on its way. The person's row is held by one autosave at a
  time (`what_somebody_types_keeps_nobody_waiting`: sixteen windows of one person send as fast as they can beside an
  editor's saves of the entry and changes of the person's account).
- **The history of an entry holds what its save holds.** The version is written by the save itself, under the entry's
  row. What is beyond `CONTENT_REVISIONS` is deleted afterwards by one piece of work for each running copy, which looks
  the rows up with nothing held and deletes them by their keys, fifty at a time: no save waits for it
  (`saves_of_one_entry_at_once_leave_every_version`, `two_windows_and_a_save_at_once`,
  `a_deletion_of_old_versions_that_goes_on_stops_no_save`). It waits eight seconds for whoever
  holds one of them, and is there for the other entries then (`a_version_that_something_holds_keeps_no_others`).
- **Rows are held in the order of their keys, on every database**, so two bulk actions, two moves, or one of
  each over the same entries never each wait for a row the other has. (A deletion of pages is the exception,
  two points down.) PostgreSQL holds rows in the order a read returns them. MySQL and MariaDB hold
  every row a statement passes on its way, a write's as well as a read's, and choose that way themselves: there the
  read that holds rows and every write of rows named by their keys is told to go by the key, and then passes the
  rows it names and no others. MySQL doesn't take that telling for a deletion: where it named many rows of a small table,
  it held the whole table and its end, so that eight people who each deleted 25 other posts of the same 200 ended up to
  three of each other's transactions, and no post was added until a deletion was through. A deletion is given its keys as
  a table now and looks each up, and none is ended (`a_change_of_many_holds_those_and_no_others`, and the first round of
  `tests/concurrency.py`). Without the order and the telling, bulk actions over the same posts ended each other: with eight
  people each ticking a hundred of two hundred posts fifteen times (debug build), the server ended 78
  transactions on PostgreSQL with the order left out, and 48 on MySQL and 137 on MariaDB with the order asked
  for and the writes left to choose their way, and answered 12, 5 and 22 of 120 actions with an error. With
  both, none on any of the three. That load is a round of `tests/concurrency.py`, which reads the server's own
  count of deadlocks, and `a_row_is_held_only_once_it_is_the_persons_and_rows_are_held_in_key_order` reads the
  order and the way from the statements sent, on each database.
- **One statement names its rows by what they are, and not by their keys:** the one that gives a deleted page's child
  pages to its parent. A page may have more children than a statement takes values (32,766 on SQLite, 65,535 on the
  three servers), and while that statement named each child, whoever may add pages could make a page of someone else's
  impossible to delete. Now it names the page they are under. On PostgreSQL it asks for them in the order of their
  keys. On MySQL and MariaDB the keys are read first, and given to it as one value that it looks each page up from
  (see above). What it can't do is hold the children before the page above them is held. So a deletion and another
  change over those children can each hold a row the other asks for next, and the database then ends one of the two,
  which is run again (the next point). **This is the one place left where the rows of entries are held in two orders, and a deletion
  can lose by it.** Measured on a release build, 23 December 2026: a page in the Trash with two hundred child pages,
  whose keys are smaller than its own, deleted for good in the same moment as four people move 24 of those children
  (half under another child, whose line holds the page being deleted) and two save 12 more, ten times on each server.
  On PostgreSQL the server ended 64 transactions, and 6 of the 10 deletions and 4 of the 240 moves were told "Other
  changes to the same entries were in the way, and this one was not made"; on MariaDB 32, and 1 of the 10 deletions;
  on MySQL 35, and every deletion and move was made. Nobody was answered with an error page, a deletion that was not
  made left the page and every child as they were, and one that was made left every child under the deleted page's
  parent. Who can cause it: whoever may move a page that is under the one being deleted, and keeps moving it under
  another of its children. What it costs the other: the deletion is not made, says so, and is made when it is sent
  again without the moves beside it. With only bulk actions and saves beside the deletion
  (`a_page_deleted_while_its_child_pages_are_changed` of `tests/concurrency.py`, forty rounds a server on a debug
  build) the server ended 42, 35 and 38 transactions, each was run again, and all 1,000 requests on each server were
  made. Closing it means reading a deleted page's children before anything is held and holding them with the page in
  the order of their keys, a statement more for every deletion of pages and a page's every child in the application's
  memory: not done in this version.
- **A move holds its own page and the line above its new parent in one statement, in the order of the keys,**
  as a bulk action holds its rows and through the same function. The line is read before, with nothing held,
  and only a line whose parent is the person's to choose is held at all (see "Pages"). Two moves that cross
  wait for each other, and neither is ended.
- **A change the database ends is run again**, up to five times, from the start, reading again everything that
  decides it, by the admin's `Access::tried_within`. All tries have the change's eight seconds together, so whoever saves waits
  for no longer than that. That is a second line: bulk actions and moves over the same entries, in the order of their keys,
  never need it. Three things do. One is what a unique index does on MySQL and MariaDB when several changes
  publish under one slug in the same moment and one of them is taken back. Another is a deletion of pages
  while their child pages are being changed, as said above. The third is an address that an entry had before, on MySQL and
  MariaDB again: that entry is deleted for good in the moment in which the one that has the address now gets another. The
  deletion finds the old address by its entry and the save by its path, which are two indexes of one row there, and each can
  hold what the other asks for next. Of 600 such moments the server ended one of the two 9 times on MySQL and 5 times on
  MariaDB, and both changes were made each time (`an_old_address_changes_hands` of `tests/concurrency.py`).
  A change the database goes on ending has changed nothing, and is no error of the site's: the form comes back with
  what was typed, the list stays as it stands with what is ticked, and the person is told "Other changes to the same
  entries were in the way, and this one was not made. Nothing was changed: send it again." Until 0.1.1 that was an error
  page. To a program that asks for a bulk action as JSON the answer is a `409`, or a `504` where time ran out, with these
  words as its `message` and `nothing_changed`. These are the ways
  each server ends a change that waits or collides, read from the server's own error, and what becomes of each:

  | Server | Its refusal | Run again? | Then told |
  | --- | --- | --- | --- |
  | PostgreSQL | a deadlock (`40P01`), a serialization failure (`40001`) | up to five tries | "in the way" |
  | PostgreSQL | a lock it gave up waiting for (`55P03`, only where `lock_timeout` is set) | no | "in the way" |
  | PostgreSQL | a statement out of time or cancelled (`57014`: `statement_timeout`, an operator's cancel) | no | "in the way" |
  | MySQL, MariaDB | a deadlock (1213), a row changed under the read (1020) | up to five tries | "in the way" |
  | MySQL, MariaDB | a lock wait given up (1205, `innodb_lock_wait_timeout`, where it is shorter than eight seconds) | no | "in the way" |
  | MySQL | a statement out of time (3024, `max_execution_time`) | no | "in the way" |
  | MariaDB | a statement out of time (1969, `max_statement_time`) | no | "in the way" |
  | SQLite | another change was writing before this one had begun (5) | it goes on waiting | "in the way" |
  | SQLite | another change overtook what this one had read (517), a connection that shares its cache writes (6) | up to five tries | "in the way" |
  | SQLite | busy once the change had begun (5) | no | "in the way" |

  The ones that are not run again have spent the wait an operator allowed, once. The refusal is found inside another error
  too, such as that of a package which has its rows written by a library. A connection the server
  closed (PostgreSQL's `idle_in_transaction_session_timeout`, a killed session, a server going down) is not
  in the table: it is an error, and the change was not made. One that breaks in the moment the change is to be kept is
  another matter. Where the admin can't find out from the database whether it was, the person is told "The database did
  not say whether this was made. Look how it stands now before you send it again.", and the change's line in the log
  says that it isn't known (`what_the_database_does_not_answer_is_told_and_gone_on_with`).
  `a_change_the_database_ends_is_run_again_up_to_five_times`
  provokes them: SQLite's own refusal handed to a save, an add and a bulk action once and up to six
  times; on PostgreSQL a statement that really runs past `statement_timeout` and a second session that really
  holds a lock past `lock_timeout`; on MySQL and MariaDB a statement that really runs past the session's
  time limit. Each is told the words above, at each of the three doors, and none is an error page. The
  deadlocks of the three servers are made for real by `tests/concurrency.py`
  (`a_change_the_database_ends_is_tried_again`, and the deletion above). A lock wait given up (1205) is in no
  test, since the limit is the server's or the session's own and the tests can't set it for the site's
  connections. It was provoked by hand, on 25 December 2026: against a site whose connections wait two
  seconds, a bulk action that came to a post another session held was answered after 2.0 s, with the words
  above and nothing changed, on MySQL and on MariaDB.
- **A change has eight seconds**, the wait for what others hold included, whatever runs in it: a listener of the
  application's on an entry or a tag (`Created<Entry>`, `Deleted<Tag>`) that listens at dispatch
  (`listen_at_dispatch`) runs inside the change, and holds what the change holds. One that never ended held it until
  the process was restarted, on SQLite the only writer there is, so that nobody could sign in. At the limit nothing of
  the change is kept, it is ended at the database server too, and the person is told "This took too long and was given
  up. Nothing was changed: send it again." (`a_change_the_application_never_ends_is_given_up`). The admin's
  `Access::made_within` does it, for two statements more in each change on PostgreSQL and four on MySQL and MariaDB,
  none on SQLite and none on any page. It also has one person's changes go three at a time (fewer with less than eight
  database connections), and everybody's together leave three to the pages and to the admin's own changes and searches, or
  one with five or fewer. What any other
  listener does, after the commit, can't take a change back: when it fails, or takes more than five seconds, the
  change is answered as made. While it keeps a database connection, the pages have one fewer: behind as many saves at
  once as the pool has connections it keeps the whole site waiting until it is through. The admin's README says how
  long, beside `DB_MAX_CONNECTIONS`, and what to do instead. What takes long after a save belongs in a queued
  listener.
- **What a long transaction of the application's own holds is waited for**, by whoever saves that entry, or files a
  post under that category or tag: for the eight seconds, and then they are told that nothing was changed. Nobody else
  waits for it (`whoever_needs_a_held_post_waits_alone`), and no page does: one person's changes go three at a time, and
  everybody's together leave three connections to the pages and to the admin's own changes and searches (the admin's README
  has the numbers for a small pool, beside `access.made_within`). Where those that wait are as many as there are turns for
  changes, everybody's next save waits too, until its turn comes behind theirs. With ten connections those are seven, which
  takes three people. Measured so, with a transaction that held one category and twelve posts of four people's filed under
  it at the same moment: every page was there at once, seven of them were told after eight seconds and five after sixteen.
  And with people who kept three such posts each on their way for as long as it was held: a post of somebody else's under no
  category took 7.7 seconds beside three of them, 15.7 beside six and 26 to 27 beside twelve. One that has waited for 28 is
  told that nothing was changed. So an import that changes many entries, categories or tags commits after a few of them,
  and does nothing slow in between.

Left as it is, and each a page that is read as a top page from then on, as every page whose parent isn't
there is (see "Pages"):

- **A page added under a page that is deleted in the same moment keeps that parent.** An add holds nothing. A
  move holds its new parent's row, and is refused instead.
- **Two deletions at once, of a page and of the page above it, can leave the first page's child pages naming
  the deleted parent, on PostgreSQL.** Each deletion gives the children it finds to the page above; the
  second one's statement had read its rows before the first one's children arrived. Run on 23 December 2026,
  twenty rounds a server with thirty child pages: 19 of 20 on PostgreSQL, none on MySQL or MariaDB, where the
  children stood under the page above both. Closing it means a deletion also holds the pages its children go
  to, in the same statement and order as the pages it deletes: rows that are not the deleting person's own,
  which this version holds for nobody.
- **MySQL and MariaDB set to `SERIALIZABLE`** are outside what was run, as PostgreSQL's two higher levels are:
  every plain read holds its rows there, and what is said here about who waits for whom is said of each
  server's default.

## Deleting users

Whoever deletes a user on the Users screen is told how much they wrote ("12 posts, 1 post in the Trash, 3 pages", and the
entries of each other type by its name) and can give it to somebody else there. That is all of it: drafts, what is scheduled,
the Trash, and rows this version doesn't know. Nothing else of an entry changes with it, its "last modified" neither. What the
deleted user added in the very moment of the deletion can be missing from it, and stays as below.

Otherwise, and wherever else a user is deleted, an entry keeps its author's key: it stays, with a dash for the author, and is
still an editor's to open and to give to somebody. So do the versions they wrote, with a dash for the name, whoever has the
entry, and the words they added it with, which nobody has saved since
(`the_words_it_was_added_with_stay_whose_they_were`). What they typed and didn't save goes with them, in the
same transaction: the package listens for `Deleted` of the application's user model. On MySQL and MariaDB words that were
kept after that transaction first read something go right after it. Nobody else's words wait for it, however long it takes
(`a_user_deleted_in_a_long_transaction_stops_nobody`). A user who is deleted without that
event (raw SQL, a `delete` on a query) leaves what they typed, which nobody can open: `delete from content_autosaves
where user_id = …` takes it away.

If the application's keys can come round again (an import, a table
that was emptied and refilled), a new user with an old key would be the author of the old user's entries, would be
named on the versions they wrote, and would be offered what they typed where that is left: delete those entries or give them to
somebody when you delete a user.

## Not in this version

Categories and tags of pages and of types that were added; a type that somebody makes up in the admin; quick edit; the most used
categories; choosing which category is the default; merging tags; names in more than one language; a featured image for many
entries at once; a version's categories, tags, image or status; comparing two versions as they look; a copy of what is typed in
the browser for when there is no connection; "somebody else is editing this"; comments; custom fields that a user makes up (a
package's are above); languages; another author for many entries at once; private and password-protected posts; a "Mine" view; a
preview of categories, tags or an image that aren't saved yet; sticky posts. Of [menus](#menus): new pages that add themselves to
one, and the CSS classes, the link relation and the description of an item. Of a site with a theme: comments, widgets, shortcodes,
the bar at the top for whoever is signed in, and another theme by a click.

## Developing

The crate asks Laravel for its backend-neutral `database` feature, which doesn't compile until some crate in the
build picks a driver. An application always does. Here the tests and `site/` pick all of them, so build with
`--all-targets` or `--workspace`.

The admin is a path dependency: clone its repository beside this folder, as `laravel-admin-rust`.
On GitHub `.github/workflows/ci.yml` runs on every push and every pull request, each part of `./test-all.sh` in a job of
its own. It takes the admin's branch of the same name where there is one, and its `main` where there is none. So a change
that needs both goes to a branch of one name in both, the admin's first. Every job of a run builds against one commit of
the admin, which the first job prints. The jobs are given no secret, and in a private copy of the repository none runs.

`./test-all.sh` runs everything CI runs: a check of its own start script and of the look it takes at its site's
port, `cargo fmt`, `cargo clippy`, the Rust
tests on SQLite, PostgreSQL, MySQL and MariaDB, and a check of requests sent at the same moment
(`tests/concurrency.py`) against the small application in `site/` on each of the three servers, and the browser tests
in `e2e/`, in Chromium, Firefox and WebKit. What a migration and a
change ask of their server, the history of an entry and the look-ups of nested types included, is run on PostgreSQL 11 as
well, and all of the Rust tests on MySQL 8.0.19 and MariaDB 10.6: the oldest versions the package was run on. If a server ends
in the middle of them, the script says so as its reason, with the server's last words. The package and that application are
checked with the oldest Rust that `Cargo.toml` promises (`tests/oldest-rust.sh`), which rustup installs beside the newest: without it the script
stops and says how. The servers are containers from
`tests/databases.yml`: the Compose project `content-tests`, on ports 54771, 54772 (PostgreSQL 11), 33771, 33772, 33773
(MariaDB 10.6) and 33774 (MySQL 8.0.19) of this machine. The image of MySQL 8.0.19 is for `amd64` alone; on another
processor Docker has to translate it. No variable names another project or port.

Twenty-four of the checks this README names are rounds of that script and no Rust test, so `cargo test` doesn't find
them and only the whole script runs them: `a_change_the_database_ends_is_tried_again`,
`a_line_that_changes_while_it_is_waited_for_is_not_taken`,
`a_move_waits_for_the_line_above_its_parent_and_an_add_for_nothing`,
`a_category_added_from_a_posts_form_eight_times_at_once`, `a_category_deleted_while_posts_are_put_under_it`,
`categories_moved_under_each_other`, `one_new_tag_typed_on_many_posts_at_once`, `a_page_deleted_while_its_child_pages_are_changed`,
`a_parent_that_is_refused_holds_nothing`, `allowed_adds_beside_an_editors_moves`,
`moves_beside_an_editors_bulk_actions`, `pages_moved_under_each_other`,
`saves_of_one_entry_at_once_leave_every_version`, `two_windows_and_a_save_at_once`,
`what_somebody_types_keeps_nobody_waiting`, `a_post_is_saved_while_a_category_is_deleted_slowly`,
`a_chapter_deleted_while_others_go_under_it`, `a_chapter_and_the_one_above_it_deleted_at_once`,
`a_chapter_deleted_while_a_program_changes_what_is_above_it`, `a_name_taken_as_it_is_handed_up`,
`a_chapter_published_while_the_one_above_it_changes`, `chapters_moved_under_each_other`, `menus_saved_chosen_and_deleted_at_once`
and `types_at_one_address_at_once`.

`./test-all.sh --quick` is the part of it that needs no Docker, a few minutes long: format, lint, the Rust tests on
SQLite, a reading of what the crate would publish, and where an item of a menu can be moved to, which Node looks at in three
thousand menus (`tests/menus.mjs`). It leaves out one test, which waits for real minutes
(`a_server_that_nobody_visits_asks_nothing_and_a_visited_one_once_a_minute`). Run it before a push, and the whole script before a release.

`./test-all.sh --part rust`, `--part races` and `--part browsers` are the whole in three parts, for a machine that gives
a run only so long: `races` is the check of requests at once, `browsers` the browser tests, and `rust` is the rest. The
first two need servers of their own, and the third none. They are the whole only when all three have passed on one
commit. `tests/parts.sh` checks that every step is in one of them.

The script never starts, stops or removes a container. It asks for all of them running and healthy, and otherwise
prints how to start them and stops:

```sh
docker compose -p content-tests -f tests/databases.yml up -d --wait      # before
./test-all.sh
docker compose -p content-tests -f tests/databases.yml down --volumes    # when you are done
```

Those servers take no password. Their ports are published on this machine's own address, 127.0.0.1, so nothing
on the network reaches them. Another container on the same Docker engine does: while the tests ran, the
PostgreSQL server was reached from a container at `host.docker.internal:54771`, as a superuser. Keep nothing in
them that a container you run shouldn't read, and remove them when the tests are done.

Before the script asks anything of the site it started, it looks at who listens on the site's port, and stops
unless that is the one process it started: the site builds, migrates and seeds before it listens, and a
stand-in on the port in those seconds would be taken for the site. `tests/listener.sh` holds that
look to a stand-in on the port and to one beside the site on the machine's other address. The check of requests
at once is given no head start by the clock either: the session that holds a row says when it holds it, and what
shows that a request waited is that its answer came after the row was let go.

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
reports it built. `./e2e/serve.sh themed` starts the same site with a theme in front, with posts, pages and a handbook to read, at
http://127.0.0.1:8775 and on a database of its own, `themed_e2e`.

The browser tests start the same site on SQLite, on the same port, and need Node 22 or later:

```sh
npm ci
npx playwright install chromium firefox webkit
E2E_ENGINES=all npx playwright test
```

The screens are the admin's own pages, and its browser tests cover what those do. Here is what this package adds to
them.

## License

GNU General Public License, version 2 or (at your option) any later version; see [LICENSE](LICENSE) and
[NOTICE](NOTICE). Copyright 2026 OTW SRL.

This package is built with OTW Admin, which is under that licence because the editor it ships for formatted
text, TinyMCE, is; so this package is too. Two things follow for an application, as the admin's README says.
Built with these crates and handed to someone else, the application's program is under the GPL too; running it on
your own servers hands it to nobody. And some crates the framework itself is built with are under the Apache
License 2.0 alone, which goes with version 3 of the GPL and not with version 2, so such a program is distributed
under version 3 or later.
