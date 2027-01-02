//! The theme's own files for a browser: what its folder `assets` has, and nothing else of the theme. A site that builds
//! its own templates into the program has such a folder beside them, whose files come before those of the theme.
//!
//! Each address ends in what the file holds, as a number. So a browser keeps a file for a year and never asks again,
//! and a file that was changed has another address. What is a text, such as a style sheet, is sent compressed, as the
//! pages are: it is a quarter of its size then, and no page is drawn before it is there.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use laravel::axum::body::Bytes;
use laravel::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG, HeaderValue, X_CONTENT_TYPE_OPTIONS};
use laravel::http::{HeaderMap, StatusCode};
use laravel::prelude::{IntoResponse, Response};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use sha2::{Digest, Sha256};

use super::packed::{Packed, is_had, is_worth_it, varies};
use super::style::{end_of_text, is_a_letter_before, starts_with, without_comments};
use super::theme::{Files, is_plain};

/// Where the theme's files are on the site. It is where the framework has the files of a package, so a site can put one
/// of its own at `public/vendor/theme`, which a web server and the framework answer with first.
pub(crate) const ASSETS: &str = "/vendor/theme/";

/// The folder of the theme that a browser may read.
const FOLDER: &str = "assets";

/// How long a browser keeps a file whose address names what it holds: a year, in seconds.
const FOR_A_YEAR: &str = "public, max-age=31536000, immutable";
/// How it keeps one that was asked for by another address: it asks each time whether it is still the same.
const ASK_AGAIN: &str = "public, no-cache";

/// What an address has as it is. All else is written by its number.
const AS_IT_IS: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'/');

/// The files of a theme and what each of them holds.
#[derive(Debug)]
pub(crate) struct Assets {
    files: Files,
    /// What was made of a file, by its path. While somebody works on the theme nothing is kept.
    made: Mutex<HashMap<String, Arc<Made>>>,
}

/// A file as a browser is sent it.
#[derive(Debug)]
pub(crate) struct Made {
    /// All answers share it, in each of its forms.
    content: Packed,
    /// What its address ends in.
    version: String,
    /// The same, as a browser says that it has the file. A weak one: every form of it is the same file.
    tag: HeaderValue,
}

impl Assets {
    pub(crate) fn of(files: Files) -> Self {
        Self {
            files,
            made: Mutex::default(),
        }
    }

    /// The address of the file `path` of the theme's assets.
    ///
    /// # Errors
    ///
    /// Where the theme has no such file, in words for whoever wrote the template.
    pub(crate) fn url(&self, path: &str) -> Result<String, String> {
        let made = self.made(path).ok_or_else(|| {
            format!("the theme has no file `{FOLDER}/{path}`: `asset` takes the path of a file in `{FOLDER}`, such as `theme.css`")
        })?;

        Ok(address(path, &made.version))
    }

    fn made(&self, path: &str) -> Option<Arc<Made>> {
        if self.files.can_change() {
            return self.make(path, 0).map(Arc::new);
        }
        let kept = || self.made.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(made) = kept().get(path) {
            return Some(Arc::clone(made));
        }
        // A name that isn't there is kept nowhere: anybody can ask for any number of them.
        let made = Arc::new(self.make(path, 0)?);
        kept().insert(path.to_owned(), Arc::clone(&made));

        Some(made)
    }

    /// Reads a file. In a style sheet, each address of another file of the theme is given what that file's own ends in.
    fn make(&self, path: &str, deep: usize) -> Option<Made> {
        if !is_plain(path) {
            return None;
        }
        let file = format!("{FOLDER}/{path}");
        let of_the_site = self.files.of_the_site(&file).map(Cow::Borrowed);
        let content = of_the_site.or_else(|| self.files.read(&file))?;
        let content = match std::str::from_utf8(&content) {
            Ok(style) if is_a_style(path) => match self.as_sent(path, style, deep) {
                Cow::Owned(style) => Cow::Owned(style.into_bytes()),
                Cow::Borrowed(_) => content,
            },
            _ => content,
        };
        let version: String = Sha256::digest(&content)
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let content = match content {
            Cow::Borrowed(of_the_program) => Bytes::from_static(of_the_program),
            Cow::Owned(read) => Bytes::from(read),
        };

        Some(Made {
            content: Packed::of(content),
            tag: HeaderValue::from_str(&format!("W/\"{version}\"")).ok()?,
            version,
        })
    }

    /// The style sheet `path`, which says `style`, as a browser is sent it: with the version of each file that it
    /// names, and without its comments. Whoever works on the theme finds the file in the browser as they wrote it.
    fn as_sent<'a>(&self, path: &str, style: &'a str, deep: usize) -> Cow<'a, str> {
        let style = if self.files.can_change() {
            Cow::Borrowed(style)
        } else {
            without_comments(style)
        };
        // A style may name another one, and that one the first: after three steps the names stay as they are written.
        let named = if deep < 3 {
            self.with_versions(path, &style, deep)
        } else {
            None
        };

        named.map_or(style, Cow::Owned)
    }

    /// `style` with the version of each file behind the address by which it names it, or `None` where it names none.
    fn with_versions(&self, path: &str, style: &str, deep: usize) -> Option<String> {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let mut written = String::new();
        let mut from = 0;
        for (at, address) in addresses_in(style) {
            let Some(named) = beside(folder, address) else { continue };
            let Some(made) = self.make(&named, deep + 1) else {
                continue;
            };
            let end = at + address.len();
            written.push_str(&style[from..end]);
            written.push_str("?v=");
            written.push_str(&made.version);
            from = end;
        }
        if from == 0 {
            return None;
        }
        written.push_str(&style[from..]);

        Some(written)
    }

    /// The answer to a request for `path`, which stands behind [`ASSETS`] in its address. `None` where there is no such
    /// file.
    pub(crate) fn answer(&self, path: &str, query: Option<&str>, headers: &HeaderMap) -> Option<Response> {
        let made = self.made(path)?;
        let named_right = query.and_then(|query| query.strip_prefix("v=")) == Some(&*made.version);
        let kind = kind_of(path);
        let is_packed = is_a_text(kind) && is_worth_it(made.content.plain());
        let mut answer = if is_had(headers, &made.tag) {
            StatusCode::NOT_MODIFIED.into_response()
        } else if is_packed {
            made.content.answer(headers)
        } else {
            made.content.plain().clone().into_response()
        };
        let all = answer.headers_mut();
        let told = if named_right { FOR_A_YEAR } else { ASK_AGAIN };
        all.insert(CACHE_CONTROL, HeaderValue::from_static(told));
        all.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
        // What is sent is what its name says, whatever somebody wrote into it.
        all.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
        all.insert(ETAG, made.tag.clone());
        if is_packed {
            varies(all);
        }

        Some(answer)
    }
}

fn address(path: &str, version: &str) -> String {
    format!("{ASSETS}{}?v={version}", utf8_percent_encode(path, AS_IT_IS))
}

fn is_a_style(path: &str) -> bool {
    path.ends_with(".css")
}

/// The addresses that a style sheet names: what stands in `url(…)` and behind `@import`, each with its place.
pub(crate) fn addresses_in(style: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = style[from..].find(['/', 'u', 'U', '@', '"', '\'']) {
        let at = from + at;
        let rest = &style[at..];
        from = if let Some(comment) = rest.strip_prefix("/*") {
            at + 2 + comment.find("*/").map_or(comment.len(), |end| end + 2)
        } else if starts_with(rest, "url(") && !is_a_letter_before(style, at) {
            let named = named(style, at + 4);
            found.extend((!named.address.is_empty()).then_some((named.begins, named.address)));
            named.ends
        } else if starts_with(rest, "@import") {
            let named = named(style, at + 7);
            // `@import url(…)` is found as any other.
            if named.in_quotes {
                found.push((named.begins, named.address));
                named.ends
            } else {
                at + 7
            }
        } else if rest.starts_with(['"', '\'']) {
            // A text, such as the content of a `::before`: what looks like an address in it is none.
            at + 1 + end_of_text(&rest[1..], rest.as_bytes()[0])
        } else {
            at + 1
        };
    }

    found
}

/// An address in a style sheet.
struct Named<'a> {
    address: &'a str,
    begins: usize,
    /// Where the style goes on: behind the address, and behind the quote that ends it.
    ends: usize,
    in_quotes: bool,
}

/// The address that stands at `from`, with or without quotes around it. It is empty where nothing ends it.
fn named(style: &str, from: usize) -> Named<'_> {
    let rest = &style[from..];
    let begins = from + (rest.len() - rest.trim_start().len());
    let rest = &style[begins..];
    let quote = rest.chars().next().filter(|first| matches!(first, '"' | '\''));
    let begins = begins + quote.map_or(0, char::len_utf8);
    let rest = &style[begins..];
    let end = match quote {
        Some(quote) => rest.find(quote),
        None => rest.find(|letter: char| letter == ')' || letter == ';' || letter.is_whitespace()),
    };
    let address = end.map_or("", |end| &rest[..end]);

    Named {
        address,
        begins,
        ends: begins + address.len() + quote.map_or(0, |quote| if end.is_some() { quote.len_utf8() } else { 0 }),
        in_quotes: quote.is_some(),
    }
}

/// The path of the file that `address`, written in a style sheet in `folder`, names. `None` for an address that is no
/// file of the theme, or that names a version itself.
pub(crate) fn beside(folder: &str, address: &str) -> Option<String> {
    if address.is_empty() || address.contains([':', '?', '#', '\\', '%']) || address.starts_with('/') {
        return None;
    }
    let mut path: Vec<&str> = folder.split('/').filter(|part| !part.is_empty()).collect();
    for part in address.split('/') {
        match part {
            "." => {}
            ".." => {
                path.pop()?;
            }
            part => path.push(part),
        }
    }

    Some(path.join("/"))
}

/// Whether what has this type is a text. Pictures, films and most fonts are compressed in themselves.
fn is_a_text(kind: &str) -> bool {
    kind.starts_with("text/") || kind.ends_with("json") || kind.ends_with("xml")
}

/// The type of a file, by what its name ends in.
fn kind_of(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_addresses_in_a_style_are_found_where_a_browser_finds_them() {
        let style = "@import \"base.css\"; @import url(more.css);\n/* url(no.png) */\n\
                     @font-face { src: url( 'fonts/body.woff2' ) format(\"woff2\"), URL(fonts/body.woff) }\n\
                     .a::before { content: \"url(no.png)\"; background: url(\"a b.png\") }\n\
                     .curl { --my-url: x; background: url(data:image/png;base64,AAAA) } .b { c: url() } .d { e: url(";
        let found = addresses_in(style);
        for (at, address) in &found {
            assert_eq!(&style[*at..at + address.len()], *address);
        }

        assert_eq!(
            found.into_iter().map(|(_, address)| address).collect::<Vec<_>>(),
            [
                "base.css",
                "more.css",
                "fonts/body.woff2",
                "fonts/body.woff",
                "a b.png",
                "data:image/png",
            ]
        );
    }

    #[test]
    fn an_address_in_a_style_is_read_from_the_place_of_the_file() {
        for (folder, address, expected) in [
            ("", "fonts/body.woff2", Some("fonts/body.woff2")),
            ("css", "../fonts/body.woff2", Some("fonts/body.woff2")),
            ("css/deep", "./a.png", Some("css/deep/a.png")),
            ("", "../theme.json", None),
            ("css", "../../theme.json", None),
            ("", "/media/a.png", None),
            ("", "https://fonts.example/a.woff2", None),
            ("", "data:image/png", None),
            ("", "a.svg#icon", None),
            ("", "a.png?v=1", None),
        ] {
            assert_eq!(beside(folder, address).as_deref(), expected, "{folder} {address}");
        }
    }

    #[test]
    fn a_file_says_what_it_is_by_its_name() {
        for (path, expected) in [
            ("theme.css", "text/css; charset=utf-8"),
            ("js/menu.MJS", "text/javascript; charset=utf-8"),
            ("fonts/body.woff2", "font/woff2"),
            ("page.html", "application/octet-stream"),
            ("noname", "application/octet-stream"),
        ] {
            assert_eq!(kind_of(path), expected, "{path}");
        }
    }

    #[test]
    fn what_is_a_text_is_sent_compressed_and_nothing_else() {
        for path in [
            "a.css",
            "a.js",
            "a.json",
            "a.map",
            "a.svg",
            "a.txt",
            "a.xml",
            "a.webmanifest",
        ] {
            assert!(is_a_text(kind_of(path)), "{path}");
        }
        for path in [
            "a.woff2", "a.woff", "a.ttf", "a.png", "a.jpg", "a.webp", "a.ico", "a.mp4", "a.pdf", "a",
        ] {
            assert!(!is_a_text(kind_of(path)), "{path}");
        }
    }
}
