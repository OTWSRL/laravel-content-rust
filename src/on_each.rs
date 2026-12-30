//! What a copy of the application keeps in memory of a database: for each connection by itself.
//!
//! An application may run a request under another connection than its own (`db::using_connection`), with a database for
//! each customer say. Listeners, work beside a request and work behind a change run under the request's then. What is
//! kept of the one database says nothing of another.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use laravel::container::Registrar;
use laravel::db::{self, Connection};

/// A `T` for each connection it was asked for under.
#[derive(Debug)]
struct OnEach<T>(RwLock<HashMap<String, Arc<T>>>);

impl<T: Default> OnEach<T> {
    /// The one of `connection`. Whoever has a connection to hand over has one that the application is set up with: a name
    /// that is made of what somebody typed takes no room here.
    fn of(&self, connection: &Connection) -> Arc<T> {
        let name = connection.name();
        let kept = self.0.read().unwrap_or_else(PoisonError::into_inner).get(name).cloned();

        kept.unwrap_or_else(|| {
            let mut each = self.0.write().unwrap_or_else(PoisonError::into_inner);

            Arc::clone(each.entry(name.to_owned()).or_default())
        })
    }
}

/// The name of the connection that this runs under, for a line in the log.
pub(crate) fn connection() -> String {
    db::manager().default_connection_name()
}

/// Registers that a `T` is kept for each connection, a new one where nothing was kept yet.
pub(crate) fn register<T: Default + Send + Sync + 'static>(app: &mut Registrar) {
    app.instance(OnEach::<T>(RwLock::default()));
}

/// The one of the connection that this runs under.
pub(crate) async fn here<T: Default + Send + Sync + 'static>() -> laravel::Result<Arc<T>> {
    let connection = db::default_connection()?;

    Ok(laravel::resolve::<OnEach<T>>().await?.of(&connection))
}
