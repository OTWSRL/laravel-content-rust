//! `content:search`: the words of the entries whose saves the search never heard of.

mod common;

use std::time::Instant;

use common::searching::{asked_of_the_table, content, drop_it, having_word, post, rows};
use common::server::{another_host, until_somebody_waits, with_any_host};
use common::types::{doc, nested_docs, under};
use common::*;
use laravel::db::{self, AssertSqlSafe, col};
use laravel::model::update;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::{ContentType, Entry, Kind, Search, Status, search_for};

/// Runs the command and gives its code and all that it says.
async fn filled(app: &Application, command: &str) -> (u8, String) {
    let ran = app.command(command).await;

    (ran.exit_code(), format!("{}{}", ran.output(), ran.error_output()))
}

async fn run(sql: String) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql))
        .unprepared()
        .await
        .map(drop)
}

/// Has the database refuse the rows of the entries `which`, a condition on the new row, and say `why`.
async fn refuses(which: &str, why: Why) -> laravel::Result<()> {
    if driver() == "postgres" {
        let state = if why == Why::DiskFull { "53100" } else { "P0001" };
        run(format!(
            "create function refuses() returns trigger language plpgsql as \
             $$ begin raise exception 'not this one' using errcode = '{state}'; end $$"
        ))
        .await?;
    }
    let does = match driver().as_str() {
        "sqlite" => format!("when {which} begin select raise(abort, 'not this one'); end"),
        "postgres" => format!("for each row when ({which}) execute procedure refuses()"),
        _ => {
            let state = if why == Why::DiskFull {
                "'HY000' set mysql_errno = 1114,"
            } else {
                "'45000' set"
            };
            format!(
                "for each row begin if {which} then signal sqlstate {state} message_text = 'not this one'; end if; end"
            )
        }
    };

    run(format!("create trigger refuses before insert on content_search {does}")).await
}

/// What a database says of a row that it refuses.
#[derive(PartialEq, Eq)]
enum Why {
    /// A rule of the application's has something against this one.
    ItIsThisOne,
    /// Every other would be refused as well.
    DiskFull,
}

async fn refuses_none_any_more() -> laravel::Result<()> {
    if driver() == "postgres" {
        return run("drop function refuses() cascade".to_owned()).await;
    }

    run("drop trigger refuses".to_owned()).await
}

/// The newest are read first, and a table that is filled from its end on can come out twice as large as it has to be.
#[laravel::test]
async fn the_table_is_filled_without_gaps() -> laravel::Result<()> {
    if !matches!(driver().as_str(), "mysql" | "mariadb") {
        return Ok(());
    }
    with_any_host(
        "content_search_no_gaps",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let ada = account_as("Ada", "administrator").await?;
            let many: i64 = 600;
            for from in (0..many).step_by(50) {
                let bodies = (from..from + 50).map(|n| {
                    let words: Vec<String> = (0..350).map(|word| format!("w{n}x{word}")).collect();
                    (n, words.join(" "))
                });
                let values: Vec<String> = bodies
                    .map(|(n, body)| {
                        format!(
                            "('post', 'Post {n}', 'post-{n}', 'post-{n}', '<p>{body}</p>', '', 'publish', {}, 0, now(), 202601, now(), now())",
                            ada.id
                        )
                    })
                    .collect();
                run(format!(
                    "insert into content_entries (type, title, slug, public_slug, body, excerpt, status, author_id, menu_order, \
                     published_at, month, created_at, updated_at) values {}",
                    values.join(", ")
                ))
                .await?;
            }
            let (code, said) = filled(app, "content:search").await;
            assert_eq!(code, 0, "{said}");
            run("create table in_order (entry_id bigint unsigned primary key, made_of varchar(32) character set ascii, \
                 words mediumtext character set ascii) engine = innodb"
                .to_owned())
            .await?;
            run("insert into in_order select entry_id, made_of, words from content_search order by entry_id".to_owned()).await?;
            run("analyze table in_order, content_search".to_owned()).await?;
            let bytes = async |table: &'static str| {
                db::table("information_schema.tables")
                    .filter(db::raw!("table_schema = database() and table_name = {table}"))
                    .pluck::<i64>(db::raw!("cast(data_length as signed)"))
                    .await
            };
            let (filled, in_order) = (bytes("content_search").await?[0], bytes("in_order").await?[0]);
            assert_eq!(rows().await?.len(), 600);
            assert!(in_order > 1_500_000, "{in_order}");
            assert!(filled < in_order * 5 / 4, "{filled} against {in_order}");

            Ok(())
        },
    )
    .await
}

/// The migration of its table is there once the search is switched on, so whoever ran `migrate` before that has no such table. Until
/// it has run, what needs the table is an error with nothing changed.
#[laravel::test]
async fn without_the_table_the_command_says_what_comes_first() -> laravel::Result<()> {
    with_any_host(
        "content_search_no_table",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let eves = enter(app, "Eve").await;
            let mut water = post(&eve, "Water", "").await?;
            drop_it().await?;
            assert!(search_for("water").keys().await.is_err());
            let typed = [("title", "Ice"), ("status", "publish")];
            save(app, &eves, "posts", water.id, &typed).await.assert_status(500);
            add(app, &eves, "posts", &typed).await.assert_status(500);
            // What no visitor sees needs no row.
            add(app, &eves, "posts", &[("title", "Mist"), ("status", "draft")])
                .await
                .assert_added("posts");
            let titles = async || {
                db::table("content_entries")
                    .order_by("id")
                    .pluck::<String>("title")
                    .await
            };
            assert_eq!(titles().await?, ["Water", "Mist"]);
            // A program that writes outside of a transaction has written its entry by then. It is told.
            assert!(update!(water { title: "Steam" }).await.is_err());
            assert_eq!(titles().await?, ["Steam", "Mist"]);
            for command in ["content:search", "content:search --fresh"] {
                let (code, said) = filled(app, command).await;
                assert_eq!(code, 1, "{said}");
                assert!(
                    said.contains(
                        "The search has a table of its own, and it isn't there yet. Run `migrate`, then this again. \
                         Nothing was changed."
                    ),
                    "{said}"
                );
                assert!(!said.contains("content_search"), "{said}");
            }

            Ok(())
        },
    )
    .await
}

#[laravel::test]
async fn what_is_there_already_is_found_once_the_command_ran() -> laravel::Result<()> {
    with_any_host(
        "content_search_fill",
        otwdesign_content::service_provider().content_type(nested_docs()),
        |app| app,
        async |plain| {
            let eve = account_as("Eve", "editor").await?;
            let mut published = Vec::new();
            for number in 0..30 {
                let kind = [Kind::Post, Kind::Page, doc()][number % 3];
                let mut entry = under(kind, &eve, &format!("Entry {number}"), None).await?;
                if number % 5 == 4 {
                    let status = [Status::Draft, Status::Pending, Status::Trash][number % 3];
                    update!(entry { status: status }).await?;
                } else {
                    published.push(entry.id);
                }
            }
            plain.command("list").await.assert_output_missing("content:search");

            let app = another_host(plain, content(Search::new(), [nested_docs()]), |app| app);
            app.scope(async || {
                app.command("migrate --force").await.assert_exit_code(0);
                assert_eq!(rows().await?, Vec::<i64>::new());
                let (code, said) = filled(&app, "content:search").await;
                assert_eq!(code, 0, "{said}");
                assert!(
                    said.contains("Published entries: 24. The search has no words of 24 of them."),
                    "{said}"
                );
                assert!(
                    said.contains("Entries that had no words in the search, and have them now: 24."),
                    "{said}"
                );
                assert_eq!(rows().await?, published);
                assert_eq!(having_word("entry").await?, published);

                // A second time there is nothing to do, and nothing is written.
                let asked = asked_of_the_table();
                let (code, said) = filled(&app, "content:search").await;
                assert_eq!(code, 0, "{said}");
                assert!(said.contains("The search has words of each."), "{said}");
                assert!(
                    said.contains("The search has the words of every published entry."),
                    "{said}"
                );
                let asked = asked();
                assert!(
                    !asked.is_empty() && asked.iter().all(|sql| sql.starts_with("select")),
                    "{asked:#?}"
                );

                // It goes on where a run ended.
                let gone: Vec<i64> = published.iter().copied().step_by(3).collect();
                db::table("content_search")
                    .filter(col("entry_id").is_in(gone.clone()))
                    .delete()
                    .await?;
                let (_, said) = filled(&app, "content:search").await;
                assert!(
                    said.contains(&format!(
                        "had no words in the search, and have them now: {}.",
                        gone.len()
                    )) && !said.contains("something else"),
                    "{said}"
                );
                assert_eq!(having_word("entry").await?, published);

                Ok(())
            })
            .await
        },
    )
    .await
}

#[laravel::test]
async fn what_a_query_changed_is_put_right() -> laravel::Result<()> {
    with_any_host(
        "content_search_queries",
        content(Search::new(), [ContentType::new("parts", "Parts").searchable(false)]),
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let mut ids = Vec::new();
            for number in 0..6 {
                ids.push(under(Kind::Post, &eve, &format!("Post {number}"), None).await?.id);
            }
            let posts = |ids: &[i64]| db::table("content_entries").filter(col("id").is_in(ids.to_vec()));
            posts(&ids[..2]).update(db::values! { title: "Rewritten" }).await?;
            posts(&ids[2..3]).update(db::values! { status: "draft" }).await?;
            assert_eq!(rows().await?, ids, "nothing is heard of a query");
            // And one that the model gave a type that isn't searched keeps its row until this command comes by.
            let mut part = titled("Post 3").await?;
            update!(part {
                kind: Kind::own("parts")
            })
            .await?;
            assert_eq!(rows().await?, ids);

            let (code, said) = filled(app, "content:search").await;
            assert_eq!(code, 0, "{said}");
            for line in [
                "Entries that said something else than the search knew, which is put right: 2.",
                "Entries that were in it and are no longer there to be found, and were taken out: 2.",
            ] {
                assert!(said.contains(line), "{said}");
            }
            assert!(!said.contains("had no words in the search"), "{said}");
            assert_eq!(rows().await?, [ids[0], ids[1], ids[4], ids[5]]);
            assert_eq!(having_word("+rewritten").await?, ids[..2]);

            Ok(())
        },
    )
    .await
}

/// One that the database refuses keeps no other from it. Where something is in the way of one after the other the command ends,
/// and has written the newest.
#[laravel::test]
async fn an_entry_that_is_refused_is_left_and_said() -> laravel::Result<()> {
    with_any_host(
        "content_search_refused",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let mut ids = Vec::new();
            for number in 0..40 {
                ids.push(under(Kind::Post, &eve, &format!("Post {number}"), None).await?.id);
            }
            db::table("content_search").delete().await?;
            refuses(&format!("new.entry_id in ({}, {})", ids[20], ids[21]), Why::ItIsThisOne).await?;
            let (code, said) = filled(app, "content:search").await;
            assert_eq!(code, 1, "{said}");
            assert!(said.contains("have them now: 38."), "{said}");
            assert!(said.contains("Entries whose words couldn't be written: 2."), "{said}");
            let others: Vec<i64> = [&ids[..20], &ids[22..]].concat();
            assert_eq!(rows().await?, others);
            refuses_none_any_more().await?;

            db::table("content_search").delete().await?;
            refuses(&format!("new.entry_id < {}", ids[30]), Why::DiskFull).await?;
            let (code, said) = filled(app, "content:search").await;
            assert_eq!(code, 1, "{said}");
            assert_eq!(rows().await?, ids[30..]);
            if driver() == "sqlite" {
                // What a trigger says there is always the entry's own fault.
                assert!(said.contains("Entries whose words couldn't be written: 30."), "{said}");
            } else {
                assert!(said.contains("Run it again, and it goes on with the rest."), "{said}");
            }
            refuses_none_any_more().await?;
            filled(app, "content:search").await;
            assert_eq!(rows().await?, ids);

            Ok(())
        },
    )
    .await
}

/// The search is taken out of the providers for a while. Nobody writes the words then, and those of an entry that was saved
/// meanwhile are what it said before.
#[laravel::test]
async fn what_was_saved_while_the_search_was_off_is_put_right() -> laravel::Result<()> {
    with_any_host(
        "content_search_off_for_a_while",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let mut post = under(Kind::Post, &eve, "Tulips", None).await?;
            let without = another_host(app, otwdesign_content::service_provider(), |app| app);
            let added = without
                .scope(async || {
                    update!(post { title: "Roses" }).await?;
                    under(Kind::Post, &eve, "Irises", None).await
                })
                .await?;
            assert_eq!(having_word("+tulips").await?, [post.id]);
            assert_eq!(rows().await?, [post.id]);

            let (code, said) = filled(app, "content:search").await;
            assert_eq!(code, 0, "{said}");
            assert!(said.contains("The search has no words of 1 of them."), "{said}");
            assert!(said.contains("have them now: 1."), "{said}");
            assert!(said.contains("which is put right: 1."), "{said}");
            assert_eq!(having_word("+tulips").await?, Vec::<i64>::new());
            assert_eq!(having_word("+roses").await?, [post.id]);
            assert_eq!(having_word("+irises").await?, [added.id]);

            Ok(())
        },
    )
    .await
}

/// MySQL and MariaDB keep the emptied table whatever becomes of the change that emptied it. A run that ends right behind that has
/// said so, and the next one fills the table.
#[laravel::test]
async fn a_run_that_ends_behind_the_emptied_table_has_said_what_is_so() -> laravel::Result<()> {
    with_any_host(
        "content_search_fresh_and_over",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let mut ids = Vec::new();
            for number in 0..12 {
                ids.push(under(Kind::Post, &eve, &format!("Post {number}"), None).await?.id);
            }
            refuses("new.entry_id > 0", Why::DiskFull).await?;
            let (code, said) = filled(app, "content:search --fresh").await;
            assert_eq!(code, 1, "{said}");
            assert!(said.contains("The table of the search is empty."), "{said}");
            assert!(said.contains("The search has no words of 12 of them."), "{said}");
            assert!(!said.contains("have them now"), "{said}");
            assert_eq!(rows().await?, Vec::<i64>::new());

            refuses_none_any_more().await?;
            let (code, said) = filled(app, "content:search").await;
            assert_eq!(code, 0, "{said}");
            assert!(said.contains("have them now: 12."), "{said}");
            assert_eq!(having_word("post").await?, ids);

            Ok(())
        },
    )
    .await
}

/// It empties the table and fills it again, also where somebody has it in use, and nobody waits behind it for longer than a moment.
#[laravel::test]
async fn it_begins_anew_where_it_is_told_to() -> laravel::Result<()> {
    with_any_host(
        "content_search_fresh_start",
        content(Search::new(), []),
        |app| app,
        async |app| {
            let eve = account_as("Eve", "editor").await?;
            let mut ids = Vec::new();
            for number in 0..12 {
                ids.push(under(Kind::Post, &eve, &format!("Post {number}"), None).await?.id);
            }
            let asked = asked_of_the_table();
            let (code, said) = filled(app, "content:search --fresh").await;
            assert_eq!(code, 0, "{said}");
            assert!(said.contains("The search has no words of 12 of them."), "{said}");
            assert!(said.contains("have them now: 12."), "{said}");
            assert_eq!(rows().await?, ids);
            assert_eq!(having_word("post").await?, ids);
            if driver() != "sqlite" {
                // What was deleted row by row would leave the table as large as it was.
                assert!(asked().iter().any(|sql| sql.starts_with("truncate")));
            }

            // A save that isn't through has the table.
            let mut save = db::begin().await?;
            let mut post = Entry::query().find(ids[0]).await?.expect("it is there");
            save.scope(async |_| update!(post { title: "Meanwhile" }).await).await?;
            let (said, kept) = tokio::join!(filled(app, "content:search --fresh"), async {
                if driver() != "sqlite" {
                    until_somebody_waits().await?;
                    let began = Instant::now();
                    assert_eq!(rows().await?, ids, "nothing is gone before the table is free");
                    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
                }
                laravel::task::sleep(3.seconds()).await;

                save.commit().await
            });
            kept?;
            let (code, said) = said;
            assert_eq!(code, 0, "{said}");
            assert_eq!(rows().await?, ids);
            assert_eq!(having_word("meanwhile").await?, [ids[0]]);

            Ok(())
        },
    )
    .await
}
