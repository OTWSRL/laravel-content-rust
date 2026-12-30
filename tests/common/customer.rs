//! An application with a customer whose rows are in a database of their own, as one runs that has many.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use laravel::db;
use laravel::foundation::ApplicationBuilder;
use laravel::http::{Middleware, MiddlewareConfig, Next};
use laravel::testing::prelude::*;

use super::account_as;
use super::server::{another, with_any_site};

/// The customer's connection.
pub const CUSTOMER: &str = "customer";

/// Runs a request under the customer's connection while it is told to.
#[derive(Clone, Default)]
pub struct ForACustomer(Arc<AtomicBool>);

impl ForACustomer {
    pub fn is(&self, theirs: bool) {
        self.0.store(theirs, Ordering::SeqCst);
    }
}

impl Middleware for ForACustomer {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        if self.0.load(Ordering::SeqCst) {
            return Ok(db::using_connection(CUSTOMER, next.run(request)).await);
        }

        Ok(next.run(request).await)
    }
}

/// Runs `test` with copies of an application on a database of its own, which has a customer's beside it. `has` is what each
/// has besides, and `switches` puts the middleware where the application has it. An administrator is in each database, and
/// `test` has an application for each that knows of no other.
pub async fn with_a_customer(
    names: [&str; 2],
    has: fn(ApplicationBuilder) -> ApplicationBuilder,
    switches: fn(&mut MiddlewareConfig, ForACustomer),
    test: impl AsyncFn([&Application; 2], &dyn Fn() -> Application, &ForACustomer) -> laravel::Result<()>,
) -> laravel::Result<()> {
    with_any_site(names[0], has, async |own| {
        with_any_site(names[1], has, async |theirs| {
            for each in [own, theirs] {
                each.scope(async || account_as("Ada", "administrator").await).await?;
            }
            let database = &theirs.config().database;
            let customer = &database.connections[&database.default];
            let visits = ForACustomer::default();
            let copy = || {
                another(own, |app| {
                    let (customer, visits) = (customer.clone(), visits.clone());
                    has(app)
                        .with_config(move |config, _| {
                            config.database.connections.insert(CUSTOMER.into(), customer);
                        })
                        .with_middleware(move |middleware, _| switches(middleware, visits))
                })
            };

            test([own, theirs], &copy, &visits).await
        })
        .await
    })
    .await
}
