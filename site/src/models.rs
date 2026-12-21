use laravel::auth::{Authenticatable, RememberToken};
use laravel::db::{Builder, Condition, Order};
use laravel::hash::PasswordHash;
use laravel::model::{create, model, update};
use otwdesign_admin::{AdminUser, NewUser, UserChanges, UserColumn};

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
    /// The application's own mark, which the admin never reads.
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
