//! Who is looking at a page. It is asked of a browser alone that has a session here, and only where the page has a place for
//! what is of one visitor: an Edit link, or a part that a package draws for every visit.
//!
//! Whatever is asked, the session stays as it is. Nothing is stored in it, and no cookie is given for it: a visitor who has
//! none leaves without one.

use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::auth::Auth;
use laravel::config::config;
use laravel::http::header::{COOKIE, HeaderMap, HeaderValue};
use laravel::http::{Next, Request};
use laravel::prelude::Response;
use laravel::task;
use otwdesign_admin::capability::ACCESS_ADMIN;
use otwdesign_admin::{Access, AdminConfig, AdminUser, has_passed_sign_in_step};
use tokio::sync::oneshot;

use crate::actor::Actor;
use crate::brief::Brief;
use crate::entry::{Kind, Status};
use crate::rules::{Editing, Standing};

/// The cookie by which a browser signs in again once its session is over. It isn't used here: other code listens for that
/// somebody has signed in, and would be told so at every page they look at.
const SIGNS_IN: &str = "remember_web";

/// A request with its session and its cookies, as the application's own pages get it.
pub(crate) struct Visit<U: AdminUser> {
    auth: Auth<U>,
    pub(crate) request: Request,
}

/// Where a request goes that has come through the session.
struct Out<U: AdminUser>(Arc<Mutex<Option<oneshot::Sender<Visit<U>>>>>);

impl<U: AdminUser> Clone for Out<U> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// What stands behind the session: it hands the request back to [`in_its_session`], and never answers.
///
/// What runs around it stores the session and gives its cookie once there is an answer. There is none, and whoever asked lets
/// go of all of it.
pub(crate) async fn hand_back<U: AdminUser>(auth: Auth<U>, mut request: Request) -> Response {
    let out = request.extensions_mut().remove::<Out<U>>();
    let out = out.and_then(|out| out.0.lock().unwrap_or_else(PoisonError::into_inner).take());
    if let Some(out) = out {
        // Whoever asked may be gone.
        let _ = out.send(Visit { auth, request });
    }

    std::future::pending().await
}

/// Does `work` with `request` as it is within its session. `None` where that can't be read, which the log says then.
pub(crate) async fn in_its_session<U, T>(
    mut request: Request,
    next: Next,
    work: impl AsyncFnOnce(Option<Visit<U>>) -> T,
) -> T
where
    U: AdminUser,
{
    let cookies = without(request.headers(), SIGNS_IN);
    request.headers_mut().remove(COOKIE);
    if let Some(cookies) = cookies {
        request.headers_mut().insert(COOKIE, cookies);
    }
    let (out, comes_back) = oneshot::channel();
    request
        .extensions_mut()
        .insert(Out::<U>(Arc::new(Mutex::new(Some(out)))));
    // It stays until the work is done, which may ask the session for something.
    let mut behind = pin!(next.run(request));
    let visit = task::select! {
        visit = comes_back => visit.ok(),
        _ = &mut behind => None,
    };

    work(visit).await
}

/// The cookies of a request but the one called `name`.
fn without(headers: &HeaderMap, name: &str) -> Option<HeaderValue> {
    let cookies: Vec<&str> = headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .map(str::trim)
        .filter(|cookie| !cookie.is_empty() && cookie.split_once('=').map_or(*cookie, |(of, _)| of) != name)
        .collect();
    if cookies.is_empty() {
        return None;
    }

    HeaderValue::from_str(&cookies.join("; ")).ok()
}

impl<U: AdminUser> Visit<U> {
    /// The address of the form of each of `entries` that whoever is signed in may edit. It is empty for everybody else, and
    /// where it can't be found out: a page that everybody may see is shown to them too then.
    pub(crate) async fn forms(&self, entries: &[Brief]) -> BTreeMap<i64, String> {
        self.editable(entries).await.unwrap_or_else(|error| {
            tracing::error!("Content: whether somebody may edit what they look at can't be read: {error:#}");

            BTreeMap::new()
        })
    }

    async fn editable(&self, entries: &[Brief]) -> laravel::Result<BTreeMap<i64, String>> {
        let Some(user) = self.auth.user().await? else {
            return Ok(BTreeMap::new());
        };
        let access = Access::for_user(&user).await?;
        if !access.can(ACCESS_ADMIN).await? || !has_passed_sign_in_step(&self.request, &user).await? {
            return Ok(BTreeMap::new());
        }
        let actor = Actor::with(access)?;
        let config = config();
        let admin = config.section::<AdminConfig>();
        let mut rules: BTreeMap<Kind, Editing> = BTreeMap::new();
        let mut forms = BTreeMap::new();
        for entry in entries {
            let editing = match rules.get(&entry.kind) {
                Some(editing) => *editing,
                None => {
                    let editing = actor.editing(entry.kind).await?;
                    rules.insert(entry.kind, editing);

                    editing
                }
            };
            // A page shows what is public, and nothing else.
            let standing = Standing::of(entry.author_id, Status::Publish, None, Some(entry.published_at), true);
            if editing.may_edit(&standing) {
                let form = format!("{}/{}/edit", entry.kind.screen(), entry.id);
                forms.insert(entry.id, admin.url(&form));
            }
        }

        Ok(forms)
    }
}

/// Whether a request has the cookie called `name`, whatever is in it.
pub(crate) fn has_cookie(headers: &HeaderMap, name: &str) -> bool {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .any(|cookie| cookie.split_once('=').is_some_and(|(of, _)| of.trim() == name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookies(sent: &[&'static str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for cookies in sent {
            headers.append(COOKIE, HeaderValue::from_static(cookies));
        }

        headers
    }

    #[test]
    fn a_browser_with_a_session_is_known_by_its_cookie() {
        let sent = cookies(&["theme=dark; laravel_session=abc%3D", "remember_web=x"]);

        assert!(has_cookie(&sent, "laravel_session"));
        assert!(has_cookie(&sent, "remember_web"));
        for name in ["laravel", "session", "theme=dark", "dark", ""] {
            assert!(!has_cookie(&sent, name), "{name}");
        }
        assert!(!has_cookie(&cookies(&[]), "laravel_session"));
    }

    #[test]
    fn nobody_signs_in_by_looking_at_a_page() {
        let left = |sent: &[&'static str]| without(&cookies(sent), SIGNS_IN);

        assert_eq!(
            left(&["a=1; remember_web=secret; b=2", "c=3"]).unwrap(),
            "a=1; b=2; c=3"
        );
        assert_eq!(left(&["remember_web_2=x"]).unwrap(), "remember_web_2=x");
        assert!(left(&["remember_web=secret"]).is_none());
        assert!(left(&[]).is_none());
    }
}
