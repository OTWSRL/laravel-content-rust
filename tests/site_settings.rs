//! What is chosen for the site in the admin: its front page and its lists under Settings > Reading, its name, its logo and the
//! settings of its theme under Appearance > Theme, and a template for a page.

use laravel::db::{self, values};
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use otwdesign_content::{Entry, Kind, Status, choose_front_page};
use serde_json::{Value, json};

mod common;

use common::server::{another_host, with_any_host};
use common::site::{
    HILLS, PAPER, SECRET, Statements, as_visitors_see_it, begun, changes, drawn_by, html, line, probe, said, set,
    with_files,
};
use common::{enter, errors, moment, page, people, plant, stored, visit};

const THEN: &str = "2026-12-01T10:00:00Z";
const READING: &str = "/admin/settings/reading";
const THEME: &str = "/admin/settings/theme";

fn create() -> Application {
    with_files(drawn_by(probe())).create()
}

/// What a settings screen shows: its groups and its values.
async fn options(app: &Application, session: &TestResponse, screen: &str) -> Value {
    page(app, session, screen).await["options"].clone()
}

/// The field `key` of a screen.
fn field(screen: &Value, key: &str) -> Value {
    let groups = screen["groups"].as_array().expect("groups").iter();
    let fields = groups.flat_map(|group| group["fields"].as_array().expect("fields"));
    let field: Vec<&Value> = fields
        .map(|shows| &shows["field"])
        .filter(|field| field["key"] == key)
        .collect();
    assert_eq!(field.len(), 1, "one field `{key}`: {screen:#}");

    field[0].clone()
}

/// The choices that the field `key` of a screen offers, as `(id, name)`.
fn offered(screen: &Value, key: &str) -> Vec<(String, String)> {
    field(screen, key)["options"]
        .as_array()
        .expect("choices")
        .iter()
        .map(|choice| {
            let said = |at: usize| choice[at].as_str().expect("a text").to_owned();

            (said(0), said(1))
        })
        .collect()
}

/// Puts `page` at the front, and the latest posts on the page `posts`.
async fn put_first(app: &Application, session: &TestResponse, page: i64, posts: Option<i64>) -> TestResponse {
    let (page, posts) = (page.to_string(), posts.map(|id| id.to_string()).unwrap_or_default());
    let values = [
        ("front", "page"),
        ("front_page", page.as_str()),
        ("posts_page", posts.as_str()),
        ("posts_per_page", "10"),
    ];

    set(app, session, READING, &values).await
}

/// What the README says of these screens, under "What a page costs".
#[laravel::test(app = create)]
async fn the_screens_of_the_site_cost_what_the_readme_says(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let welcome = plant(Kind::Page, &people.editor, "Welcome", Status::Publish, moment(THEN)).await?;
    let news = plant(Kind::Page, &people.editor, "News", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Ada").await;
    let form = format!("/admin/pages/{}/edit", welcome.id);
    let statements = Statements::listen();
    let they_cost = async || {
        // The form of a page asks for its template beside what it asks for without a theme.
        for (screen, expected) in [(READING, 5), (THEME, 3), (form.as_str(), 7)] {
            statements.take();
            page(&app, &session, screen).await;
            let asked = statements.take();
            assert_eq!(asked.len(), expected, "{screen}: {asked:#?}");
        }
    };
    they_cost().await;
    put_first(&app, &session, welcome.id, Some(news.id))
        .await
        .assert_redirect_to(READING);
    they_cost().await;

    let saved_with = async |template: &str| {
        statements.take();
        choose(&app, &session, &form, template).await.assert_redirect_to(&form);

        statements.take().len()
    };
    let as_it_was = saved_with("default").await;
    assert_eq!(
        saved_with("wide.html").await,
        as_it_was + 2,
        "the template, and the mark"
    );

    Ok(())
}

/// Who a page is for and what it is: the lines of the probe that say so.
fn is(html: &str) -> (&str, &str) {
    (line(html, "taken"), line(html, "here"))
}

#[laravel::test(app = create)]
async fn a_page_can_be_the_front_page_and_another_one_has_the_posts(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let welcome = plant(Kind::Page, &people.editor, "Welcome", Status::Publish, moment(THEN)).await?;
    let news = plant(Kind::Page, &people.editor, "News", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Ada").await;

    let screen = options(&app, &session, READING).await;
    assert_eq!(screen["values"]["front"], "posts");
    assert_eq!(screen["values"]["posts_per_page"], "10");
    assert_eq!(
        offered(&screen, "front_page"),
        [
            (news.id.to_string(), "News".to_owned()),
            (welcome.id.to_string(), "Welcome".to_owned())
        ]
    );
    assert_eq!(is(&html(&app, "/").await), ("front-page", "home | Latest posts | /"));
    assert_eq!(
        line(&html(&app, "/welcome").await, "here"),
        "entry | Welcome | /welcome"
    );

    put_first(&app, &session, welcome.id, Some(news.id))
        .await
        .assert_redirect_to(READING);
    let front = html(&app, "/").await;
    assert_eq!(is(&front), ("front-page", "home | Welcome | /"));
    assert!(
        line(&front, "entry").ends_with(" | page | welcome | Welcome | / | Eve"),
        "{front}"
    );
    assert!(
        said(&front, "listed").is_empty(),
        "a page at the front lists nothing by itself"
    );
    let posts = html(&app, "/news").await;
    assert_eq!(is(&posts), ("index", "posts | News | /news"));
    assert_eq!(said(&posts, "listed").len(), 1);
    assert_eq!(
        line(&posts, "site").split(" | ").nth(3),
        Some("/news"),
        "where the posts are"
    );
    // The page is at the front and nowhere else.
    app.get("/welcome")
        .await
        .assert_status(301)
        .assert_header("location", "/");
    // What links to it links to the front.
    assert!(said(&posts, "menu").contains(&"Welcome > / 0"), "{posts}");
    assert!(
        said(&posts, "menu").contains(&"News > /news current active 0"),
        "{posts}"
    );

    // The form shows what was chosen, with the chosen page first.
    let screen = options(&app, &session, READING).await;
    assert_eq!(screen["values"]["front"], "page");
    assert_eq!(screen["values"]["front_page"], welcome.id.to_string());
    assert_eq!(offered(&screen, "front_page")[0].1, "Welcome");
    assert_eq!(offered(&screen, "posts_page")[0].1, "News");

    // And back.
    let latest = [("front", "posts"), ("posts_per_page", "10")];
    set(&app, &session, READING, &latest).await.assert_redirect_to(READING);
    assert_eq!(is(&html(&app, "/").await), ("front-page", "home | Latest posts | /"));
    assert_eq!(line(&html(&app, "/news").await, "here"), "entry | News | /news");
    let screen = options(&app, &session, READING).await;
    assert_eq!(
        screen["values"]["front_page"], "",
        "which page it was is forgotten, as in WordPress"
    );

    Ok(())
}

/// A program that sets a site up does the same, and what somebody has chosen beside it stays.
#[laravel::test(app = create)]
async fn a_program_chooses_the_front_page(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let welcome = plant(Kind::Page, &people.editor, "Welcome", Status::Publish, moment(THEN)).await?;
    let news = plant(Kind::Page, &people.editor, "News", Status::Publish, moment(THEN)).await?;
    let latest = ("front-page", "home | Latest posts | /");
    assert_eq!(is(&html(&app, "/").await), latest, "a page that is kept");

    choose_front_page(Some(welcome.id), Some(news.id)).await?;
    assert_eq!(line(&html(&app, "/").await, "here"), "home | Welcome | /");
    assert_eq!(line(&html(&app, "/news").await, "here"), "posts | News | /news");

    let session = enter(&app, "Ada").await;
    let three = [
        ("front", "page"),
        ("front_page", &*news.id.to_string()),
        ("posts_page", ""),
        ("posts_per_page", "3"),
    ];
    set(&app, &session, READING, &three).await.assert_redirect_to(READING);
    choose_front_page(None, None).await?;
    assert_eq!(is(&html(&app, "/").await), latest);
    let screen = options(&app, &session, READING).await;
    assert_eq!(screen["values"]["posts_per_page"], "3");

    Ok(())
}

#[laravel::test(app = create)]
async fn without_a_page_for_them_the_posts_have_none(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let welcome = plant(Kind::Page, &people.editor, "Welcome", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Ada").await;
    put_first(&app, &session, welcome.id, None)
        .await
        .assert_redirect_to(READING);

    let post = html(&app, "/blog/hello").await;
    assert_eq!(line(&post, "site").split(" | ").nth(3), Some(""));
    assert!(said(&post, "crumb").is_empty(), "{post}");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_front_page_that_is_taken_back_leaves_the_latest_posts_there(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    plant(Kind::Post, &people.author, "Hello", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Ada").await;
    let latest = ("front-page", "home | Latest posts | /");
    for (name, goes) in [
        ("Draft", "draft"),
        ("Trash", "trash"),
        ("Gone", "gone"),
        ("Planned", "planned"),
    ] {
        let front = plant(Kind::Page, &people.editor, name, Status::Publish, moment(THEN)).await?;
        put_first(&app, &session, front.id, None)
            .await
            .assert_redirect_to(READING);
        assert_eq!(line(&html(&app, "/").await, "here"), format!("home | {name} | /"));
        let mut front = stored(front.id).await?.expect("it is there");
        match goes {
            "draft" => {
                laravel::model::update!(front { status: Status::Draft }).await?;
            }
            "trash" => {
                laravel::model::update!(front { status: Status::Trash }).await?;
            }
            "planned" => {
                laravel::model::update!(front {
                    published_at: moment("2999-01-01T00:00:00Z")
                })
                .await?;
            }
            _ => {
                front.delete().await?;
            }
        }
        assert_eq!(is(&html(&app, "/").await), latest, "{goes}");
        // The screen can be saved as it is, and says which page it was while there is one.
        let screen = options(&app, &session, READING).await;
        assert_eq!(screen["values"]["front"], "page", "{goes}");
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn the_screen_takes_only_what_the_site_can_show(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let welcome = plant(Kind::Page, &people.editor, "Welcome", Status::Publish, moment(THEN)).await?;
    let draft = plant(Kind::Page, &people.editor, "Draft", Status::Draft, moment(THEN)).await?;
    let post = plant(Kind::Post, &people.editor, "A post", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Ada").await;
    let before = changes().await?;

    for (page, posts, wrong) in [
        (welcome.id, Some(welcome.id), "posts_page"),
        (draft.id, None, "front_page"),
        (post.id, None, "front_page"),
        (987_654, None, "front_page"),
        (welcome.id, Some(draft.id), "posts_page"),
    ] {
        let refused = put_first(&app, &session, page, posts).await;
        let errors = errors(&app, &refused, READING).await;
        assert!(errors[wrong].is_string(), "{page} {posts:?}: {errors}");
    }
    for many in ["0", "101", "-3", "ten", ""] {
        let refused = set(&app, &session, READING, &[("front", "posts"), ("posts_per_page", many)]).await;
        let errors = errors(&app, &refused, READING).await;
        assert!(errors["posts_per_page"].is_string(), "{many}: {errors}");
    }
    let refused = set(
        &app,
        &session,
        READING,
        &[("front", "page"), ("front_page", ""), ("posts_per_page", "10")],
    )
    .await;
    assert!(errors(&app, &refused, READING).await["front_page"].is_string());
    assert_eq!(
        changes().await?,
        before,
        "nothing was saved, and no page is drawn again"
    );
    assert_eq!(line(&html(&app, "/").await, "here"), "home | Latest posts | /");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_list_has_as_many_posts_as_was_chosen(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    for name in ["One", "Two", "Three"] {
        plant(Kind::Post, &people.author, name, Status::Publish, moment(THEN)).await?;
    }
    let session = enter(&app, "Ada").await;
    assert_eq!(said(&html(&app, "/").await, "listed").len(), 3);
    app.get("/?page=2").await.assert_not_found();

    set(&app, &session, READING, &[("front", "posts"), ("posts_per_page", "2")])
        .await
        .assert_redirect_to(READING);
    let first = html(&app, "/").await;
    assert_eq!(said(&first, "listed").len(), 2);
    assert_eq!(line(&first, "pagination"), "1 of 2, 3 in all |  | /?page=2 | 1* 2");
    assert_eq!(said(&html(&app, "/?page=2").await, "listed").len(), 1);
    // A feed isn't a list of the site: it has its ten posts.
    let feed = app.get("/feed").await.text();
    assert_eq!(feed.matches("<item>").count(), 3, "{feed}");

    Ok(())
}

#[laravel::test(app = create)]
async fn a_page_is_found_by_its_name_and_says_where_it_stands(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = plant(Kind::Page, &people.editor, "About", Status::Publish, moment(THEN)).await?;
    let team = common::types::under(Kind::Page, &people.editor, "Our team", Some(about.id)).await?;
    plant(Kind::Page, &people.editor, "Team drafts", Status::Draft, moment(THEN)).await?;
    plant(Kind::Page, &people.editor, "100% ours", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Ada").await;
    put_first(&app, &session, about.id, None)
        .await
        .assert_redirect_to(READING);

    let search = async |typed: &str| {
        let screen = options(&app, &session, &format!("{READING}?lookup=front_page&s={typed}")).await;
        let named = offered(&screen, "front_page").into_iter().map(|(_, name)| name);

        named.collect::<Vec<_>>()
    };
    assert_eq!(
        search("team").await,
        ["About", "Our team (/about/our-team)"],
        "the chosen one is always there"
    );
    assert_eq!(search("%25").await, ["About", "100% ours"], "a sign is a sign");
    assert_eq!(search("nowhere").await, ["About"]);
    let others = options(&app, &session, &format!("{READING}?lookup=front_page&s=team")).await;
    assert_eq!(offered(&others, "posts_page").len(), 3, "the other field offers all");
    assert!(team.id > 0);

    Ok(())
}

#[laravel::test(app = create)]
async fn only_who_may_sees_the_screens(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Eve").await;
    for screen in [READING, THEME] {
        assert_eq!(visit(&app, &session, screen).await.status(), 403, "{screen}");
        let answered = app
            .put(screen)
            .with_cookies_from(&session)
            .form([("values[posts_per_page]", "3"), ("values[site_title]", "Mine")])
            .await;
        assert_eq!(answered.status(), 403, "{screen}");
        app.get(screen).await.assert_redirect();
    }
    let rows: u64 = db::table("content_settings").count().await?;
    assert_eq!(rows, 0);
    assert!(Entry::query().count().await? == 0);

    Ok(())
}

/// What the probe says of the settings of its theme, with a text of several lines in one.
fn theme_of(html: &str) -> String {
    line(&html.replace("<br>\n", "<br>"), "theme").to_owned()
}

/// What is chosen under Appearance > Theme in these tests, each by the name of its field.
const CHOSEN: [(&str, &str); 10] = [
    ("site_title", "Mill & Sons"),
    ("tagline", "Flour since 1871"),
    ("logo", "12"),
    ("icon", "11"),
    ("theme_phone", "01392 <b>1871</b>"),
    ("theme_address", "1 Mill Lane\nExeter\n\n<script>alert(1)</script>"),
    ("theme_letters", "serif"),
    ("theme_show_author", ""),
    ("theme_accent", "#1D4ED8"),
    ("theme_banner", "12"),
];

#[laravel::test(app = create)]
async fn the_site_has_its_name_its_logo_and_the_settings_of_its_theme(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;

    let screen = options(&app, &session, THEME).await;
    let groups: Vec<&Value> = screen["groups"]
        .as_array()
        .expect("groups")
        .iter()
        .map(|group| &group["title"])
        .collect();
    assert_eq!(groups, ["Your site", "Probe"]);
    // Nothing is chosen, and each field shows what the site goes by.
    assert!(
        field(&screen, "site_title")["help"]
            .as_str()
            .expect("a help")
            .ends_with("the name of the application: Laravel")
    );
    for (key, kind, initial) in [
        ("theme_phone", "text", ""),
        ("theme_address", "textarea", "12 Mill Lane\n<Exeter>"),
        ("theme_letters", "select", "plain"),
        ("theme_show_author", "checkbox", "1"),
        ("theme_accent", "color", "#7a3b12"),
        ("theme_banner", "attachment", ""),
    ] {
        let field = field(&screen, key);
        assert_eq!(field["type"], kind, "{field:#}");
        assert_eq!(screen["values"][key], initial, "{key}");
    }
    let before = html(&app, "/").await;
    assert_eq!(
        line(&before, "site"),
        format!("Laravel |  | / | / | /feed | {} | true", laravel::now().strftime("%Y"))
    );
    assert_eq!(
        theme_of(&before),
        " | 12 Mill Lane<br>&lt;Exeter&gt; | plain | true | #7a3b12 | true"
    );
    assert!(before.contains("--accent:#7a3b12"), "{before}");

    set(&app, &session, THEME, &CHOSEN).await.assert_redirect_to(THEME);
    let after = html(&app, "/").await;
    assert_eq!(
        line(&after, "site"),
        format!(
            "Mill &amp; Sons | Flour since 1871 | / | / | /feed | {} | false",
            laravel::now().strftime("%Y")
        )
    );
    assert_eq!(
        theme_of(&after),
        "01392 &lt;b&gt;1871&lt;/b&gt; | 1 Mill Lane<br>Exeter<br><br>&lt;script&gt;alert(1)&lt;/script&gt; | serif | false \
         | #1d4ed8 | false"
    );
    assert!(after.contains("--accent:#1d4ed8"), "{after}");
    assert!(
        after.contains("<title>Mill &amp; Sons \u{2013} Flour since 1871</title>"),
        "{after}"
    );
    assert!(
        after.contains("rel=\"icon\" href=\"https://www.example.com/kept/hills.png\""),
        "{after}"
    );

    // The screen shows what was chosen.
    let screen = options(&app, &session, THEME).await;
    for (key, chosen) in CHOSEN {
        let shown = screen["values"][key].as_str().unwrap_or_default();
        assert!(shown.eq_ignore_ascii_case(chosen), "{key}: {}", screen["values"]);
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn what_was_left_as_the_theme_has_it_follows_the_theme(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let as_it_is = [
        ("theme_address", "12 Mill Lane\n<Exeter>"),
        ("theme_letters", "plain"),
        ("theme_show_author", "1"),
        ("theme_accent", "#7A3B12"),
        ("theme_phone", "1"),
    ];
    let saved = set(&app, &session, THEME, &as_it_is).await;
    assert_eq!(errors(&app, &saved, THEME).await, json!({}));

    let kept: Option<String> = db::table("content_settings").value("theme").await?;
    let kept: Value = serde_json::from_str(&kept.expect("a text"))?;
    assert_eq!(kept, json!({ "phone": "1" }), "only what differs is kept");

    Ok(())
}

#[laravel::test(app = create)]
async fn what_is_no_colour_and_no_picture_is_refused(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let valid = [("theme_letters", "plain"), ("theme_accent", "#123456")];
    let before = changes().await?;
    for (key, value) in [
        ("theme_accent", "red"),
        ("theme_accent", "#fff"),
        ("theme_accent", "red}</s"),
        ("theme_accent", ""),
        ("theme_letters", "gothic"),
        ("theme_banner", "987654"),
        ("logo", &PAPER.to_string()),
    ] {
        let mut sent = valid.to_vec();
        sent.retain(|(valid, _)| *valid != key);
        sent.push((key, value));
        let refused = set(&app, &session, THEME, &sent).await;
        let errors = errors(&app, &refused, THEME).await;
        assert!(errors[key].is_string(), "{key} {value}: {errors}");
    }
    assert_eq!(changes().await?, before);

    // What something else wrote into the table is not taken over either.
    let planted = json!({
        "accent": "red}</style><script>alert(1)</script>",
        "letters": "\"><script>",
        "banner": "x",
        "show_author": "maybe",
    });
    db::table("content_settings")
        .insert(values! { id: 1_i64, discourages_search_engines: false, theme: planted.to_string() })
        .await?;
    otwdesign_content::redraw_pages().await?;
    let front = html(&app, "/").await;
    assert_eq!(
        theme_of(&front),
        " | 12 Mill Lane<br>&lt;Exeter&gt; | plain | true | #7a3b12 | true"
    );
    assert!(!front.contains("alert(1)"), "{front}");
    // Nor what is no list of settings at all.
    for broken in ["", "{", "[1,2]", "{\"accent\":1}", "null"] {
        db::table("content_settings").update(values! { theme: broken }).await?;
        otwdesign_content::redraw_pages().await?;
        assert!(html(&app, "/").await.contains("--accent:#7a3b12"), "{broken}");
        assert_eq!(
            options(&app, &session, THEME).await["values"]["theme_accent"],
            "#7a3b12",
            "{broken}"
        );
    }

    Ok(())
}

#[laravel::test(app = create)]
async fn a_picture_that_visitors_may_not_see_is_not_shown(app: Application) -> laravel::Result<()> {
    people().await?;
    let session = enter(&app, "Ada").await;
    let (secret, hills) = (SECRET.to_string(), HILLS.to_string());
    let chosen = [
        ("logo", secret.as_str()),
        ("icon", &secret),
        ("theme_banner", &secret),
        ("theme_letters", "plain"),
        ("theme_accent", "#123456"),
    ];
    set(&app, &session, THEME, &chosen).await.assert_redirect_to(THEME);
    let front = html(&app, "/").await;
    assert!(
        line(&front, "site").ends_with(" | true") && theme_of(&front).ends_with(" | true"),
        "{front}"
    );
    assert!(!front.contains("secret"), "{front}");

    let chosen = [
        ("logo", hills.as_str()),
        ("theme_letters", "plain"),
        ("theme_accent", "#123456"),
    ];
    set(&app, &session, THEME, &chosen).await.assert_redirect_to(THEME);
    assert!(line(&html(&app, "/").await, "site").ends_with(" | false"));

    Ok(())
}

/// What was chosen for a theme is there again when the site comes back to it, and what belongs to the site stays whatever draws it.
#[laravel::test]
async fn what_was_chosen_outlives_a_change_of_the_theme() -> laravel::Result<()> {
    let by = |theme| otwdesign_content::service_provider().theme(theme);
    let has = |app| with_files(as_visitors_see_it(app));
    with_any_host("content_site_two_themes", by(probe()), has, async |one| {
        people().await?;
        let session = enter(one, "Ada").await;
        set(one, &session, THEME, &CHOSEN).await.assert_redirect_to(THEME);

        let two = another_host(one, by(begun()), has);
        two.scope(async || {
            let session = enter(&two, "Ada").await;
            let screen = options(&two, &session, THEME).await;
            assert_eq!(screen["values"]["site_title"], "Mill & Sons");
            // Both have a setting of this name, and a colour is a colour.
            assert_eq!(screen["values"]["theme_accent"], "#1d4ed8");
            assert_eq!(screen["values"]["theme_phone"], Value::Null);
            let front = html(&two, "/").await;
            assert!(
                front.contains("<a class=\"title\" href=\"/\">Mill &amp; Sons</a>"),
                "{front}"
            );
            let chosen = [("site_title", "Mill & Daughters"), ("theme_accent", "#00ff00")];
            set(&two, &session, THEME, &chosen).await.assert_redirect_to(THEME);

            Ok::<_, laravel::Error>(())
        })
        .await?;

        let front = html(one, "/").await;
        assert!(line(&front, "site").starts_with("Mill &amp; Daughters | "), "{front}");
        assert!(theme_of(&front).starts_with("01392 "), "{front}");
        assert!(
            theme_of(&front).ends_with(" | serif | false | #00ff00 | false"),
            "{front}"
        );

        Ok(())
    })
    .await
}

/// The box on the form of a page, as the page's form names it.
const BOX: &str = "box-content_template";

/// Saves the page at `form` as it is, with `template` chosen in the box.
async fn choose(app: &Application, session: &TestResponse, form: &str, template: &str) -> TestResponse {
    let drawn = page(app, session, form).await;
    let mut values = drawn["values"].clone();
    values[BOX] = json!(json!({ "template": template }).to_string());

    app.put(form)
        .json(json!({ "values": values, "seen": drawn["seen"] }))
        .header("accept", "text/html")
        .header("x-inertia", "true")
        .with_cookies_from(session)
        .await
}

#[laravel::test(app = create)]
async fn a_page_is_drawn_with_the_template_that_was_chosen_for_it(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = plant(Kind::Page, &people.editor, "About", Status::Publish, moment(THEN)).await?;
    let post = plant(Kind::Post, &people.editor, "Hello", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Eve").await;
    let form = format!("/admin/pages/{}/edit", about.id);

    // Only a page has the box.
    let drawn = page(&app, &session, &form).await;
    let the_box = drawn["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .find(|field| field["key"] == BOX);
    let the_box = the_box.unwrap_or_else(|| panic!("the box: {:#}", drawn["fields"]));
    assert_eq!(the_box["label"], "Template");
    let choices = &the_box["fields"][0]["options"];
    assert_eq!(
        *choices,
        json!([["default", "Default template"], ["wide.html", "Full width"]]),
        "{the_box:#}"
    );
    let on_a_post = page(&app, &session, &format!("/admin/posts/{}/edit", post.id)).await;
    assert!(!on_a_post.to_string().contains(BOX));
    assert_eq!(line(&html(&app, "/about").await, "taken"), "page");

    // Nothing else of the page is changed.
    choose(&app, &session, &form, "wide.html")
        .await
        .assert_redirect_to(&form);
    let wide = html(&app, "/about").await;
    assert_eq!(line(&wide, "taken"), "wide");
    assert!(
        wide.contains("class=\"entry type-page slug-about template-wide\""),
        "{wide}"
    );

    // One that the theme doesn't have any more is none, and comes back with the theme that has it.
    db::table("content_templates")
        .update(values! { template: "gone.html" })
        .await?;
    otwdesign_content::redraw_pages().await?;
    assert_eq!(line(&html(&app, "/about").await, "taken"), "page");

    // Its form shows the default one then, and is saved as it is.
    choose(&app, &session, &form, "default").await.assert_redirect_to(&form);
    assert_eq!(db::table("content_templates").count().await?, 0);
    // A file of the theme that isn't on the list can't be chosen.
    for other in ["404.html", "../../.env", "index.html"] {
        let refused = choose(&app, &session, &form, other).await;
        let errors = errors(&app, &refused, &form).await;
        assert!(errors[format!("{BOX}-template")].is_string(), "{other}: {errors}");
    }

    // It goes with the page.
    choose(&app, &session, &form, "wide.html")
        .await
        .assert_redirect_to(&form);
    assert_eq!(db::table("content_templates").count().await?, 1);
    stored(about.id).await?.expect("the page").delete().await?;
    assert_eq!(db::table("content_templates").count().await?, 0);

    Ok(())
}

#[laravel::test(app = with_the_first_theme)]
async fn a_theme_without_templates_for_pages_has_no_box(app: Application) -> laravel::Result<()> {
    let people = people().await?;
    let about = plant(Kind::Page, &people.editor, "About", Status::Publish, moment(THEN)).await?;
    let session = enter(&app, "Eve").await;
    let form = page(&app, &session, &format!("/admin/pages/{}/edit", about.id)).await;
    assert!(!form.to_string().contains(BOX), "{form:#}");

    Ok(())
}

fn with_the_first_theme() -> Application {
    drawn_by(begun()).create()
}
