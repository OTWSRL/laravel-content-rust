//! What the tests of the example site share.
#![allow(dead_code, reason = "each test program uses some of it")]

use app::models::Account;
use laravel::foundation::ApplicationBuilder;
use laravel::model::create;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;
use spatie_permission::HasRoles;

const PASSWORD: &str = "correct-horse-battery";

/// The site that draws its pages itself.
pub fn create() -> Application {
    on_its_database(app::configure())
}

/// `app` on the database the tests run on: SQLite in memory, or the server `CONTENT_TEST_DATABASE_URL`
/// names, as the package's own tests take it.
pub fn on_its_database(app: ApplicationBuilder) -> Application {
    let (connection, url) = match std::env::var("CONTENT_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => {
            let connection = match url.split("://").next().unwrap_or_default() {
                "postgresql" => "postgres",
                scheme => scheme,
            };
            (connection.to_owned(), url)
        }
        _ => ("sqlite".to_owned(), "sqlite::memory:".to_owned()),
    };

    app.for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DB_CONNECTION", &connection)
        .with_env("DATABASE_URL", &url)
        .refresh_database()
        .create()
}

/// Signs an account with the role `role` in, and returns the answer that carries its session.
pub async fn enter(app: &Application, name: &str, role: &str) -> laravel::Result<TestResponse> {
    app.command("admin:install").await.assert_exit_code(0);
    let email = format!("{name}@example.test");
    let account = create!(Account {
        name: name,
        email: email.clone(),
        password: PASSWORD,
        remember_token: None,
        staff: true,
    })
    .await?;
    account.assign_role(role).await?;
    let entered = app
        .post("/admin/login")
        .form([("email", email), ("password", PASSWORD.to_owned())])
        .await;
    entered.assert_redirect();

    Ok(entered)
}

/// An admin page's props.
pub async fn page(app: &Application, session: &TestResponse, path: &str) -> Value {
    let first = app.get("/admin/login").await.text();
    let start = first.find("\"version\":\"").expect("the page object carries a version") + 11;
    let version = first[start..].split('"').next().unwrap_or_default().replace("\\/", "/");
    let page = app
        .get(path)
        .header("x-inertia", "true")
        .header("x-inertia-version", &version)
        .with_cookies_from(session)
        .await;
    page.assert_ok();

    page.json()["props"].clone()
}
