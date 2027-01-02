//! The "Edit" link of an entry's page on the site: it is there for whoever its form in the admin opens for, and for nobody else.

mod common;

use common::types::{counted, doc, docs, having};
use common::*;
use laravel::testing::prelude::*;
use otwdesign_admin::Access;
use otwdesign_content::{Kind, Status, edit_link};

const NOW: &str = "2026-12-22T10:00:00Z";
const LATER: &str = "2099-01-01T00:00:00Z";

/// Everybody there is, an entry of every type in every state, by everybody who writes: what the link says is what the form does.
#[laravel::test]
async fn it_leads_to_the_form_of_whoever_may_open_it() -> laravel::Result<()> {
    let app = having([docs()]).create();
    app.scope(async || {
        let people = people().await?;
        role_with("author", &["edit_docs", "edit_published_docs"]).await?;
        // Somebody who may write and may not enter the admin.
        role_with("writer", &["edit_posts", "edit_others_posts", "edit_published_posts"]).await?;
        let outside = account_as("Wil", "writer").await?;
        let mut entries = Vec::new();
        for kind in [Kind::Post, Kind::Page, doc()] {
            for writer in [&people.administrator, &people.author, &people.contributor] {
                for (status, at) in [
                    (Status::Draft, NOW),
                    (Status::Pending, NOW),
                    (Status::Publish, NOW),
                    (Status::Publish, LATER),
                    (Status::Trash, NOW),
                ] {
                    let title = format!("{} {} {status:?} {at}", writer.name, kind.name());
                    entries.push(plant(kind, writer, &title, status, moment(at)).await?);
                }
            }
        }
        let (mut some, mut none) = (0, 0);
        for account in [
            &people.administrator,
            &people.editor,
            &people.author,
            &people.contributor,
            &people.subscriber,
            &outside,
        ] {
            let session = enter(&app, &account.name).await;
            let access = Access::for_user(account).await?;
            for entry in &entries {
                let form = format!("/admin/{}/{}/edit", screen(entry.kind), entry.id);
                let opens = visit(&app, &session, &form).await.status() == 200;
                assert_eq!(
                    edit_link(&access, entry).await?,
                    opens.then_some(form),
                    "{}: {}",
                    account.name,
                    entry.title
                );
                if opens { some += 1 } else { none += 1 }
            }
        }
        assert!(some > 80 && none > 80, "{some} with a link, {none} without");

        // What it needs to know of somebody is read once.
        let access = Access::for_user(&people.author).await?;
        let ran = counted();
        for entry in &entries {
            edit_link(&access, entry).await?;
        }
        assert_eq!(ran(), 0);

        Ok(())
    })
    .await
}

fn screen(kind: Kind) -> &'static str {
    match kind {
        Kind::Post => "posts",
        Kind::Page => "pages",
        _ => "docs",
    }
}

/// A type that nobody adds any more has no screen that the link could lead to.
#[laravel::test(app = create)]
async fn there_is_none_to_a_screen_that_is_not_there(app: Application) -> laravel::Result<()> {
    let _ = app;
    let ada = account_as("Ada", "administrator").await?;
    let left = plant(doc(), &ada, "Left", Status::Publish, moment(NOW)).await?;
    assert_eq!(edit_link(&Access::for_user(&ada).await?, &left).await?, None);

    Ok(())
}
