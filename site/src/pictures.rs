//! A small library of pictures for the example, as any package may bring one: two that are part of the
//! program. It is the admin's library, so a post's Featured image box chooses from it, and the site's pages
//! ask the admin for the picture they show.

use laravel::http::Response;
use laravel::prelude::*;
use otwdesign_admin::{Action, Attachment, Column, ListQuery, Listing, Resource, Row};

/// A picture the site has.
pub struct Picture {
    pub id: i64,
    pub name: &'static str,
    /// Where the site serves it.
    pub address: &'static str,
    drawing: &'static str,
}

static PICTURES: [Picture; 2] = [
    Picture {
        id: 1,
        name: "Hills",
        address: "/pictures/hills.svg",
        drawing: r##"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="320"><rect width="640" height="320" fill="#cfe8f3"/><circle cx="200" cy="360" r="190" fill="#3f8f5b"/><circle cx="470" cy="380" r="210" fill="#2f7048"/></svg>"##,
    },
    Picture {
        id: 2,
        name: "Sea",
        address: "/pictures/sea.svg",
        drawing: r##"<svg xmlns="http://www.w3.org/2000/svg" width="640" height="320"><rect width="640" height="320" fill="#f6e3c4"/><circle cx="480" cy="110" r="46" fill="#f2a154"/><rect y="180" width="640" height="140" fill="#2b6f9e"/></svg>"##,
    },
];

/// The picture `id`, when there is one: an id may name one that was deleted.
fn find(id: i64) -> Option<&'static Picture> {
    PICTURES.iter().find(|picture| picture.id == id)
}

/// `GET /pictures/{name}`: the drawing itself.
pub async fn drawing(request: Request) -> laravel::Result<Response> {
    match PICTURES.iter().find(|picture| picture.address == request.path()) {
        Some(picture) => Ok(Response::new(picture.drawing).with_header("content-type", "image/svg+xml")),
        None => laravel::abort!(404),
    }
}

impl Picture {
    fn attachment(&self) -> Attachment {
        Attachment::new(self.address, self.name, "image/svg+xml").picture(640, 320)
    }
}

pub struct Pictures;

impl Resource for Pictures {
    fn slug(&self) -> &str {
        "pictures"
    }

    fn label(&self) -> &str {
        "Pictures"
    }

    fn capability(&self, _: Action<'_>) -> &str {
        otwdesign_admin::capability::ACCESS_ADMIN
    }

    fn columns(&self) -> Vec<Column> {
        vec![Column::new("name", "Name")]
    }

    fn grid(&self) -> bool {
        true
    }

    async fn attachment(&self, _: &Request, id: &str) -> laravel::Result<Option<Attachment>> {
        Ok(id.parse().ok().and_then(find).map(Picture::attachment))
    }

    /// Each of them is for everybody: `/pictures/{name}` asks nobody who they are.
    async fn for_visitors(&self, ids: &[String]) -> laravel::Result<Vec<(String, Attachment)>> {
        Ok(ids
            .iter()
            .filter_map(|id| Some((id.clone(), id.parse().ok().and_then(find)?.attachment())))
            .collect())
    }

    async fn list(&self, _: &Request, _: &ListQuery) -> laravel::Result<Listing> {
        Ok(Listing {
            rows: PICTURES
                .iter()
                .map(|picture| {
                    Row::new(picture.id)
                        .cell("name", picture.name)
                        .attachment(picture.attachment())
                })
                .collect(),
            total: PICTURES.len() as u64,
        })
    }
}
