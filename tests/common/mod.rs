//! A host application for the tests: its own users table, the admin, and this package.
#![allow(dead_code)]

use std::collections::BTreeMap;

use laravel::auth::{Authenticatable, RememberToken};
use laravel::db::{Builder, Condition, Order};
use laravel::foundation::ApplicationBuilder;
use laravel::hash::PasswordHash;
use laravel::http::middleware::LimitBody;
use laravel::model::{self, create, model, update};
use laravel::prelude::*;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::view::Html;
use otwdesign_admin::{AdminUser, NewUser, RegistersAdmin, Resource, UserChanges, UserColumn, Values};
use otwdesign_content::{ContentServiceProvider, Entries, Entry, Kind, Status, Terms, find_published};
use serde_json::Value;
use spatie_permission::{HasRoles, PermissionRegistrar};

pub mod customer;
pub mod log;
pub mod menus;
pub mod pictures;
pub mod proxy;
pub mod reading;
pub mod searching;
pub mod server;
pub mod site;
pub mod types;

laravel::db::migrations!(pub fn migrations = "tests/migrations");

pub const PASSWORD: &str = "correct-horse-battery";

#[model(table = "accounts")]
#[derive(Authenticatable)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub email: String,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    /// The application's own mark, which neither the admin nor this package reads.
    pub staff: bool,
}

impl AdminUser for Account {
    fn admin_name(&self) -> String {
        self.name.clone()
    }

    fn admin_email(&self) -> String {
        self.email.clone()
    }

    async fn admin_create(new: NewUser) -> laravel::Result<Self> {
        create!(Account {
            name: new.name,
            email: new.email,
            password: new.password,
            staff: false,
        })
        .await
    }

    async fn admin_update(mut self, changes: UserChanges) -> laravel::Result<()> {
        update!(self {
            name: changes.name,
            email: changes.email
        })
        .await?;
        if let Some(password) = changes.password {
            update!(self { password: password }).await?;
        }

        Ok(())
    }

    async fn admin_delete(self) -> laravel::Result<()> {
        self.delete().await
    }

    fn admin_users() -> Builder<Self> {
        Self::query()
    }

    fn admin_search(search: &str) -> Option<Condition> {
        Some(Self::name.contains(search) | Self::email.contains(search))
    }

    fn admin_order(column: UserColumn, descending: bool) -> Option<Order> {
        Some(match (column, descending) {
            (UserColumn::Name, false) => Self::name.asc(),
            (UserColumn::Name, true) => Self::name.desc(),
            (UserColumn::Email, false) => Self::email.asc(),
            (UserColumn::Email, true) => Self::email.desc(),
        })
    }
}

/// An account with the role `role`, or with none when `role` is empty. The roles and the
/// capabilities are installed first, as `admin:install` does it.
pub async fn account_as(name: &str, role: &str) -> laravel::Result<Account> {
    otwdesign_admin::install().await?;
    let account = create!(Account {
        name: name,
        email: format!("{}@example.test", name.to_lowercase()),
        password: PASSWORD,
        staff: false,
    })
    .await?;
    if !role.is_empty() {
        account.assign_role(role).await?;
    }

    Ok(account)
}

/// The account named `name`.
pub async fn named(name: &str) -> laravel::Result<Account> {
    Ok(Account::query()
        .filter(Account::name.eq(name))
        .first()
        .await?
        .unwrap_or_else(|| panic!("no account named {name}")))
}

/// One account of each of WordPress's roles, named for its role, and their sessions.
pub struct People {
    pub administrator: Account,
    pub editor: Account,
    pub author: Account,
    pub contributor: Account,
    pub subscriber: Account,
}

pub async fn people() -> laravel::Result<People> {
    Ok(People {
        administrator: account_as("Ada", "administrator").await?,
        editor: account_as("Eve", "editor").await?,
        author: account_as("Art", "author").await?,
        contributor: account_as("Cy", "contributor").await?,
        subscriber: account_as("Sue", "subscriber").await?,
    })
}

/// A role named `name` that holds `capabilities`, made through Spatie as an application would.
pub async fn role_with(name: &str, capabilities: &[&str]) -> laravel::Result<()> {
    otwdesign_admin::install().await?;
    let registrar = laravel::resolve::<PermissionRegistrar>().await?;
    let role = registrar.find_or_create_role(name, "web", None).await?;
    registrar
        .role(&role)
        .await?
        .give_permissions_to(capabilities.iter().copied())
        .await
}

/// The names of the permissions the role `name` holds.
pub async fn held_by_role(name: &str) -> laravel::Result<Vec<String>> {
    let registrar = laravel::resolve::<PermissionRegistrar>().await?;
    let role = registrar.find_role(name, "web", None).await?;
    let held = registrar.role(&role).await?.permissions().await?;

    Ok(held.iter().map(|permission| permission.name.clone()).collect())
}

/// The database the tests run on: SQLite in memory, or the server that
/// `CONTENT_TEST_DATABASE_URL` names, such as `mysql://root@127.0.0.1:33069/content_tests`. On a
/// server, the framework gives each running test a copy of that database of its own.
pub fn database() -> (String, String) {
    match std::env::var("CONTENT_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => {
            let connection = match url.split("://").next().unwrap_or_default() {
                "postgresql" => "postgres",
                scheme => scheme,
            };
            (connection.to_owned(), url)
        }
        _ => ("sqlite".to_owned(), "sqlite::memory:".to_owned()),
    }
}

/// Which database the tests run on: `sqlite`, `postgres`, `mysql` or `mariadb`.
pub fn driver() -> String {
    database().0
}

/// What a form sends, as the handler reads it.
#[laravel::input]
pub struct Sent {
    values: Option<BTreeMap<String, Option<String>>>,
}

/// Runs `$do` with the resource of the screen `$slug` as `$screen`.
macro_rules! with_screen {
    ($slug:expr, $screen:ident => $do:expr) => {
        match $slug {
            "posts" => {
                let $screen = Entries::<Account>::posts();
                $do
            }
            "pages" => {
                let $screen = Entries::<Account>::pages();
                $do
            }
            "categories" => {
                let $screen = Terms::<Account>::categories();
                $do
            }
            "tags" => {
                let $screen = Terms::<Account>::tags();
                $do
            }
            _ => laravel::abort!(404),
        }
    };
}

fn sent(request: &Request) -> laravel::Result<Values> {
    let sent = request.parse::<Sent>()?;

    Ok(sent
        .values
        .unwrap_or_default()
        .into_iter()
        .map(|(key, value)| (key, value.unwrap_or_default()))
        .collect())
}

/// `POST {admin}/direct/{screen}`: hands what was sent straight to the resource's `create`,
/// past everything the admin checks of a form first. It is how the tests ask the resource's
/// own rules, with nothing in front of them.
async fn direct_create(Params(slug): Params<String>, request: Request) -> laravel::Result<String> {
    let values = sent(&request)?;

    Ok(
        match with_screen!(&*slug, screen => screen.create(&request, &values).await?) {
            Ok(id) => format!("added {id}"),
            Err(invalid) => format!("refused {invalid:?}"),
        },
    )
}

/// `PUT {admin}/direct/{screen}/{id}`: the same for the resource's `update`.
async fn direct_update(Params((slug, id)): Params<(String, String)>, request: Request) -> laravel::Result<String> {
    let values = sent(&request)?;

    Ok(
        match with_screen!(&*slug, screen => screen.update(&request, &id, &values).await?) {
            Some(Ok(())) => "saved".to_owned(),
            Some(Err(invalid)) => format!("refused {invalid:?}"),
            None => "gone".to_owned(),
        },
    )
}

/// `GET {admin}/direct/{screen}/choice/{key}`: the resource's own answer to the admin's
/// question whether a value sent for the lookup `key` is one to take on to its change.
async fn direct_choice(Params((slug, key)): Params<(String, String)>, request: Request) -> laravel::Result<String> {
    let allowed = with_screen!(&*slug, screen => screen.allows_choice(&request, None, &key, "1").await?);

    Ok(if allowed { "yes" } else { "no" }.to_owned())
}

/// What the bulk controls send.
#[laravel::input]
pub struct Ticked {
    action: Option<String>,
    ids: Option<Vec<String>>,
}

/// `POST {admin}/direct/{screen}/bulk`: the same for the resource's `bulk`, past the admin's own
/// look at the action and at who may run it.
async fn direct_bulk(Params(slug): Params<String>, request: Request) -> laravel::Result<String> {
    let ticked = request.parse::<Ticked>()?;
    let (action, ids) = (ticked.action.unwrap_or_default(), ticked.ids.unwrap_or_default());
    let notice = with_screen!(&*slug, screen => screen.bulk(&request, &action, &ids).await?);

    Ok(format!("{notice:?}"))
}

/// A host with a database, its users, the admin and this package.
pub fn bare() -> ApplicationBuilder {
    host(None, otwdesign_content::service_provider())
}

/// The same host with what it says of this package.
pub fn with(content: ContentServiceProvider<Account>) -> ApplicationBuilder {
    host(None, content)
}

/// The same host, whose admin reads requests of up to eight megabytes where the framework
/// reads two: room for a body of half a million characters in any script.
pub fn roomy() -> Application {
    host(Some(8), otwdesign_content::service_provider()).create()
}

/// The site's page of a post, as an application writes one: what the public reaches, and what draws it.
pub async fn blog(Params(slug): Params<String>) -> laravel::Result<Html> {
    match find_published(Kind::Post, &slug).await? {
        Some(post) => show(post).await,
        None => laravel::abort!(404),
    }
}

pub async fn about(Params(slug): Params<String>) -> laravel::Result<Html> {
    match find_published(Kind::Page, &slug).await? {
        Some(page) => show(page).await,
        None => laravel::abort!(404),
    }
}

pub async fn show(entry: Entry) -> laravel::Result<Html> {
    Ok(Html::raw(format!(
        "<h1>{}</h1><p>{}</p>{}",
        entry.title, entry.excerpt, entry.body
    )))
}

/// The host whose site shows its posts and its pages, and hands `content` over. A blank address is none.
pub fn seen_at(post: &str, page: &str, content: ContentServiceProvider<Account>) -> ApplicationBuilder {
    host(None, content)
        .with_env("CONTENT_POST_ADDRESS", post)
        .with_env("CONTENT_PAGE_ADDRESS", page)
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/blog/{slug}", blog);
                route.get("/{slug}", about);
            });
        })
}

/// The same with both pages handed over, on the host the admin is on.
pub fn on_site() -> ApplicationBuilder {
    seen_at(
        "/blog/{slug}",
        "/{slug}",
        otwdesign_content::service_provider()
            .previews(Kind::Post, show)
            .previews(Kind::Page, show),
    )
}

fn host(megabytes: Option<usize>, content: ContentServiceProvider<Account>) -> ApplicationBuilder {
    let (connection, url) = database();

    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", &connection)
        .with_env("DATABASE_URL", &url)
        .with_migrations(migrations())
        .refresh_database()
        .with_auth(|auth, _| {
            auth.session::<model::Users<Account>>();
        })
        .with_providers(move |providers| {
            let admin = otwdesign_admin::service_provider::<Account>();
            match megabytes {
                Some(megabytes) => providers.add(admin.middleware(LimitBody::megabytes(megabytes))),
                None => providers.add(admin),
            };
            providers.add(content);
        })
        .with_services(|app| {
            app.admin().routes(|route| {
                route.post("/direct/{screen}", direct_create);
                route.put("/direct/{screen}/{id}", direct_update);
                route.post("/direct/{screen}/bulk", direct_bulk);
                route.get("/direct/{screen}/choice/{key}", direct_choice);
            });
        })
}

pub fn create() -> Application {
    bare().create()
}

/// Signs in at the admin and returns the response whose cookies carry the session.
pub async fn enter(app: &Application, name: &str) -> TestResponse {
    let entered = app
        .post("/admin/login")
        .form([
            ("email", format!("{}@example.test", name.to_lowercase())),
            ("password", PASSWORD.to_owned()),
        ])
        .await;
    entered.assert_redirect();

    entered
}

/// The asset version an Inertia client of the admin sends, read from a first visit.
pub async fn admin_version(app: &Application) -> String {
    let first = app.get("/admin/login").await;
    first.assert_ok();
    let html = first.text();
    let start = html.find("\"version\":\"").expect("the page object carries a version") + 11;
    let end = html[start..].find('"').unwrap() + start;

    html[start..end].replace("\\/", "/")
}

/// An admin page as the Inertia client receives it, whatever its status.
pub async fn visit(app: &Application, session: &TestResponse, path: &str) -> TestResponse {
    let version = admin_version(app).await;

    app.get(path)
        .header("x-inertia", "true")
        .header("x-inertia-version", &version)
        .with_cookies_from(session)
        .await
}

/// An admin page's props.
pub async fn page(app: &Application, session: &TestResponse, path: &str) -> Value {
    let response = visit(app, session, path).await;
    response.assert_ok();

    response.json()["props"].clone()
}

/// A form's fields as the admin's page sends them: `title` goes as `values[title]`.
pub fn form(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(key, value)| (format!("values[{key}]"), (*value).to_owned()))
        .collect()
}

/// Adds an entry through the admin's add screen. `screen` is `posts` or `pages`.
pub async fn add(app: &Application, session: &TestResponse, screen: &str, pairs: &[(&str, &str)]) -> TestResponse {
    app.post(format!("/admin/{screen}"))
        .with_cookies_from(session)
        .form(form(pairs))
        .await
}

/// An entry that was added leads into its own form.
pub trait LeadsIntoItsForm {
    /// Fails unless the answer goes on to the form of an entry of `screen`.
    #[track_caller]
    fn assert_added(&self, screen: &str) -> &Self;
}

impl LeadsIntoItsForm for TestResponse {
    #[track_caller]
    fn assert_added(&self, screen: &str) -> &Self {
        self.assert_redirect();
        let to = self.header("location").unwrap_or_default().to_owned();
        let id = to
            .split_once(&format!("/admin/{screen}/"))
            .and_then(|(_, rest)| rest.strip_suffix("/edit"));
        assert!(
            id.is_some_and(|id| id.parse::<i64>().is_ok()),
            "it leads to {to}: {}",
            self.text()
        );

        self
    }
}

/// Saves an entry through the admin's edit screen, without saying what the form showed.
pub async fn save(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    id: i64,
    pairs: &[(&str, &str)],
) -> TestResponse {
    app.put(format!("/admin/{screen}/{id}/edit"))
        .with_cookies_from(session)
        .form(form(pairs))
        .await
}

/// Asks for the words of the version `which`.
pub async fn words(app: &Application, session: &TestResponse, screen: &str, id: i64, which: &str) -> TestResponse {
    app.get(format!("/admin/{screen}/{id}/revisions/{which}"))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await
}

/// Keeps what was typed into the form of the entry `id`, as the page does once a minute.
pub async fn typed(
    app: &Application,
    session: &TestResponse,
    screen: &str,
    id: i64,
    [title, body, excerpt]: [&str; 3],
) -> TestResponse {
    app.post(format!("/admin/{screen}/{id}/autosave"))
        .json(serde_json::json!({ "values": { "title": title, "body": body, "excerpt": excerpt } }))
        .header("accept", "application/json")
        .with_cookies_from(session)
        .await
}

/// Runs a bulk action on the entries `ids`, as the page asks for it.
pub async fn bulk(app: &Application, session: &TestResponse, screen: &str, action: &str, ids: &[i64]) -> TestResponse {
    let mut sent = vec![("action".to_owned(), action.to_owned())];
    sent.extend(ids.iter().map(|id| ("ids[]".to_owned(), id.to_string())));

    app.post(format!("/admin/{screen}/bulk"))
        .with_cookies_from(session)
        .header("x-inertia", "true")
        .header("x-inertia-version", admin_version(app).await)
        .form(sent)
        .await
}

/// What the page says of a change that came to nothing, where it stands, and the answer's status.
pub fn told_in_place(answered: &TestResponse) -> (u16, String) {
    let said: Value = answered.json();

    (
        answered.status().as_u16(),
        said["message"].as_str().unwrap_or_default().to_owned(),
    )
}

/// What the last action said, read from the page it sent the person to.
pub async fn notice(app: &Application, after: &TestResponse, path: &str) -> Value {
    page(app, after, path).await["admin"]["notice"].clone()
}

/// The errors a refused form goes back with.
pub async fn errors(app: &Application, refused: &TestResponse, path: &str) -> Value {
    page(app, refused, path).await["errors"].clone()
}

/// A moment, from its text: `2026-12-22T10:00:00Z`.
pub fn moment(text: &str) -> Timestamp {
    text.parse().expect("a moment in time")
}

/// An entry written straight to the table, as a fixture: `author` wrote it, it is `status`, and
/// its date is `at`.
pub async fn plant(kind: Kind, author: &Account, title: &str, status: Status, at: Timestamp) -> laravel::Result<Entry> {
    let slug: String = title
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();

    create!(Entry {
        kind: kind,
        title: title,
        slug: slug,
        body: format!("<p>{title}</p>"),
        excerpt: "",
        status: status,
        author_id: author.id,
        published_at: at,
        month: 0,
    })
    .await
}

/// The entry with the title `title`.
pub async fn titled(title: &str) -> laravel::Result<Entry> {
    Ok(Entry::query()
        .filter(Entry::title.eq(title))
        .first()
        .await?
        .unwrap_or_else(|| panic!("no entry titled {title}")))
}

/// The entry `id` as the table has it now, or `None` when it is gone.
pub async fn stored(id: i64) -> laravel::Result<Option<Entry>> {
    Entry::find(id).await
}

/// The titles of a list page's rows, in the order shown.
pub fn titles(props: &Value) -> Vec<String> {
    props["rows"]
        .as_array()
        .expect("a list has rows")
        .iter()
        .map(|row| row["cells"]["title"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// How many steps below the top each row stands, in the order shown.
pub fn levels(props: &Value) -> Vec<u64> {
    props["rows"]
        .as_array()
        .expect("a list has rows")
        .iter()
        .map(|row| row["level"].as_u64().unwrap_or_default())
        .collect()
}

/// The titles of the rows shown without a way into their edit screen.
pub fn locked(props: &Value) -> Vec<String> {
    those(props, |row| row["locked"] == true || row["closed"] == true)
}

/// The titles of the rows that have no box to tick: those on which none of the list's actions can be run.
pub fn unticked(props: &Value) -> Vec<String> {
    let actions = props["resource"]["bulk_actions"]
        .as_array()
        .expect("a list has actions");

    those(props, |row| {
        let without = row["without"].as_array().map(Vec::as_slice).unwrap_or_default();

        row["locked"] == true || row["again"] == true || actions.iter().all(|action| without.contains(&action["key"]))
    })
}

fn those(props: &Value, are: impl Fn(&Value) -> bool) -> Vec<String> {
    props["rows"]
        .as_array()
        .expect("a list has rows")
        .iter()
        .filter(|row| are(row))
        .map(|row| row["cells"]["title"].as_str().unwrap_or_default().to_owned())
        .collect()
}

/// The count each view shows, by the view's key.
pub fn counts(props: &Value) -> BTreeMap<String, u64> {
    props["resource"]["views"]
        .as_array()
        .expect("a list has views")
        .iter()
        .map(|view| {
            (
                view["key"].as_str().unwrap_or_default().to_owned(),
                view["count"].as_u64().unwrap_or_default(),
            )
        })
        .collect()
}

/// The text of one column of a list page's rows, in the order shown.
pub fn column(props: &Value, key: &str) -> Vec<String> {
    props["rows"]
        .as_array()
        .expect("a list has rows")
        .iter()
        .map(|row| match &row["cells"][key] {
            Value::String(text) => text.clone(),
            other => other.to_string(),
        })
        .collect()
}

/// The category or tag named `name` in Spatie's own table, by its key.
pub async fn term(kind: &str, name: &str) -> laravel::Result<i64> {
    let found: Vec<i64> = terms_called(kind, name).await?;
    assert_eq!(found.len(), 1, "one {kind} is named {name}: {found:?}");

    Ok(found[0])
}

/// The keys of every tag of the type `kind` whose English name is `name`.
pub async fn terms_called(kind: &str, name: &str) -> laravel::Result<Vec<i64>> {
    let tags: Vec<spatie_tags::Tag> = spatie_tags::Tags::<spatie_tags::Tag>::with_type(Some(kind))
        .get()
        .await?;

    Ok(tags
        .iter()
        .filter(|tag| tag.name.0["en"] == name)
        .map(|tag| tag.id)
        .collect())
}

/// The names of the tags the entry `id` carries, in their order.
pub async fn names_on(id: i64) -> laravel::Result<Vec<String>> {
    let mut names: Vec<String> = spatie_tags::Taggable::<spatie_tags::Tag>::for_model("content_entry", id)
        .tags()
        .get()
        .await?
        .into_iter()
        .filter(|tag| tag.r#type.as_deref() == Some("content_tag"))
        .filter_map(|tag| Some(tag.name.0["en"].as_str()?.to_owned()))
        .collect();
    names.sort();

    Ok(names)
}

/// The keys of what the entry `id` carries in Spatie's table, in the order of the keys.
pub async fn carried(id: i64) -> laravel::Result<Vec<i64>> {
    let mut tags: Vec<i64> = spatie_tags::Taggable::<spatie_tags::Tag>::for_model("content_entry", id)
        .tags()
        .get()
        .await?
        .iter()
        .map(|tag| tag.id)
        .collect();
    tags.sort_unstable();

    Ok(tags)
}

/// Adds a category through its screen, and returns its key.
pub async fn add_category(
    app: &Application,
    session: &TestResponse,
    name: &str,
    parent: Option<i64>,
) -> laravel::Result<i64> {
    let parent = parent.map(|parent| parent.to_string()).unwrap_or_default();
    let added = add(app, session, "categories", &[("name", name), ("parent", &parent)]).await;
    added.assert_redirect();
    let said = errors(app, &added, "/admin/categories").await;
    assert_eq!(said, serde_json::json!({}), "{name} was added");
    let newest: Option<i64> = laravel::db::table("content_terms")
        .filter(laravel::db::col("kind").eq("content_category"))
        .max("tag_id")
        .await?;

    Ok(newest.expect("a category is there"))
}

/// What is said where the number a new category or tag would get is that of one that is gone, whose row is there still.
pub const LEFT_BEHIND: &str = "What is left of a category or a tag that is gone is in the way of a new one, and nothing was \
     changed. If a backup is being put back, wait until that is through. Otherwise whoever runs the site takes it away \
     with `content:mend-tags --forget`.";

/// Neither a post, nor the Tags screen, makes a tag that would have the number of `gone`, whose row is as it was.
pub async fn refuses_the_number(app: &Application, session: &TestResponse, gone: i64) -> laravel::Result<()> {
    let row = || laravel::db::table("content_terms").filter(laravel::db::col("tag_id").eq(gone));
    let was = (
        row().value::<String>("slug").await?,
        row().value::<String>("description").await?,
    );
    // On a server each try takes a number, whatever becomes of it.
    let again = async || {
        let sql = match driver().as_str() {
            "postgres" => format!("select setval('tags_id_seq', {gone}, false)"),
            "sqlite" => return Ok(()),
            _ => format!("alter table tags auto_increment = {gone}"),
        };
        let run = laravel::db::default_connection()?.query(laravel::db::AssertSqlSafe(sql));

        run.unprepared().await.map(drop)
    };
    for (screen, fields) in [
        ("tags", vec![("name", "Paint")]),
        (
            "posts",
            vec![("title", "Never"), ("status", "draft"), ("tags", "Paint")],
        ),
    ] {
        again().await?;
        let sent = add(app, session, screen, &fields).await;
        let at = if screen == "tags" {
            "/admin/tags"
        } else {
            "/admin/posts/new"
        };
        assert_eq!(errors(app, &sent, at).await["_form"], LEFT_BEHIND, "{screen}");
        assert_eq!(terms_called("content_tag", "Paint").await?, [0_i64; 0]);
    }
    let is = (
        row().value::<String>("slug").await?,
        row().value::<String>("description").await?,
    );
    assert_eq!(is, was);

    again().await
}

/// Deletes the rows `ids` of `table` as a program does that doesn't look after foreign keys: what refers to them stays.
/// On MySQL and PostgreSQL that is a session's own to say, so it is done in one transaction.
pub async fn delete_past_the_keys(table: &str, ids: &[i64]) -> laravel::Result<()> {
    use laravel::db::{self, col};

    let (off, on) = match driver().as_str() {
        "sqlite" => ("pragma foreign_keys = off", "pragma foreign_keys = on"),
        "postgres" => (
            "set local session_replication_role = replica",
            "set local session_replication_role = origin",
        ),
        _ => ("set foreign_key_checks = 0", "set foreign_key_checks = 1"),
    };
    let rows = db::table(table.to_owned())
        .filter(col(if table == "content_terms" { "tag_id" } else { "id" }).is_in(ids.to_vec()));
    let say = async |words: &'static str| db::default_connection()?.query(words).unprepared().await.map(drop);
    if driver() == "sqlite" {
        // Not inside a transaction, where it is ignored.
        say(off).await?;
        rows.delete().await?;
        return say(on).await;
    }

    db::transaction(async |_| {
        say(off).await?;
        rows.delete().await?;
        say(on).await
    })
    .await
}
