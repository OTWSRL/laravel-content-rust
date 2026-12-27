//! The tables categories and tags are kept in: made where they are missing, left alone where the
//! application has them, and refused in words where another table has their name.

mod common;

/// The migration itself, as the crate ships it: the tests run its function.
#[path = "../database/migrations/2026_12_25_000000_create_content_terms.rs"]
mod terms;

use std::sync::{Arc, Mutex};

use common::server::with_any_database;
use common::*;
use laravel::db::schema::Blueprint;
use laravel::db::{self, AssertSqlSafe, Transaction, col, values};
use laravel::testing::prelude::*;
// The migration calls it by this crate's name, as it does in the package.
use otwdesign_admin::begin_again;
use serde_json::json;
use spatie_tags::Tags;

/// Runs `before`, and then the migration, in one transaction on a database that has none of its
/// tables, and returns the migration's own answer.
///
/// MySQL and MariaDB end a test's transaction at the first statement that changes a table, and the
/// framework then finds its savepoint gone (see `converted` in `tests/charset.rs`). The
/// migration's answer is kept apart from that and is what is asked.
async fn migrated(before: impl AsyncFn(&mut Transaction<'_>) -> laravel::Result<()>) -> laravel::Result<()> {
    let answer = Arc::new(Mutex::new(None));
    let kept = Arc::clone(&answer);
    let _ = db::transaction(async move |tx| {
        for table in ["content_state", "content_terms", "taggables", "tags"] {
            tx.schema().drop_if_exists(table).await?;
        }
        before(tx).await?;
        *kept.lock().unwrap() = Some(terms::migrate(tx).await);
        Ok(())
    })
    .await;
    answer.lock().unwrap().take().expect("the migration was run")
}

/// The two tests of this file don't run beside each other: one of them changes the format of the rows for the whole server.
static SERVER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn has(table: &str) -> laravel::Result<bool> {
    db::connection(&driver())?.schema().has_table(table).await
}

/// What `sql` answers, a text for each row, on MySQL and MariaDB.
async fn said(sql: &'static str) -> laravel::Result<Vec<String>> {
    let rows = db::connection(&driver())?.query(sql).select().await?;

    rows.iter().map(|row| row.try_get("said")).collect()
}

/// One test for the whole file: on MySQL and MariaDB a statement that changes a table is kept
/// whatever becomes of the test's transaction, so what follows starts from what came before.
#[laravel::test(app = create)]
async fn the_tables_are_made_or_found_or_refused_in_words(_app: Application) -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    // The application has none of them: all three are made.
    migrated(async |_| Ok(())).await?;
    for table in ["tags", "taggables", "content_terms", "content_state"] {
        assert!(has(table).await?, "{table}");
    }
    if ["mysql", "mariadb"].contains(&driver().as_str()) {
        the_indexes_fit_a_server_that_makes_compact_rows().await?;
        // Any character in a description, whatever the database was made with, and indexes
        // that fit every row format.
        let sets = said(
            "select concat(column_name, ' ', character_set_name) as said from information_schema.columns \
             where table_schema = database() and table_name = 'content_terms' and character_set_name is not null \
             order by column_name",
        )
        .await?;
        assert_eq!(
            sets,
            [
                "default_of ascii",
                "description utf8mb4",
                "kind ascii",
                "name_key ascii",
                "slug ascii"
            ]
        );
    }

    // The application uses Spatie's package already: its tags stay, and nothing about its two
    // tables changes.
    migrated(async |tx| {
        spatie_tags::migrate(tx).await?;
        Tags::new("en")?.create(json!({ "en": "Kept" }), Some("colour")).await?;
        Ok(())
    })
    .await?;
    term("colour", "Kept").await?;
    assert!(has("content_terms").await?);

    // A table of the application's own under one of the two names: nothing is made beside it.
    let refused = migrated(async |tx| {
        tx.schema()
            .create("tags", |table| {
                table.id();
                table.string("label");
            })
            .await
    })
    .await
    .expect_err("the application's own table is in the way")
    .to_string();
    assert!(
        refused.starts_with(
            "Categories and tags are kept in the tables `tags` and `taggables` of the spatie-laravel-tags package. This \
             database has a table of one of those names that is not that package's, or only one of the two. (Where the \
             application uses that package with another name for `taggables`, set TAGS_TABLE to it. `tags` has no other \
             name.) This migration makes tables that are there already (tags)"
        ),
        "{refused}"
    );
    assert!(!has("taggables").await? && !has("content_terms").await?);
    // With a name of its own it is in nobody's way.
    migrated(async |tx| {
        tx.schema()
            .create("own_tags", |table| {
                table.id();
                table.string("label");
            })
            .await
    })
    .await?;
    assert!(has("taggables").await? && has("content_terms").await?);

    // Only one of the two, though it is Spatie's.
    let refused = migrated(async |tx| {
        spatie_tags::migrate(tx).await?;
        tx.schema().drop("taggables").await
    })
    .await;
    assert!(refused.is_err());
    // What a run of `migrate` that was cut short leaves on MySQL and MariaDB, which keep each table as it is made. One
    // of this package's own can't be told from the application's: it is left, and it is said what to do, which does.
    let refused = migrated(async |tx| {
        spatie_tags::migrate(tx).await?;
        tx.query("create table content_terms (tag_id bigint primary key)")
            .statement()
            .await
            .map(drop)
    })
    .await
    .expect_err("one of the package's own")
    .to_string();
    assert!(
        refused.starts_with("This migration makes tables that are there already (content_terms)"),
        "{refused}"
    );
    let says_what = refused.contains("drop them, in this order: `content_terms`. Then run `migrate` again");
    assert_eq!(
        says_what,
        ["mysql", "mariadb"].contains(&driver().as_str()),
        "{refused}"
    );
    the_table_of_the_state_is_nobody_elses().await?;
    what_spatie_didnt_come_to_is_made().await?;
    // Between Spatie's two it can't be told from an application's own, and it is said what to do.
    let refused = migrated(async |tx| {
        spatie_tags::migrate(tx).await?;
        tx.schema().drop("taggables").await
    })
    .await
    .expect_err("one of the two")
    .to_string();
    assert_eq!(
        refused.contains("drop them, in this order: `tags`. Then run `migrate` again"),
        ["mysql", "mariadb"].contains(&driver().as_str()),
        "{refused}"
    );
    // One with rows was made by something else, and is left.
    let refused = migrated(async |tx| {
        tx.query("create table content_terms (tag_id bigint primary key)")
            .statement()
            .await?;
        tx.query("insert into content_terms (tag_id) values (7)")
            .insert()
            .await
            .map(drop)
    })
    .await
    .expect_err("somebody's rows")
    .to_string();
    assert!(
        refused.contains(
            "If the application has a table, a view or a sequence of that name for itself, give it another name"
        ),
        "{refused}"
    );
    migrated(async |_| Ok(())).await?;

    // Both names taken by tables that are not Spatie's.
    let refused = migrated(async |tx| {
        tx.schema()
            .create("tags", |table| {
                table.id();
                table.json("name");
                table.json("slug");
                table.string("type");
                table.integer("order_column");
            })
            .await?;
        tx.schema()
            .create("taggables", |table| {
                table.id();
                table.string("photo");
            })
            .await
    })
    .await;
    assert!(refused.is_err());

    Ok(())
}

/// A table that has the name of the one with one row is another's, whatever is in it, and nothing is made beside it. Where a
/// run could be cut short it may be what that left, with the one before it, and it is said what to do then.
async fn the_table_of_the_state_is_nobody_elses() -> laravel::Result<()> {
    for has_a_row in [false, true] {
        let refused = migrated(async |tx| {
            for table in ["content_terms", "content_state"] {
                tx.query(AssertSqlSafe(format!(
                    "create table {table} (id bigint primary key, unfiled_at varchar(20))"
                )))
                .statement()
                .await?;
            }
            if has_a_row {
                tx.query("insert into content_state (id, unfiled_at) values (1, 'theirs')")
                    .insert()
                    .await?;
            }
            Ok(())
        })
        .await
        .expect_err("a table of that name")
        .to_string();
        assert!(refused.contains("(content_terms, content_state)"), "{refused}");
        let may_drop = refused.contains("drop them, in this order: `content_state`, `content_terms`.");
        let is_kept = ["mysql", "mariadb"].contains(&driver().as_str());
        assert_eq!(may_drop, is_kept && !has_a_row, "{refused}");
    }
    migrated(async |_| Ok(())).await?;
    let row = db::table("content_state").filter(col("unfiled_at").is_null());
    assert_eq!(row.count().await?, 1);

    Ok(())
}

/// Spatie's package makes its second table and then two indexes. A run that was cut short in between leaves the table
/// without them, and so does one that was made by hand.
async fn what_spatie_didnt_come_to_is_made() -> laravel::Result<()> {
    let bare = async |tx: &mut Transaction<'_>| {
        let key = match driver().as_str() {
            "sqlite" => "id integer primary key autoincrement",
            "postgres" => "id bigserial primary key",
            _ => "id bigint unsigned primary key auto_increment",
        };
        let json = if driver() == "postgres" { "jsonb" } else { "json" };
        let number = if ["mysql", "mariadb"].contains(&driver().as_str()) {
            "bigint unsigned"
        } else {
            "bigint"
        };
        for sql in [
            format!("create table tags ({key}, name {json}, slug {json}, type varchar(100), order_column integer)"),
            format!("create table taggables (tag_id {number}, taggable_type varchar(100), taggable_id {number})"),
        ] {
            tx.query(AssertSqlSafe(sql)).statement().await?;
        }
        Ok::<_, laravel::Error>(())
    };
    let indexes = async || -> laravel::Result<Vec<(Vec<String>, bool)>> {
        let indexes = db::connection(&driver())?.schema().indexes("taggables").await?;
        let mut indexes: Vec<_> = indexes.into_iter().map(|index| (index.columns, index.unique)).collect();
        indexes.sort();
        Ok(indexes)
    };
    let both = || {
        let named = |columns: &[&str]| columns.iter().map(|column| (*column).to_owned()).collect::<Vec<_>>();
        vec![
            (named(&["tag_id", "taggable_id", "taggable_type"]), true),
            (named(&["taggable_type", "taggable_id"]), false),
        ]
    };
    migrated(async |tx| bare(tx).await).await?;
    assert_eq!(indexes().await?, both());
    // As Spatie's package makes them, nothing is added, and neither to the application's own in another order.
    migrated(async |tx| spatie_tags::migrate(tx).await).await?;
    assert_eq!(indexes().await?, both());
    migrated(async |tx| {
        bare(tx).await?;
        for sql in [
            "create unique index theirs on taggables (taggable_id, taggable_type, tag_id)",
            "create index also_theirs on taggables (taggable_type, taggable_id, tag_id)",
        ] {
            tx.query(sql).statement().await?;
        }
        Ok(())
    })
    .await?;
    assert_eq!(indexes().await?.len(), 2);
    // A tag that is on one record twice can't be told from a mistake: it is said, and nothing is deleted.
    let refused = migrated(async |tx| {
        bare(tx).await?;
        tx.query("insert into taggables (tag_id, taggable_type, taggable_id) values (1, 'photo', 1), (1, 'photo', 1)")
            .insert()
            .await
            .map(drop)
    })
    .await
    .expect_err("the unique index can't be made")
    .to_string();
    assert!(
        refused.contains("Delete the rows that are there twice and run `migrate` again"),
        "{refused}"
    );

    Ok(())
}

/// A server whose rows are in the older format takes no index of more than 767 bytes. The format
/// is the whole server's: see [`SERVER`].
async fn the_indexes_fit_a_server_that_makes_compact_rows() -> laravel::Result<()> {
    let before = said("select @@global.innodb_default_row_format as said").await?;
    let formatted = async |format: &str| {
        db::connection(&driver())?
            .query(AssertSqlSafe(format!(
                "set global innodb_default_row_format = '{format}'"
            )))
            .statement()
            .await
    };
    formatted("compact").await?;
    let made = migrated(async |tx| {
        // Spatie's tables are the application's own matter: they are there already.
        tx.query("create table tags (id bigint unsigned primary key auto_increment, name json, slug json, `type` varchar(100), order_column int) row_format=dynamic").statement().await?;
        tx.query("create table taggables (tag_id bigint unsigned, taggable_type varchar(100), taggable_id bigint unsigned) row_format=dynamic").statement().await?;
        Ok(())
    })
    .await;
    formatted(&before[0]).await?;
    made?;

    Ok(())
}

/// Gives `tables` other names and their indexes, as `says` names them, too: what somebody at the database's own prompt does.
async fn gives_way(says: &str, tables: impl Iterator<Item = &str>) -> laravel::Result<()> {
    let runs = async |sql: String| {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await
            .map(drop)
    };
    assert!(
        says.contains("If the application has a table, a view or a sequence of that name for itself"),
        "{says}"
    );
    let indexes = says.split_once("They are ").map_or("", |(_, named)| named);
    let indexes = indexes.split_once("`.").map_or(indexes, |(named, _)| named);
    let indexes: Vec<_> = indexes.split('`').skip(1).step_by(2).collect();
    assert_eq!(
        indexes.is_empty(),
        ["mysql", "mariadb"].contains(&driver().as_str()),
        "{says}"
    );
    for index in indexes {
        // SQLite can't rename one. The application makes it again, by another name.
        runs(if driver() == "sqlite" {
            format!("DROP INDEX \"{index}\"")
        } else {
            format!("ALTER INDEX \"{index}\" RENAME TO \"{index}_own\"")
        })
        .await?;
    }
    for table in tables {
        runs(format!("ALTER TABLE {table} RENAME TO {table}_own")).await?;
    }

    Ok(())
}

/// Tables of the application's own that have the names of the ones that are made, some with the very indexes the new
/// ones get: whoever does what `migrate` says has both, and every row of theirs.
#[laravel::test]
async fn tables_of_the_applications_own_make_way_as_it_is_said() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    type Makes = fn(&mut Blueprint);
    let tags: Makes = |table| {
        table.id();
        table.string("ours").unique();
    };
    let taggables: Makes = |table| {
        table.id();
        table.string("ours");
        table.morphs("taggable");
    };
    let cases: [&[(&str, Makes)]; 5] = [
        &[("tags", tags)],
        &[("taggables", taggables)],
        &[("tags", tags), ("taggables", taggables)],
        &[("content_state", tags)],
        &[("content_terms", tags)],
    ];
    with_any_database("content_own_tables", async |app| {
        let database = db::default_connection()?;
        for own in cases {
            let apart = own.iter().map(|(table, _)| format!("{table}_own"));
            let made = ["content_state", "content_terms", "taggables", "tags"].map(str::to_owned);
            for table in made.into_iter().chain(apart) {
                database.schema().drop_if_exists(table).await?;
            }
            let noted = db::table("migrations").filter(col("migration").eq("2026_12_25_000000_create_content_terms"));
            noted.delete().await?;
            for (table, make) in own {
                database.schema().create(*table, make).await?;
                let row = db::table(*table);
                if *table == "taggables" {
                    row.insert(values! { ours: "ours", taggable_type: "photo", taggable_id: 1 })
                        .await?;
                } else {
                    row.insert(values! { ours: "ours" }).await?;
                }
            }
            let ran = app.command("migrate --force").await;
            ran.assert_exit_code(1);
            let says = ran.error_output();
            for (table, _) in own {
                assert!(says.contains(table), "{says}");
            }
            gives_way(says, own.iter().map(|(table, _)| *table)).await?;
            let ran = app.command("migrate --force").await;
            assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());
            for (table, _) in own {
                let ours = db::table(format!("{table}_own")).filter(col("ours").eq("ours"));
                assert_eq!(ours.count().await?, 1, "{table}");
            }
        }

        Ok(())
    })
    .await
}

/// A view of the application's own that has the name of one of Spatie's two tables: that is said before anything is made,
/// and the view is as it was.
#[laravel::test]
async fn a_view_with_the_name_of_one_of_spaties_tables_is_told_of_first() -> laravel::Result<()> {
    let _alone = SERVER.lock().await;
    with_any_database("content_own_view", async |app| {
        let database = db::default_connection()?;
        let runs = async |sql: String| database.query(AssertSqlSafe(sql)).unprepared().await.map(drop);
        const MADE: [&str; 4] = ["content_state", "content_terms", "taggables", "tags"];
        for view in ["tags", "taggables"] {
            for table in MADE {
                database.schema().drop_if_exists(table).await?;
            }
            let noted = db::table("migrations").filter(col("migration").eq("2026_12_25_000000_create_content_terms"));
            noted.delete().await?;
            runs(format!("CREATE VIEW {view} AS SELECT 7 AS n")).await?;
            let ran = app.command("migrate --force").await;
            ran.assert_exit_code(1);
            let says = ran.error_output();
            assert!(
                says.contains(&format!("tables that are there already ({view})")) && !says.contains("cut short"),
                "{says}"
            );
            for table in MADE {
                assert!(
                    !database.schema().has_table(table).await?,
                    "{table} was made beside {view}"
                );
            }
            assert_eq!(db::table(view).value::<i64>("n").await?, Some(7));

            runs(match driver().as_str() {
                "sqlite" => format!("DROP VIEW {view}"),
                "postgres" => format!("ALTER VIEW {view} RENAME TO {view}_own"),
                _ => format!("RENAME TABLE {view} TO {view}_own"),
            })
            .await?;
            let ran = app.command("migrate --force").await;
            assert_eq!(ran.exit_code(), 0, "{}", ran.error_output());
        }

        Ok(())
    })
    .await
}
