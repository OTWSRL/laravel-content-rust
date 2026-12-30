//! Whose an entry is: the box that gives it to somebody else, for whoever may edit other people's.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use laravel::prelude::Request;
use otwdesign_admin::capability::LIST_USERS;
use otwdesign_admin::{
    Access, AdminUser, Field, Invalid, MAX_LOOKUP_OPTIONS, Person, UserColumn, Values, look_in_turn,
};
use otwdesign_admin::{searched, who_can};

use crate::actor::{self, spelled};
use crate::entry::Kind;
use crate::form::value;

/// The key of the author's name, which the form shows whoever may not choose one.
pub(crate) const AUTHOR: &str = "author";
/// The key of the choice.
pub(crate) const AUTHOR_ID: &str = "author_id";

/// What stands for an author who is gone, or isn't the admin's to show.
pub(crate) const NO_AUTHOR: &str = "—";

/// How many of those a search matches are read, a hundred at a time until the list is full. The Users screen's search looks at
/// addresses too, and those who are found by nothing but theirs are left out for somebody who isn't shown them.
const READ: u64 = 1_000;
const AT_ONCE: u64 = 100;

/// The author's name as a form shows it, asked once for a request: the box and the form's values both want it. A save asks
/// for it again, behind its hold.
pub(crate) async fn name_of<U: AdminUser>(author: i64) -> laravel::Result<Option<String>> {
    let asked = place_of(author).await?;
    if let Some(name) = asked.get() {
        return Ok(name.clone());
    }
    let name = actor::names::<U>(&[author]).await?.remove(&author);

    Ok(asked.get_or_init(|| name).clone())
}

/// Where the request keeps the name of `author`.
#[laravel::once]
async fn place_of(author: i64) -> laravel::Result<Arc<OnceLock<Option<String>>>> {
    let _ = author;

    Ok(Arc::default())
}

/// The box, with the present author in it, or with those whom a search in it finds. Of ten thousand users nobody is
/// offered unasked.
pub(crate) async fn field<U: AdminUser>(
    kind: Kind,
    request: &Request,
    present: Option<(i64, String)>,
) -> laravel::Result<Field> {
    let options = match (searched(request, AUTHOR_ID), present) {
        (Some(typed), _) => {
            let Some(access) = Access::of(request) else {
                laravel::abort!(403);
            };
            let sees_addresses = access.can(LIST_USERS).await?;

            look_in_turn(request, found::<U>(kind, typed, sees_addresses)).await?
        }
        (None, Some((id, name))) => vec![(id.to_string(), name)],
        (None, None) => Vec::new(),
    };

    Ok(Field::lookup(AUTHOR_ID, "Author", options)
        .max(20)
        .side("Author")
        .help("Search by name for whoever is to have it."))
}

/// Those who may write entries of `kind` and are found by `typed`, by their names.
async fn found<U: AdminUser>(
    kind: Kind,
    typed: String,
    sees_addresses: bool,
) -> laravel::Result<Vec<(String, String)>> {
    let mut writers = who_can::<U>(kind.capabilities().edit).await?;
    let searches = U::admin_search(&typed);
    let by_name_alone = !sees_addresses || searches.is_none();
    if let Some(searched) = searches {
        writers = writers.filter(searched);
    }
    if let Some(by_name) = U::admin_order(UserColumn::Name, false) {
        writers = writers.order_by(by_name);
    }
    let writers = writers.order_by(U::META.key.asc());
    let typed = typed.to_lowercase();
    let mut named: Vec<(String, String)> = Vec::new();
    for read in (0..READ).step_by(100) {
        let some: Vec<U> = writers.clone().offset(read).limit(AT_ONCE).get().await?;
        let is_last = some.len() < 100;
        named.extend(
            some.iter()
                .filter(|writer| !by_name_alone || writer.admin_name().to_lowercase().contains(&typed))
                .map(|writer| (writer.auth_id().to_string(), writer.admin_name())),
        );
        if is_last || named.len() >= MAX_LOOKUP_OPTIONS {
            break;
        }
    }
    named.truncate(MAX_LOOKUP_OPTIONS);
    told_apart(&mut named);

    Ok(named)
}

/// Two of one name are told apart by their ids. An address isn't everybody's to see.
fn told_apart(people: &mut [(String, String)]) {
    let mut of_the_name: BTreeMap<String, usize> = BTreeMap::new();
    for (_, name) in &*people {
        *of_the_name.entry(name.clone()).or_default() += 1;
    }
    for (id, name) in people {
        if of_the_name[name.as_str()] > 1 {
            *name = format!("{name} (user {id})");
        }
    }
}

/// The author that `values` ask for, where that is another one than the `present`: whoever has that id. Whether they may
/// write is asked inside the change ([`may_have`]), behind the hold on their account and on the entry.
pub(crate) async fn asked<U: AdminUser>(
    values: &Values,
    present: i64,
) -> laravel::Result<Result<Option<Person>, Invalid>> {
    // Nothing is sent by a form without the box, such as one that was opened before there was one.
    let wanted = value(values, AUTHOR_ID);
    if wanted.is_empty() || wanted == present.to_string() {
        return Ok(Ok(None));
    }
    let Some(key) = spelled(wanted).and_then(actor::key::<U>) else {
        return Ok(Err(nobody_who_writes()));
    };
    let user: Option<U> = U::admin_users().filter(U::META.key.eq(key)).first().await?;

    Ok(match user {
        Some(user) => Ok(Some(Person::of(&user).await?)),
        None => Err(nobody_who_writes()),
    })
}

/// Has `person` stay there for as long as the change takes, or says that they are gone. It comes before any row of an entry is
/// held: whoever deletes a user and gives away what is theirs holds in this order too.
pub(crate) async fn held(person: Option<&Person>) -> laravel::Result<Result<(), Invalid>> {
    match person {
        Some(person) if !person.stays_there().await? => Ok(Err(nobody_who_writes())),
        _ => Ok(Ok(())),
    }
}

/// Whether `person` may write entries of `kind` now, by what the box goes by too.
pub(crate) async fn may_have<U: AdminUser>(kind: Kind, person: &Person) -> laravel::Result<Result<i64, Invalid>> {
    let Some(id) = spelled(person.id()) else {
        return Ok(Err(nobody_who_writes()));
    };
    let Some(key) = actor::key::<U>(id) else {
        return Ok(Err(nobody_who_writes()));
    };
    let writes = who_can::<U>(kind.capabilities().edit)
        .await?
        .filter(U::META.key.eq(key))
        .exists()
        .await?;

    Ok(if writes { Ok(id) } else { Err(nobody_who_writes()) })
}

fn nobody_who_writes() -> Invalid {
    Invalid::field(
        AUTHOR_ID,
        "Choose somebody the search finds: they may have been deleted, or may not write any more.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_of_one_name_are_told_apart_and_nobody_else() {
        let mut people = [("3", "Ada"), ("4", "Eve"), ("7", "Ada")].map(|(id, name)| (id.to_owned(), name.to_owned()));
        told_apart(&mut people);
        assert_eq!(people.map(|(_, name)| name), ["Ada (user 3)", "Eve", "Ada (user 7)"]);
    }
}
