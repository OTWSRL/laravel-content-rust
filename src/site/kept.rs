//! An answer as it is kept and sent: drawn once, compressed once somebody takes it so, and with a tag by which a browser or a
//! proxy asks "is this still it?" and is answered in a few bytes.

use std::io::Write;
use std::sync::OnceLock;

use laravel::axum::body::Bytes;
use laravel::http::header::{
    ACCEPT_ENCODING, AsHeaderName, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, ETAG, HeaderValue, IF_NONE_MATCH,
    VARY,
};
use laravel::http::{HeaderMap, StatusCode};
use laravel::prelude::{IntoResponse, Response};
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::brief::Brief;
use crate::search_engines::{DISCOURAGED, ROBOTS};

use super::places::ShownPage;

/// What an answer in HTML says it is.
pub(crate) const HTML: &str = "text/html; charset=utf-8";

/// Whoever keeps the answer asks each time whether it is still as it was. So a change is seen at the next visit, in a browser
/// and behind a proxy.
pub(crate) const ASK_AGAIN: &str = "public, no-cache";

/// Below this many bytes compressing makes nothing smaller that counts.
const WORTH_IT: usize = 700;

/// How hard Brotli tries, of 11. More takes several times as long, and the page is a few per cent smaller.
const QUALITY: i32 = 6;
/// And for an answer that is sent once.
const FOR_ONE: i32 = 3;

/// An answer, ready to be sent any number of times.
#[derive(Debug)]
pub(crate) struct Kept {
    status: StatusCode,
    kind: &'static str,
    plain: Bytes,
    tag: HeaderValue,
    // Nothing inside where it couldn't be made: the plain bytes are sent then.
    brotli: OnceLock<Option<Bytes>>,
    gzip: OnceLock<Option<Bytes>>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Packed {
    Brotli,
    Gzip,
    Not,
}

impl Kept {
    /// What was made of what was read under `mark`, and is right until `until`.
    pub(crate) fn new(status: StatusCode, kind: &'static str, plain: String, mark: i64, until: Timestamp) -> Self {
        let digest = Sha256::digest(plain.as_bytes());
        let tag: String = digest.iter().take(10).map(|byte| format!("{byte:02x}")).collect();

        Self {
            status,
            kind,
            plain: plain.into(),
            // A weak one: the compressed answer and the plain one are the same page.
            tag: HeaderValue::from_str(&format!("W/\"{tag}\"")).unwrap_or_else(|_| HeaderValue::from_static("")),
            brotli: OnceLock::new(),
            gzip: OnceLock::new(),
            mark,
            until,
            has_pages: false,
            editable: Vec::new(),
            for_each_visit: None,
            discouraged: false,
        }
    }

    /// Whether it is still right at `now`, for somebody who was told that the site has seen `mark` changes.
    pub(crate) fn is_right(&self, mark: i64, now: Timestamp) -> bool {
        self.mark >= mark && now < self.until
    }

    /// Its text, with a mark for each part that is drawn for every visit.
    pub(crate) fn text(&self) -> &str {
        // It was made of a text.
        std::str::from_utf8(&self.plain).unwrap_or_default()
    }

    /// How much memory it takes, in bytes, with its compressed forms.
    pub(crate) fn weight(&self) -> usize {
        self.plain.len() * 3 / 2 + 512
    }

    /// Sends it, or says that what the asker has is still right.
    pub(crate) fn send(&self, asked: &HeaderMap) -> Response {
        let is_a_page = self.status == StatusCode::OK;
        let mut answer = if is_a_page && self.is_had_by(asked) {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            let (body, encoding) = self.in_the_form(packed(&said(asked, ACCEPT_ENCODING)));
            let mut answer = body.into_response().with_status(self.status);
            answer
                .headers_mut()
                .insert(CONTENT_TYPE, HeaderValue::from_static(self.kind));
            if let Some(encoding) = encoding {
                answer
                    .headers_mut()
                    .insert(CONTENT_ENCODING, HeaderValue::from_static(encoding));
            }

            answer
        };
        let headers = answer.headers_mut();
        headers.insert(CACHE_CONTROL, HeaderValue::from_static(ASK_AGAIN));
        headers.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
        if is_a_page {
            headers.insert(ETAG, self.tag.clone());
        }
        self.tell_search_engines(headers);

        answer
    }

    /// Sends `text`, which was made of it for whoever asks, to them and to nobody else: no browser and no proxy keeps it.
    pub(crate) fn send_to_one(&self, text: String, asked: &HeaderMap) -> Response {
        let text = Bytes::from(text);
        let form = if text.len() < WORTH_IT {
            Packed::Not
        } else {
            packed(&said(asked, ACCEPT_ENCODING))
        };
        // It is compressed for this one answer, and so in less time.
        let (made, encoding) = match form {
            Packed::Brotli => (brotli(&text, FOR_ONE), "br"),
            Packed::Gzip => (gzip(&text, 1), "gzip"),
            Packed::Not => (None, ""),
        };
        let is_packed = made.is_some();
        let mut answer = made.unwrap_or(text).into_response().with_status(self.status);
        let headers = answer.headers_mut();
        if is_packed {
            headers.insert(CONTENT_ENCODING, HeaderValue::from_static(encoding));
        }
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

    fn is_had_by(&self, asked: &HeaderMap) -> bool {
        let tag = self.tag.to_str().unwrap_or_default().trim_start_matches("W/");

        said(asked, IF_NONE_MATCH)
            .split(',')
            .any(|had| had.trim().trim_start_matches("W/") == tag)
    }

    fn in_the_form(&self, form: Packed) -> (Bytes, Option<&'static str>) {
        let form = if self.plain.len() < WORTH_IT { Packed::Not } else { form };
        let (made, encoding) = match form {
            Packed::Brotli => (self.brotli.get_or_init(|| brotli(&self.plain, QUALITY)), "br"),
            Packed::Gzip => (self.gzip.get_or_init(|| gzip(&self.plain, 6)), "gzip"),
            Packed::Not => (&None, ""),
        };

        made.as_ref()
            .map_or_else(|| (self.plain.clone(), None), |made| (made.clone(), Some(encoding)))
    }
}

/// What the headers `name` of a request say, one after the other.
fn said(headers: &HeaderMap, name: impl AsHeaderName) -> String {
    let all: Vec<&str> = headers
        .get_all(name)
        .iter()
        .filter_map(|said| said.to_str().ok())
        .collect();

    all.join(",")
}

/// The form an asker takes, of the two that are made here. `q=0` is a no.
fn packed(accepts: &str) -> Packed {
    let takes = |name: &str| {
        accepts.split(',').any(|part| {
            let mut words = part.split(';').map(str::trim);
            let is_it = words.next().is_some_and(|word| word.eq_ignore_ascii_case(name));
            let refused = words
                .filter_map(|word| word.strip_prefix("q="))
                .any(|weight| weight.trim().parse::<f32>().is_ok_and(|weight| weight <= 0.0));

            is_it && !refused
        })
    };
    if takes("br") {
        Packed::Brotli
    } else if takes("gzip") {
        Packed::Gzip
    } else {
        Packed::Not
    }
}

fn brotli(plain: &[u8], quality: i32) -> Option<Bytes> {
    let mut packed = Vec::with_capacity(plain.len() / 3);
    let settings = brotli::enc::BrotliEncoderParams {
        quality,
        lgwin: 20,
        ..Default::default()
    };
    let made = brotli::BrotliCompress(&mut &*plain, &mut packed, &settings);

    or_said(made.map(|_| packed))
}

fn gzip(plain: &[u8], level: u32) -> Option<Bytes> {
    let mut writer =
        flate2::write::GzEncoder::new(Vec::with_capacity(plain.len() / 3), flate2::Compression::new(level));

    or_said(writer.write_all(plain).and_then(|()| writer.finish()))
}

/// Writing to memory doesn't fail. Should it, the log says so and the page goes out as it is.
fn or_said(made: std::io::Result<Vec<u8>>) -> Option<Bytes> {
    made.inspect_err(|why| tracing::error!("Content: a page could not be compressed: {why}"))
        .ok()
        .map(Bytes::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(plain: String) -> Kept {
        Kept::new(StatusCode::OK, HTML, plain, 7, Timestamp::from_second(1_000).unwrap())
    }

    fn asked(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, HeaderValue::from_str(value).unwrap());
        }

        headers
    }

    #[test]
    fn the_form_is_the_one_that_is_asked_for() {
        for (accepts, form) in [
            ("gzip, deflate, br, zstd", Packed::Brotli),
            ("gzip", Packed::Gzip),
            ("GZIP", Packed::Gzip),
            ("br;q=0, gzip;q=0.5", Packed::Gzip),
            ("br; q=0.000, gzip;q=0", Packed::Not),
            ("identity", Packed::Not),
            ("", Packed::Not),
            ("brotli", Packed::Not),
        ] {
            assert_eq!(packed(accepts), form, "{accepts}");
        }
    }

    #[test]
    fn what_is_compressed_is_the_same_when_it_is_read() {
        let plain = "A page of text. ".repeat(500);
        let page = kept(plain.clone());
        let (compressed, encoding) = page.in_the_form(Packed::Brotli);
        assert_eq!(encoding, Some("br"));
        assert!(compressed.len() * 10 < plain.len());
        let mut read = Vec::new();
        brotli::BrotliDecompress(&mut &*compressed, &mut read).unwrap();
        assert_eq!(read, plain.as_bytes());

        let (compressed, encoding) = page.in_the_form(Packed::Gzip);
        assert_eq!(encoding, Some("gzip"));
        let mut read = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&*compressed), &mut read).unwrap();
        assert_eq!(read, plain.as_bytes());

        assert_eq!(kept("short".to_owned()).in_the_form(Packed::Brotli).1, None);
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
