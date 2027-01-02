//! An answer as it is kept and sent: drawn once, compressed once somebody takes it so, and with a tag by which a browser or a
//! proxy asks "is this still it?" and is answered in a few bytes.

use std::sync::Arc;

use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, HeaderValue};
use laravel::http::{HeaderMap, StatusCode};
use laravel::prelude::{IntoResponse, Response};
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::brief::Brief;
use crate::search_engines::{DISCOURAGED, ROBOTS};

use super::facts::Facts;
use super::packed::{Packed, for_one, is_had, varies};
use super::places::ShownPage;
use super::shelf::Lasting;

/// What an answer in HTML says it is.
pub(crate) const HTML: &str = "text/html; charset=utf-8";

/// Whoever keeps the answer asks each time whether it is still as it was. So a change is seen at the next visit, in a browser
/// and behind a proxy.
pub(crate) const ASK_AGAIN: &str = "public, no-cache";

/// An answer, ready to be sent any number of times.
#[derive(Debug)]
pub(crate) struct Kept {
    status: StatusCode,
    kind: &'static str,
    content: Packed,
    tag: HeaderValue,
    /// How many changes the site had seen before anything was read for it.
    pub(crate) mark: i64,
    /// When it isn't right any more by itself: a planned entry is public then.
    pub(crate) until: Timestamp,
    /// Whether the address has further pages, each an answer of its own: a list.
    pub(crate) has_pages: bool,
    /// The entries on it for which the theme has an Edit link.
    pub(crate) editable: Vec<Brief>,
    /// The page, where a part of it is drawn for every visit.
    pub(crate) for_each_visit: Option<ShownPage>,
    /// Whether search engines are told to leave it alone.
    pub(crate) discouraged: bool,
}

impl Kept {
    /// What was made of what was read under `mark`, and is right until `until`.
    pub(crate) fn new(status: StatusCode, kind: &'static str, plain: String, mark: i64, until: Timestamp) -> Self {
        let digest = Sha256::digest(plain.as_bytes());
        let tag: String = digest.iter().take(10).map(|byte| format!("{byte:02x}")).collect();

        Self {
            status,
            kind,
            content: Packed::of(plain.into()),
            // A weak one: the compressed answer and the plain one are the same page.
            tag: HeaderValue::from_str(&format!("W/\"{tag}\"")).unwrap_or_else(|_| HeaderValue::from_static("")),
            mark,
            until,
            has_pages: false,
            editable: Vec::new(),
            for_each_visit: None,
            discouraged: false,
        }
    }

    /// An answer that isn't a page: the feed, or one of the application's own.
    pub(crate) fn beside_the_pages(kind: &'static str, text: String, mark: i64, facts: &Facts) -> Self {
        Self {
            discouraged: facts.settings.discouraged,
            ..Self::new(StatusCode::OK, kind, text, mark, facts.until)
        }
    }

    /// Its text, with a mark for each part that is drawn for every visit.
    pub(crate) fn text(&self) -> &str {
        // It was made of a text.
        std::str::from_utf8(self.content.plain()).unwrap_or_default()
    }

    /// Sends it, or says that what the asker has is still right.
    pub(crate) fn send(&self, asked: &HeaderMap) -> Response {
        let is_a_page = self.status == StatusCode::OK;
        let mut answer = if is_a_page && is_had(asked, &self.tag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            let mut answer = self.content.answer(asked).with_status(self.status);
            answer
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static(self.kind));

            answer
        };
        let headers = answer.headers_mut();
        headers.insert(CACHE_CONTROL, HeaderValue::from_static(ASK_AGAIN));
        varies(headers);
        if is_a_page {
            headers.insert(ETAG, self.tag.clone());
        }
        self.tell_search_engines(headers);

        answer
    }

    /// Sends `text`, which was made of it for whoever asks, to them and to nobody else: no browser and no proxy keeps it.
    pub(crate) fn send_to_one(&self, text: String, asked: &HeaderMap) -> Response {
        let mut answer = for_one(text.into(), asked).with_status(self.status);
        let headers = answer.headers_mut();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(self.kind));
        headers.insert(CACHE_CONTROL, HeaderValue::from_static("private, no-store"));
        self.tell_search_engines(headers);

        answer
    }

    fn tell_search_engines(&self, headers: &mut HeaderMap) {
        if self.discouraged {
            headers.insert(ROBOTS, HeaderValue::from_static(DISCOURAGED));
        }
    }
}

impl Lasting for Arc<Kept> {
    fn mark(&self) -> i64 {
        self.mark
    }

    fn until(&self) -> Timestamp {
        self.until
    }

    /// In bytes, with its compressed forms.
    fn weight(&self) -> usize {
        self.content.plain().len() * 3 / 2 + 512
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(plain: String) -> Arc<Kept> {
        let until = Timestamp::from_second(1_000).unwrap();

        Arc::new(Kept::new(StatusCode::OK, HTML, plain, 7, until))
    }

    fn asked(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, HeaderValue::from_str(value).unwrap());
        }

        headers
    }

    #[test]
    fn a_page_is_right_until_the_site_has_seen_more_changes_or_its_time_is_over() {
        let page = kept(String::new());
        let at = |second| Timestamp::from_second(second).unwrap();
        assert!(page.is_right(7, at(999)));
        // A copy of the database that is behind says a lower number than the page was drawn under.
        assert!(page.is_right(6, at(999)));
        assert!(!page.is_right(8, at(999)));
        assert!(!page.is_right(7, at(1_000)));
    }

    #[test]
    fn who_has_the_page_is_told_so_and_who_has_another_is_sent_it() {
        let page = kept("A page.".to_owned());
        let sent = page.send(&HeaderMap::new());
        assert_eq!(sent.status(), StatusCode::OK);
        let tag = sent.headers()[ETAG].to_str().unwrap().to_owned();
        assert!(tag.starts_with("W/\""), "{tag}");
        for had in [
            tag.clone(),
            format!("\"other\", {}", &tag[2..]),
            format!("{tag} ,W/\"other\""),
        ] {
            let told = page.send(&asked(&[("if-none-match", &had)]));
            assert_eq!(told.status(), StatusCode::NOT_MODIFIED, "{had}");
            assert_eq!(told.headers()[ETAG], tag.as_str());
            assert_eq!(told.headers()[CACHE_CONTROL], ASK_AGAIN);
        }
        // Two headers are one.
        let told = page.send(&asked(&[("if-none-match", "\"other\""), ("if-none-match", &tag)]));
        assert_eq!(told.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            page.send(&asked(&[("if-none-match", "\"other\"")])).status(),
            StatusCode::OK
        );
        assert_ne!(
            kept("Another.".to_owned()).send(&HeaderMap::new()).headers()[ETAG],
            tag.as_str()
        );

        // That nothing is at an address is said each time.
        let nothing = Kept::new(
            StatusCode::NOT_FOUND,
            HTML,
            "A page.".to_owned(),
            7,
            Timestamp::UNIX_EPOCH,
        );
        let told = nothing.send(&asked(&[("if-none-match", &tag)]));
        assert_eq!(told.status(), StatusCode::NOT_FOUND);
        assert!(!told.headers().contains_key(ETAG));
    }
}
