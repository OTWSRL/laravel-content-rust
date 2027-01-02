//! What helps whoever reads a post: how long it takes, a link to send it to somebody, and a notice that stays until it was read.
//! A package of its own, which knows the content package and no theme.
//!
//! It is the example of a package that puts something at the places of a theme's pages.

use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::view::{Html, csp_nonce};
use otwdesign_admin::{HtmlPiece, read_html};
use otwdesign_content::{Brief, Kind, Place, RegistersContent, ShownPage};

use crate::pages::{segment, text};

/// How many words somebody reads in a minute.
const WORDS: usize = 220;

/// Registers the package, beside the content package's own provider.
pub struct ReaderServiceProvider;

impl ServiceProvider for ReaderServiceProvider {
    fn register(&self, app: &mut Registrar) {
        app.content()
            .place(Place::BeforeEntry, reading_time)
            .place(Place::AfterEntry, send)
            .place(Place::Foot, notice);
    }
}

/// The post that the page shows, when it shows one.
fn post(page: &ShownPage) -> Option<&Brief> {
    page.entry().filter(|entry| entry.kind == Kind::Post)
}

/// How long the post takes to read. It is drawn with the page and kept with it.
async fn reading_time(page: ShownPage) -> laravel::Result<Option<Html>> {
    let Some(body) = post(&page).and(page.body()) else {
        return Ok(None);
    };
    let words: usize = read_html(body)
        .filter_map(|piece| match piece {
            HtmlPiece::Text(text) => Some(text.split_whitespace().count()),
            _ => None,
        })
        .sum();

    Ok(Some(Html::raw(format!(
        "<p class=\"quiet reading-time\">{} min to read</p>",
        words.div_ceil(WORDS).max(1)
    ))))
}

/// A link that sends the address of the post to somebody.
async fn send(page: ShownPage) -> laravel::Result<Option<Html>> {
    let Some(post) = post(&page) else {
        return Ok(None);
    };
    let whole = laravel::url::to(page.url());
    let address = format!("mailto:?subject={}&body={}", segment(&post.title), segment(&whole));

    Ok(Some(Html::raw(format!(
        "<p class=\"send\"><a href=\"{}\">Send this to somebody</a></p>",
        text(&address)
    ))))
}

/// A notice for whoever hasn't read it yet, which only their browser knows. So every page has it, hidden, and a script shows it:
/// the page stays the same for everybody, and is kept.
async fn notice(_: ShownPage) -> laravel::Result<Html> {
    let nonce = csp_nonce().map_or_else(String::new, |nonce| format!(" nonce=\"{}\"", text(&nonce)));

    Ok(Html::raw(format!("{NOTICE}<script{nonce}>{SHOWS_IT}</script>")))
}

const NOTICE: &str = r#"<aside class="notice" aria-label="Notice" style="max-width:42rem;margin:auto;padding:0 1rem" hidden>
<p>From June on we open at seven. <button type="button">I have read it</button></p>
</aside>
"#;

const SHOWS_IT: &str = "
(notice => {
    notice.hidden = localStorage.getItem('notice') === 'read';
    notice.querySelector('button').addEventListener('click', () => {
        localStorage.setItem('notice', 'read');
        notice.hidden = true;
    });
})(document.querySelector('.notice'));
";
