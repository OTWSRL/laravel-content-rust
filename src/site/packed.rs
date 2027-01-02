//! What is sent, in the form that whoever asks takes: as it is, or compressed with Brotli or gzip. Each form is made once, when
//! the first one asks for it so.

use std::io::Write;
use std::sync::OnceLock;

use laravel::axum::body::Bytes;
use laravel::http::HeaderMap;
use laravel::http::header::{ACCEPT_ENCODING, AsHeaderName, CONTENT_ENCODING, HeaderValue, IF_NONE_MATCH, VARY};
use laravel::prelude::{IntoResponse, Response};

/// Below this many bytes compressing makes nothing smaller that counts.
const WORTH_IT: usize = 700;

/// How hard Brotli tries, of 11. More takes several times as long for a few per cent less.
const QUALITY: i32 = 6;
/// And for an answer that is sent once.
const FOR_ONE: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Brotli,
    Gzip,
    Plain,
}

/// The forms of one answer.
#[derive(Debug)]
pub(crate) struct Packed {
    plain: Bytes,
    // Nothing inside where it couldn't be made: the plain bytes are sent then.
    brotli: OnceLock<Option<Bytes>>,
    gzip: OnceLock<Option<Bytes>>,
}

impl Packed {
    pub(crate) const fn of(plain: Bytes) -> Self {
        Self {
            plain,
            brotli: OnceLock::new(),
            gzip: OnceLock::new(),
        }
    }

    pub(crate) const fn plain(&self) -> &Bytes {
        &self.plain
    }

    /// The answer for whoever asks with the headers `asked`.
    pub(crate) fn answer(&self, asked: &HeaderMap) -> Response {
        let (body, encoding) = self.in_the_form(form(asked));

        sent(body, encoding)
    }

    fn in_the_form(&self, form: Form) -> (Bytes, Option<&'static str>) {
        let form = if is_worth_it(&self.plain) { form } else { Form::Plain };
        let (made, encoding) = match form {
            Form::Brotli => (self.brotli.get_or_init(|| brotli(&self.plain, QUALITY)), "br"),
            Form::Gzip => (self.gzip.get_or_init(|| gzip(&self.plain, 6)), "gzip"),
            Form::Plain => (&None, ""),
        };

        made.as_ref()
            .map_or_else(|| (self.plain.clone(), None), |made| (made.clone(), Some(encoding)))
    }
}

/// The answer with `text`, which was made for the one who asks with the headers `asked`. It is compressed in less time, since
/// that is done for this answer alone.
pub(crate) fn for_one(text: Bytes, asked: &HeaderMap) -> Response {
    let form = if is_worth_it(&text) { form(asked) } else { Form::Plain };
    let (made, encoding) = match form {
        Form::Brotli => (brotli(&text, FOR_ONE), "br"),
        Form::Gzip => (gzip(&text, 1), "gzip"),
        Form::Plain => (None, ""),
    };

    match made {
        Some(made) => sent(made, Some(encoding)),
        None => sent(text, None),
    }
}

/// Whether `plain` is long enough to be sent in another form.
pub(crate) fn is_worth_it(plain: &[u8]) -> bool {
    plain.len() >= WORTH_IT
}

/// Says that the answer is another one for who takes another form, to whoever keeps it for others.
pub(crate) fn varies(headers: &mut HeaderMap) {
    headers.insert(VARY, HeaderValue::from_static("Accept-Encoding"));
}

/// Whether whoever asks with the headers `asked` says that they have what has this `tag`. Every form of it is the same.
pub(crate) fn is_had(asked: &HeaderMap, tag: &HeaderValue) -> bool {
    let tag = tag.to_str().unwrap_or_default().trim_start_matches("W/");

    said(asked, IF_NONE_MATCH)
        .split(',')
        .any(|had| had.trim().trim_start_matches("W/") == tag)
}

fn sent(body: Bytes, encoding: Option<&'static str>) -> Response {
    let mut answer = body.into_response();
    if let Some(encoding) = encoding {
        answer
            .headers_mut()
            .insert(CONTENT_ENCODING, HeaderValue::from_static(encoding));
    }

    answer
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

fn form(asked: &HeaderMap) -> Form {
    form_in(&said(asked, ACCEPT_ENCODING))
}

/// The form an asker takes, of the two that are made here. `q=0` is a no.
fn form_in(accepts: &str) -> Form {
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
        Form::Brotli
    } else if takes("gzip") {
        Form::Gzip
    } else {
        Form::Plain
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

/// Writing to memory doesn't fail. Should it, the log says so and the answer goes out as it is.
fn or_said(made: std::io::Result<Vec<u8>>) -> Option<Bytes> {
    made.inspect_err(|why| tracing::error!("Content: an answer could not be compressed: {why}"))
        .ok()
        // It is kept for long, and the room that was left over isn't.
        .map(|packed| Bytes::from(packed.into_boxed_slice()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_form_is_the_one_that_is_asked_for() {
        for (accepts, form) in [
            ("gzip, deflate, br, zstd", Form::Brotli),
            ("gzip", Form::Gzip),
            ("GZIP", Form::Gzip),
            ("br;q=0, gzip;q=0.5", Form::Gzip),
            ("br; q=0.000, gzip;q=0", Form::Plain),
            ("identity", Form::Plain),
            ("", Form::Plain),
            ("brotli", Form::Plain),
        ] {
            assert_eq!(form_in(accepts), form, "{accepts}");
        }
    }

    #[test]
    fn what_is_compressed_is_the_same_when_it_is_read() {
        let plain = "A page of text. ".repeat(500);
        let page = Packed::of(plain.clone().into());
        let (compressed, encoding) = page.in_the_form(Form::Brotli);
        assert_eq!(encoding, Some("br"));
        assert!(compressed.len() * 10 < plain.len());
        let mut read = Vec::new();
        brotli::BrotliDecompress(&mut &*compressed, &mut read).unwrap();
        assert_eq!(read, plain.as_bytes());

        let (compressed, encoding) = page.in_the_form(Form::Gzip);
        assert_eq!(encoding, Some("gzip"));
        let mut read = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&*compressed), &mut read).unwrap();
        assert_eq!(read, plain.as_bytes());

        assert_eq!(Packed::of("short".into()).in_the_form(Form::Brotli).1, None);
    }

    #[test]
    fn a_form_is_made_once_and_every_answer_shares_it() {
        let page = Packed::of("A page of text. ".repeat(500).into());
        for form in [Form::Plain, Form::Brotli, Form::Gzip] {
            let (first, _) = page.in_the_form(form);
            let (second, _) = page.in_the_form(form);
            assert_eq!(first.as_ptr(), second.as_ptr(), "{form:?}");
        }
    }
}
