//! The way from an entry on the site to its form in the admin.

use otwdesign_admin::capability::ACCESS_ADMIN;
use otwdesign_admin::{Access, AdminConfig};

use crate::actor::Actor;
use crate::entry::{Entry, Kind};
use crate::registry::Registry;
use crate::rules::{Editing, Standing};

/// The address of the form of `entry` in the admin, for the person whose `access` it is, and `None` where the form doesn't open
/// for them: they may not edit the entry, or it is in the Trash. It is for the "Edit" link on the entry's own page, as WordPress's
/// `get_edit_post_link`:
///
/// ```ignore
/// let edit = match request.user::<User>().await? {
///     Some(user) => edit_link(&Access::for_user(&user).await?, &post).await?,
///     // A visitor who isn't signed in costs nothing.
///     None => None,
/// };
/// ```
///
/// It asks the database nothing beside what [`Access`] has read of the person, and answers by the rules the form goes by. The form
/// asks again when they come.
///
/// # Errors
///
/// Fails where what Spatie keeps of the person can't be read.
pub async fn edit_link(access: &Access, entry: &Entry) -> laravel::Result<Option<String>> {
    let has_a_screen = laravel::resolve::<Registry>().await?.of(entry.kind).is_some();
    if !has_a_screen || !access.can(ACCESS_ADMIN).await? {
        return Ok(None);
    }
    let editing = Actor::with(access.clone())?.editing(entry.kind).await?;

    Ok(form_of(entry.kind, entry.id, &entry.standing(), &editing))
}

/// The address of the form of the entry `id`, which stands as `standing`, where that form opens for whom `editing` is of.
pub(crate) fn form_of(kind: Kind, id: i64, standing: &Standing, editing: &Editing) -> Option<String> {
    let opens =
        editing.sees(standing, laravel::now().timestamp()) && editing.may_edit(standing) && !standing.in_trash();

    opens.then(|| {
        let form = format!("{}/{id}/edit", kind.screen());

        laravel::config().section::<AdminConfig>().url(&form)
    })
}
