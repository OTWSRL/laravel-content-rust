//! Where a post or a page is seen on the site, and the site's own page of one drawn as a preview.
//!
//! The site says where its posts and its pages are ([`ContentConfig`]), and hands over the function its
//! page draws an entry with ([`previews`](crate::ContentServiceProvider::previews)). The admin does the
//! rest: it links to the one, and shows the other to whoever may edit the entry. See
//! `otwdesign_admin::OnSite`.

use std::pin::Pin;
use std::sync::Arc;

use laravel::http::MiddlewareGroup;
use laravel::prelude::*;
use otwdesign_admin::{AdminUser, OnSite, SiteAddress, Values};

use crate::config::ContentConfig;
use crate::entry::{Entry, Kind};
use crate::form;
use crate::screen::Entries;

/// The key under which a form's values carry the slug a visitor finds the entry by now, or a page's path where the
/// site's address takes one. It is no field, so the admin sends it to no browser.
pub(crate) const PUBLIC: &str = "public_slug";

type Drawing = Pin<Box<dyn Future<Output = laravel::Result<Response>> + Send>>;

/// The function the site's page draws an entry with.
#[derive(Clone)]
pub(crate) struct Page(Arc<dyn Fn(Entry) -> Drawing + Send + Sync>);

impl Page {
    pub(crate) fn of<F, Drawn, Answer>(page: F) -> Self
    where
        F: Fn(Entry) -> Drawn + Send + Sync + 'static,
        Drawn: Future<Output = laravel::Result<Answer>> + Send + 'static,
        Answer: IntoResponse,
    {
        Self(Arc::new(move |entry| {
            let drawn = page(entry);
            Box::pin(async move { Ok(drawn.await?.into_response()) })
        }))
    }
}

/// What the site says of its posts or of its pages.
#[derive(Clone, Default)]
pub(crate) struct Site {
    pub(crate) address: Option<SiteAddress>,
    pub(crate) page: Option<Page>,
    pub(crate) behind: Option<MiddlewareGroup>,
}

/// `address` as the log may have it: what stands before an `@` may be a password.
pub(crate) fn in_the_log(address: &str) -> String {
    if address.contains('@') {
        "an address with an `@` in it".to_owned()
    } else {
        format!("`{address}`")
    }
}

impl ContentConfig {
    /// The setting that says where entries of `kind` are, and what it holds. `None` for a type that was added: where its
    /// entries are is said with it ([`ContentType::at`](crate::ContentType::at)).
    pub(crate) const fn address(&self, kind: Kind) -> Option<(&'static str, Option<&String>)> {
        match kind {
            Kind::Post => Some(("CONTENT_POST_ADDRESS", self.post_address.as_ref())),
            Kind::Page => Some(("CONTENT_PAGE_ADDRESS", self.page_address.as_ref())),
            Kind::Own(_) => None,
        }
    }

    /// Where the site shows posts or pages, whichever `kind` is: `None` while it hasn't said.
    ///
    /// # Errors
    ///
    /// What is wrong with what it said, for the application's start.
    pub(crate) fn seen_at(&self, kind: Kind) -> Result<Option<SiteAddress>, String> {
        let Some((setting, written)) = self.address(kind) else {
            return Ok(None);
        };
        let address = written
            .map(|written| {
                SiteAddress::new(written).map_err(|why| {
                    format!(
                        "{setting} is {}, which {why}. Or leave it unset, and nothing in the admin links there.",
                        in_the_log(written)
                    )
                })
            })
            .transpose()?;
        if kind == Kind::Post && address.as_ref().is_some_and(SiteAddress::takes_a_path) {
            return Err(format!(
                "{setting} has `{{path}}` in it, the slugs of the pages above one, and a post stands under none. Write \
                 `{{slug}}` in its place."
            ));
        }

        Ok(address)
    }
}

tokio::task_local! {
    /// Set while the site's page draws a preview.
    static LOOKED_AT: ();
}

/// Refuses to save an entry while a preview is drawn. The entry the page was handed holds what somebody has typed
/// and not saved, so a page that saves it, to count its visitors say, would make that the entry's own.
pub(crate) fn refuse_to_save() -> laravel::Result<()> {
    if LOOKED_AT.try_with(|()| ()).is_err() {
        return Ok(());
    }

    Err(laravel::Error::msg(
        "an entry was saved by the page that draws its preview, which holds what somebody has typed and not saved: \
         nothing was changed",
    ))
}

impl<U: AdminUser> OnSite for Entries<U> {
    fn address(&self) -> &SiteAddress {
        // `on_site` hands this over only where there is one.
        self.site
            .address
            .as_ref()
            .expect("the site has said where its entries are")
    }

    fn public_slug(&self, values: &Values) -> Option<String> {
        values.get(PUBLIC).cloned()
    }

    fn previews(&self) -> bool {
        self.site.page.is_some()
    }

    fn middleware(&self) -> MiddlewareGroup {
        self.site.behind.clone().unwrap_or_default()
    }

    async fn preview(&self, request: &Request, id: &str, values: &Values) -> laravel::Result<Response> {
        let (Some(Page(page)), Some(entry)) = (
            &self.site.page,
            form::previewed(self.of.kind, request, id, values).await?,
        ) else {
            laravel::abort!(404);
        };

        LOOKED_AT.scope((), page(entry)).await
    }
}
