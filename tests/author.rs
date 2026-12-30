//! Whose an entry is: the box on its form that gives it to somebody else, who is offered there, and what a save asks again
//! once it holds what it changes.

mod common;

use common::server::with_any_site;
use common::*;
use laravel::db::{self, AssertSqlSafe, col};
use laravel::task::sleep;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use otwdesign_content::{Entry, Kind, Status};
use serde_json::{Value, json};
use spatie_permission::HasRoles;

const THEN: &str = "2026-12-01T00:00:00Z";
const NOT_THEM: &str = "Choose somebody the search finds: they may have been deleted, or may not write any more.";

/// The field `key` of a form.
fn field(props: &Value, key: &str) -> Option<Value> {
    let fields = props["fields"].as_array().expect("a form has fields");

    fields.iter().find(|field| field["key"] == key).cloned()
}

/// Whom the search in the box of the form at `path` finds for `typed`, by name.
async fn found(app: &Application, session: &TestResponse, path: &str, typed: &str) -> Vec<String> {
    let props = page(app, session, &format!("{path}?lookup=author_id&s={typed}")).await;
    let options = field(&props, "author_id").expect("the box is there")["options"].clone();

    options
        .as_array()
        .expect("a lookup has options")
        .iter()
        .map(|option| option[1].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// Everybody may write but Sue, and only Ada is shown addresses.
#[laravel::test(app = create)]
async fn whoever_edits_what_others_wrote_chooses_whose_it_is(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, adas) = (enter(&app, "Eve").await, enter(&app, "Ada").await);
    let post = plant(Kind::Post, &people.author, "Minutes", Status::Draft, moment(THEN)).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);

    // The present author alone, whom it takes no search to keep.
    let form = page(&app, &eves, &edit).await;
    let shown = field(&form, "author_id").expect("the box is there");
    assert_eq!(shown["type"], "lookup");
    assert_eq!(shown["label"], "Author");
    assert_eq!(shown["options"], json!([[people.author.id.to_string(), "Art"]]));
    assert_eq!(form["values"]["author_id"], people.author.id.to_string());
    assert!(field(&form, "author").is_none(), "the name isn't there twice");

    // By their names, whoever may write a post. An address finds nobody for somebody who isn't shown addresses.
    assert_eq!(found(&app, &eves, &edit, "a").await, ["Ada", "Art"]);
    assert_eq!(found(&app, &eves, &edit, "CY").await, ["Cy"]);
    assert!(found(&app, &eves, &edit, "Sue").await.is_empty());
    assert!(found(&app, &eves, &edit, "cy@example").await.is_empty());
    assert!(found(&app, &eves, &edit, "example.test").await.is_empty());
    assert_eq!(found(&app, &adas, &edit, "cy@example").await, ["Cy"]);
    // Of a page's writers there are fewer.
    assert_eq!(found(&app, &eves, "/admin/pages/new", "a").await, ["Ada"]);

    let given = [
        ("title", "Minutes"),
        ("status", "draft"),
        ("author_id", &*people.contributor.id.to_string()),
    ];
    save(&app, &eves, "posts", post.id, &given)
        .await
        .assert_redirect_to(&edit);
    let now = stored(post.id).await?.expect("it is there");
    assert_eq!(now.author_id, people.contributor.id);
    assert_eq!(now.title, "Minutes");
    let form = page(&app, &eves, &edit).await;
    assert_eq!(
        field(&form, "author_id").unwrap()["options"],
        json!([[people.contributor.id.to_string(), "Cy"]])
    );

    // A form that names nobody, as every one did before there was a box, leaves it with whom it is.
    save(
        &app,
        &eves,
        "posts",
        post.id,
        &[("title", "Minutes, again"), ("status", "draft")],
    )
    .await;
    let now = stored(post.id).await?.expect("it is there");
    assert_eq!((now.author_id, &*now.title), (people.contributor.id, "Minutes, again"));

    Ok(())
}

#[laravel::test(app = create)]
async fn a_new_entry_is_whose_it_is_said_to_be(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
    let form = page(&app, &eves, "/admin/posts/new").await;
    let shown = field(&form, "author_id").expect("the box is there");
    assert_eq!(shown["options"], json!([[people.editor.id.to_string(), "Eve"]]));
    assert_eq!(form["values"]["author_id"], people.editor.id.to_string());

    for (title, chosen, whose) in [
        ("Hers", people.editor.id.to_string(), people.editor.id),
        ("Nobody named", String::new(), people.editor.id),
        ("His", people.author.id.to_string(), people.author.id),
    ] {
        let sent = [("title", title), ("status", "publish"), ("author_id", &*chosen)];
        let answer = add(&app, &eves, "posts", &sent).await;
        let added = titled(title).await?;
        answer.assert_redirect_to(format!("/admin/posts/{}/edit", added.id));
        assert_eq!(added.author_id, whose, "{title}");
    }

    // Somebody who writes their own is shown their name as before, and what they send of an author is nothing they have.
    let form = page(&app, &arts, "/admin/posts/new").await;
    assert!(field(&form, "author_id").is_none());
    assert_eq!(field(&form, "author").expect("the name is there")["disabled"], true);
    assert_eq!(form["values"]["author"], "Art");
    let editor = people.editor.id.to_string();
    let sent = [("title", "Not hers"), ("status", "draft"), ("author_id", &*editor)];
    let answer = add(&app, &arts, "posts", &sent).await;
    let his = titled("Not hers").await?;
    answer.assert_redirect_to(format!("/admin/posts/{}/edit", his.id));
    assert_eq!(his.author_id, people.author.id);
    save(&app, &arts, "posts", his.id, &sent).await;
    assert_eq!(stored(his.id).await?.unwrap().author_id, people.author.id);
    let searched = page(
        &app,
        &arts,
        &format!("/admin/posts/{}/edit?lookup=author_id&s=e", his.id),
    )
    .await;
    assert!(field(&searched, "author_id").is_none());
    assert_eq!(field(&searched, "author").unwrap()["options"], Value::Null);

    Ok(())
}

/// Past everything the admin looks at first, straight at the package too.
#[laravel::test(app = create)]
async fn who_may_not_choose_and_who_can_t_be_chosen(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
    let post = plant(Kind::Post, &people.author, "Minutes", Status::Draft, moment(THEN)).await?;
    let page_of_eve = plant(Kind::Page, &people.editor, "About", Status::Draft, moment(THEN)).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);

    let (sue, art) = (people.subscriber.id.to_string(), people.author.id.to_string());
    let padded = format!("0{}", people.contributor.id);
    for who in [&*sue, "999999", &*padded, "-1", "Cy", "9223372036854775808"] {
        let sent = [("title", "Changed"), ("status", "draft"), ("author_id", who)];
        let refused = save(&app, &eves, "posts", post.id, &sent).await;
        assert_eq!(errors(&app, &refused, &edit).await["author_id"], NOT_THEM, "{who}");
        let refused = add(&app, &eves, "posts", &sent).await;
        assert_eq!(
            errors(&app, &refused, "/admin/posts/new").await["author_id"],
            NOT_THEM,
            "{who}"
        );
    }
    // He writes posts, and no pages.
    let sent = [("title", "About"), ("status", "draft"), ("author_id", &*art)];
    let refused = save(&app, &eves, "pages", page_of_eve.id, &sent).await;
    let edit_page = format!("/admin/pages/{}/edit", page_of_eve.id);
    assert_eq!(errors(&app, &refused, &edit_page).await["author_id"], NOT_THEM);
    assert_eq!(stored(page_of_eve.id).await?.unwrap().author_id, people.editor.id);
    assert_eq!(stored(post.id).await?.unwrap().title, "Minutes");
    assert_eq!(Entry::query().count().await?, 2);

    // Whoever may edit only their own can't give it away, whoever tells the package that they do.
    let contributor = people.contributor.id.to_string();
    let sent = form(&[("title", "Given"), ("status", "draft"), ("author_id", &contributor)]);
    let direct = format!("/admin/direct/posts/{}", post.id);
    app.put(&direct)
        .with_cookies_from(&arts)
        .form(sent.clone())
        .await
        .assert_forbidden();
    app.post("/admin/direct/posts")
        .with_cookies_from(&arts)
        .form(sent.clone())
        .await
        .assert_forbidden();
    assert_eq!(stored(post.id).await?.unwrap().author_id, people.author.id);
    assert_eq!(Entry::query().count().await?, 2);
    app.put(&direct).with_cookies_from(&eves).form(sent).await.assert_ok();
    assert_eq!(stored(post.id).await?.unwrap().author_id, people.contributor.id);

    Ok(())
}

/// Somebody who can't write any more keeps what they wrote, and what nobody has can be saved as it is, or given to somebody.
#[laravel::test(app = create)]
async fn an_author_who_is_gone_or_writes_no_more_stands_in_the_box(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let eves = enter(&app, "Eve").await;
    let hers = plant(
        Kind::Post,
        &people.subscriber,
        "From before",
        Status::Draft,
        moment(THEN),
    )
    .await?;
    let nobodys = plant(
        Kind::Post,
        &people.contributor,
        "Left behind",
        Status::Draft,
        moment(THEN),
    )
    .await?;
    let gone = people.contributor.id;
    people.contributor.delete().await?;

    for (entry, author, name) in [(hers.id, people.subscriber.id, "Sue"), (nobodys.id, gone, "—")] {
        let edit = format!("/admin/posts/{entry}/edit");
        let form = page(&app, &eves, &edit).await;
        let id = author.to_string();
        assert_eq!(field(&form, "author_id").unwrap()["options"], json!([[id, name]]));
        let sent = [
            ("title", "Saved as it stands"),
            ("status", "draft"),
            ("author_id", &*id),
        ];
        save(&app, &eves, "posts", entry, &sent).await.assert_redirect_to(&edit);
        let now = stored(entry).await?.unwrap();
        assert_eq!((now.author_id, &*now.title), (author, "Saved as it stands"));
    }
    let art = people.author.id.to_string();
    save(
        &app,
        &eves,
        "posts",
        nobodys.id,
        &[("title", "Found"), ("status", "draft"), ("author_id", &art)],
    )
    .await;
    assert_eq!(stored(nobodys.id).await?.unwrap().author_id, people.author.id);

    Ok(())
}

/// What a form says it showed is the same whether its author stands there as a name or in the box: so one that was opened by
/// somebody who can't choose, or before there was a box, is judged as every other.
#[laravel::test(app = create)]
async fn a_form_with_the_name_and_one_with_the_box_are_held_to_the_same(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, arts) = (enter(&app, "Eve").await, enter(&app, "Art").await);
    let post = plant(Kind::Post, &people.author, "Minutes", Status::Draft, moment(THEN)).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    let (hers, his) = (page(&app, &eves, &edit).await, page(&app, &arts, &edit).await);
    assert!(field(&hers, "author_id").is_some() && field(&his, "author").is_some());
    assert_eq!(hers["seen"], his["seen"]);

    // His form, sent by her: that is what a form is that was open while the application was updated.
    let seen = his["seen"].as_str().unwrap().to_owned();
    let send = async |title: &str, seen: &str, author: Option<i64>| {
        let mut sent = form(&[("title", title), ("status", "draft")]);
        sent.extend(author.map(|author| ("values[author_id]".to_owned(), author.to_string())));
        sent.push(("seen".to_owned(), seen.to_owned()));

        app.put(&edit).with_cookies_from(&eves).form(sent).await
    };
    send("Minutes, by Eve", &seen, None).await;
    assert_eq!(stored(post.id).await?.unwrap().title, "Minutes, by Eve");

    // The author is somebody else by now: a form that showed the one before saves nothing.
    let seen = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    send("Given", &seen, Some(people.contributor.id)).await;
    assert_eq!(stored(post.id).await?.unwrap().author_id, people.contributor.id);
    let after = page(&app, &eves, &edit).await["seen"].as_str().unwrap().to_owned();
    assert_ne!(after, seen);
    send("From the old form", &seen, Some(people.author.id)).await;
    let now = stored(post.id).await?.unwrap();
    assert_eq!((now.author_id, &*now.title), (people.contributor.id, "Given"));

    Ok(())
}

/// Whoever adds an entry for somebody else has written its words, and the version they become says so.
#[laravel::test(app = create)]
async fn the_words_of_a_new_entry_are_of_whoever_typed_them(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let (eves, adas) = (enter(&app, "Eve").await, enter(&app, "Ada").await);
    let art = people.author.id.to_string();
    let words = |title, body| {
        [
            ("title", title),
            ("body", body),
            ("status", "draft"),
            ("author_id", &*art),
        ]
    };
    let (one, other) = ("Minutes", "Agenda");
    for title in [one, other] {
        add(&app, &eves, "posts", &words(title, "<p>one</p>")).await;
    }
    let (one, other) = (titled(one).await?, titled(other).await?);
    assert_eq!([one.author_id, other.author_id], [people.author.id; 2]);
    // Nothing of it has changed since it was added.
    assert_eq!(one.created_at, one.updated_at);

    // One is saved with other words at once, and one with the same before that.
    save(&app, &adas, "posts", other.id, &words("Agenda", "<p>one</p>")).await;
    save(&app, &adas, "posts", one.id, &words("Minutes", "<p>two</p>")).await;
    save(&app, &adas, "posts", other.id, &words("Agenda", "<p>two</p>")).await;
    let by: Vec<Option<i64>> = db::table("content_revisions").pluck(col("written_by")).await?;
    assert_eq!(by, [Some(people.editor.id); 2]);

    Ok(())
}

/// The search looks at addresses too, and hands on for a name alone. So many of an organisation's have a word in their address
/// that whoever has it in their name comes behind hundreds of them.
#[laravel::test(app = create)]
async fn somebody_behind_hundreds_of_addresses_is_found_by_name(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    account_as("Zoe", "author").await?;
    let many: Vec<String> = (0..240)
        .map(|nth| format!("('Writer {nth:03}', 'writer{nth}@mail.test', 'x', false)"))
        .collect();
    let runs = async |sql: String| {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await
            .map(drop)
    };
    runs(format!(
        "insert into accounts (name, email, password, staff) values {}",
        many.join(", ")
    ))
    .await?;
    runs(
        "insert into model_has_roles (role_id, model_type, model_id) select role_id, model_type, accounts.id \
         from accounts, (select role_id, model_type from model_has_roles where model_id = \
         (select id from accounts where name = 'Zoe')) as hers where accounts.email like '%@mail.test'"
            .to_owned(),
    )
    .await?;
    let names = db::table("accounts").filter(col("name").eq("Zoe"));
    names.update(db::values! { name: "Zoe Mailer" }).await?;

    let eves = enter(&app, "Eve").await;
    assert_eq!(found(&app, &eves, "/admin/posts/new", "mail").await, ["Zoe Mailer"]);
    // Of those who are found by name no more are offered than a list has.
    assert_eq!(found(&app, &eves, "/admin/posts/new", "writer").await.len(), 100);

    Ok(())
}

/// What the README says of two authors with one name: a form goes by the name, as one from before there was a box does, and
/// nothing on it looks different once the other Sam has the post.
#[laravel::test(app = create)]
async fn a_form_gives_the_entry_back_to_the_first_of_two_with_one_name(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let (one, other) = (account_as("Sam", "author").await?, account_as("Tom", "author").await?);
    let names = db::table("accounts").filter(col("id").eq(other.id));
    names.update(db::values! { name: "Sam" }).await?;
    let eves = enter(&app, "Eve").await;
    let post = plant(Kind::Post, &one, "Minutes", Status::Draft, moment(THEN)).await?;
    let edit = format!("/admin/posts/{}/edit", post.id);
    let shown = page(&app, &eves, &edit).await;

    let its_row = db::table("content_entries").filter(col("id").eq(post.id));
    its_row.update(db::values! { author_id: other.id }).await?;
    let mut sent = form(&[("title", "By Eve"), ("status", "draft")]);
    sent.push(("values[author_id]".to_owned(), one.id.to_string()));
    sent.push(("seen".to_owned(), shown["seen"].as_str().unwrap().to_owned()));
    app.put(&edit).with_cookies_from(&eves).form(sent).await;
    let now = stored(post.id).await?.unwrap();
    assert_eq!((now.author_id, &*now.title), (one.id, "By Eve"));

    Ok(())
}

#[laravel::test(app = create)]
async fn two_of_one_name_are_told_apart(app: Application) -> laravel::Result<()> {
    account_as("Eve", "editor").await?;
    let (one, other) = (account_as("Sam", "author").await?, account_as("Tom", "author").await?);
    let names = db::table("accounts").filter(col("id").eq(other.id));
    names.update(db::values! { name: "Sam" }).await?;
    let eves = enter(&app, "Eve").await;
    assert_eq!(
        found(&app, &eves, "/admin/posts/new", "sam").await,
        [format!("Sam (user {})", one.id), format!("Sam (user {})", other.id)]
    );

    Ok(())
}

/// Waits until a change waits for what another holds. SQLite has one writer and says nothing of who waits for it: there it is
/// given the time to come to that.
async fn until_somebody_waits() -> laravel::Result<()> {
    let waits = match &*driver() {
        "sqlite" => return sleep_a_while().await,
        "postgres" => {
            "select count(*) from pg_stat_activity where datname = current_database() and wait_event_type = 'Lock'"
        }
        _ => {
            "select count(*) from information_schema.innodb_trx join information_schema.processlist on id = trx_mysql_thread_id \
             where trx_state = 'LOCK WAIT' and db = database()"
        }
    };
    for _ in 0..20 {
        // MySQL and MariaDB answer with what they last said where somebody asked within the tenth of a second before.
        sleep(150.milliseconds()).await;
        let many: Option<(i64,)> = db::default_connection()?.query(waits).select_one_as().await?;
        if many.is_some_and(|(many,)| many > 0) {
            return Ok(());
        }
    }
    panic!("nobody waits");
}

async fn sleep_a_while() -> laravel::Result<()> {
    sleep(400.milliseconds()).await;

    Ok(())
}

/// Something else has the post, or the account of the one who is to get it, while the save is under way, and changes who may
/// what before it lets go. The save goes by what is so then.
#[laravel::test]
async fn a_save_goes_by_who_may_once_it_has_what_it_waited_for() -> laravel::Result<()> {
    with_any_site(
        "content_author_waits",
        |app| app,
        async |app| {
            let people = people().await?;
            let eves = enter(app, "Eve").await;
            let post = plant(Kind::Post, &people.author, "Minutes", Status::Draft, moment(THEN)).await?;
            let edit = format!("/admin/posts/{}/edit", post.id);
            let chosen = people.contributor.id.to_string();
            let sent = [("title", "Given"), ("status", "draft"), ("author_id", &*chosen)];
            let as_it_was = async |what: &str| -> laravel::Result<()> {
                let now = stored(post.id).await?.unwrap();
                assert_eq!((now.author_id, &*now.title), (people.author.id, "Minutes"), "{what}");

                Ok(())
            };

            // Her post waits for its row. The one she chose may not write any more once it is hers to change.
            let mut other = db::begin().await?;
            other.scope(async |_| holds_the_entry(post.id).await).await?;
            let (saved, let_go) = tokio::join!(save(app, &eves, "posts", post.id, &sent), async {
                until_somebody_waits().await?;
                other
                    .scope(async |_| people.contributor.remove_role("contributor").await)
                    .await?;

                other.commit().await
            });
            let_go?;
            assert_eq!(errors(app, &saved, &edit).await["author_id"], NOT_THEM);
            as_it_was("the chosen one may not write").await?;
            people.contributor.assign_role("contributor").await?;

            // It is she who may not edit other people's any more, and that right is all that she loses. A post of her own she
            // still may, and not give away.
            let kept = held_by_role("editor").await?;
            let kept: Vec<&str> = kept
                .iter()
                .map(String::as_str)
                .filter(|held| *held != "edit_others_posts")
                .collect();
            role_with("writer", &kept).await?;
            let own = plant(Kind::Post, &people.editor, "Her own", Status::Draft, moment(THEN)).await?;
            let mut other = db::begin().await?;
            other.scope(async |_| holds_the_entry(own.id).await).await?;
            let (saved, let_go) = tokio::join!(save(app, &eves, "posts", own.id, &sent), async {
                until_somebody_waits().await?;
                other
                    .scope(async |_| people.editor.sync_roles(["writer"]).await)
                    .await?;

                other.commit().await
            });
            let_go?;
            saved.assert_forbidden();
            let now = stored(own.id).await?.unwrap();
            assert_eq!((now.author_id, &*now.title), (people.editor.id, "Her own"));
            people.editor.sync_roles(["editor"]).await?;

            // The chosen one is being deleted: their account is held, and then it is gone.
            let mut other = db::begin().await?;
            let gone = db::table("accounts").filter(col("id").eq(people.contributor.id));
            other.scope(async |_| gone.delete().await).await?;
            let (saved, let_go) = tokio::join!(save(app, &eves, "posts", post.id, &sent), async {
                sleep_a_while().await?;

                other.commit().await
            });
            let_go?;
            assert_eq!(errors(app, &saved, &edit).await["author_id"], NOT_THEM);
            as_it_was("the chosen one is gone").await?;

            Ok(())
        },
    )
    .await
}

/// Holds the entry `id`, by a change of its row that changes nothing.
async fn holds_the_entry(id: i64) -> laravel::Result<u64> {
    let row = db::table("content_entries").filter(col("id").eq(id));

    row.update(db::values! { id: id }).await
}

/// Something deletes the account of the one who is to get it, and isn't through for longer than a save waits: it says so, and
/// nothing is changed. The account is there still, and then it gets the post.
#[laravel::test]
async fn an_account_that_stays_held_is_said() -> laravel::Result<()> {
    if driver() == "sqlite" {
        eprintln!("One writer at a time on SQLite: this test runs on PostgreSQL, MySQL and MariaDB.");
        return Ok(());
    }
    with_any_site(
        "content_author_held",
        |app| app,
        async |app| {
            let people = people().await?;
            let eves = enter(app, "Eve").await;
            let post = plant(Kind::Post, &people.author, "Minutes", Status::Draft, moment(THEN)).await?;
            let chosen = people.contributor.id.to_string();
            let sent = [("title", "Given"), ("status", "draft"), ("author_id", &*chosen)];

            // Deleted, and not only changed: on PostgreSQL a post may get an author whose name is being changed.
            let mut other = db::begin().await?;
            let gone = db::table("accounts").filter(col("id").eq(people.contributor.id));
            other.scope(async |_| gone.delete().await).await?;
            let refused = save(app, &eves, "posts", post.id, &sent).await;
            other.rollback().await?;
            let edit = format!("/admin/posts/{}/edit", post.id);
            let said = errors(app, &refused, &edit).await["_form"].clone();
            assert!(
                said.as_str().unwrap_or_default().contains("the author you chose"),
                "{said}"
            );
            assert_eq!(stored(post.id).await?.unwrap().author_id, people.author.id);
            save(app, &eves, "posts", post.id, &sent)
                .await
                .assert_redirect_to(&edit);
            assert_eq!(stored(post.id).await?.unwrap().author_id, people.contributor.id);

            Ok(())
        },
    )
    .await
}
