//! A picture of the library as a template has it, and the `<img>` that shows it.

use std::sync::Arc;

use laravel::view::minijinja::value::{Kwargs, Object, Value};
use laravel::view::minijinja::{Error, State};
use otwdesign_admin::{Attachment, Size};

use super::record::{Record, escaped, html, mistake, nothing, wrong};

/// The file of a picture, for a template.
#[derive(Debug)]
pub(crate) struct Picture(Arc<Attachment>);

impl Picture {
    /// `file` as a template has it. What isn't there, and what a browser doesn't draw as a picture, is nothing.
    pub(crate) fn of(file: Option<Arc<Attachment>>) -> Value {
        file.filter(|file| file.picture)
            .map_or_else(nothing, |file| Value::from_object(Self(file)))
    }
}

/// The names of a picture's parts.
const PARTS: [&str; 5] = ["alt", "height", "sizes", "url", "width"];

impl Object for Picture {
    fn get_value(self: &Arc<Self>, key: &Value) -> Option<Value> {
        key.as_str().and_then(|key| self.get_value_by_str(key))
    }

    fn get_value_by_str(self: &Arc<Self>, key: &str) -> Option<Value> {
        let file = &self.0;

        Some(match key {
            "alt" => file.alt.as_str().into(),
            "height" => file.height.into(),
            "sizes" => sizes(file)
                .map(|(url, width, height)| {
                    Record::of(
                        "a size of a picture",
                        url,
                        [("url", url.into()), ("width", width.into()), ("height", height.into())],
                    )
                })
                .collect(),
            "url" => file.url.as_str().into(),
            "width" => file.width.into(),
            other => wrong(format!("a picture has no `{other}`. It has: {}", PARTS.join(", "))),
        })
    }

    fn is_true(self: &Arc<Self>) -> bool {
        true
    }

    fn render(self: &Arc<Self>, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0.url)
    }
}

/// The smaller sizes of `file` that show all of it, the smallest first, and then the file itself: its address, its width
/// and its height. A size that was cut to another shape would show another picture, so it isn't among them.
fn sizes(file: &Attachment) -> impl Iterator<Item = (&str, u32, u32)> {
    let whole = file
        .width
        .zip(file.height)
        .filter(|(width, height)| *width > 0 && *height > 0);
    let smaller = file
        .sizes
        .iter()
        .filter(move |size| whole.is_some_and(|whole| is_of_the_same_shape(size, whole)))
        .map(|size| (size.url.as_str(), size.width, size.height));
    let itself = whole.map(|(width, height)| (file.url.as_str(), width, height));

    smaller.chain(itself)
}

/// The widest size of `file` that is at most `width` pixels wide: its address, its width and its height. The file itself,
/// where there is none or nobody knows how large it is.
pub(crate) fn no_wider_than(file: &Attachment, width: u32) -> (&str, Option<(u32, u32)>) {
    sizes(file)
        .filter(|(_, its, _)| *its <= width)
        .max_by_key(|(_, its, _)| *its)
        .map_or((&file.url, None), |(url, width, height)| (url, Some((width, height))))
}

/// Whether `size` is the whole picture made smaller: a pixel is lost where its height is rounded.
fn is_of_the_same_shape(size: &Size, (width, height): (u32, u32)) -> bool {
    let expected = u64::from(size.width) * u64::from(height);
    let is = u64::from(size.height) * u64::from(width);

    expected.abs_diff(is) <= u64::from(width.max(height))
}

/// `image(entry.image, sizes="100vw", class="cover", eager=true, alt="")`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the template engine hands them over by value"
)]
pub(crate) fn image(_: &State<'_, '_>, picture: Value, how: Kwargs) -> Result<Value, Error> {
    let (shown, class): (Option<&str>, Option<&str>) = (how.get("sizes")?, how.get("class")?);
    let (eager, alt): (Option<bool>, Option<&str>) = (how.get("eager")?, how.get("alt")?);
    how.assert_all_used().map_err(|error| {
        mistake(format!(
            "`image` takes a picture, and then `sizes`, `class`, `eager` and `alt`: {error}"
        ))
    })?;
    if picture.is_none() {
        return Ok(html(""));
    }
    let Some(Picture(file)) = picture.downcast_object_ref::<Picture>() else {
        return Err(mistake(format!(
            "`image` takes a picture, such as `entry.image`, and was given {}",
            picture.kind()
        )));
    };

    Ok(html(tag(file, shown, class, eager == Some(true), alt)))
}

fn tag(file: &Attachment, shown: Option<&str>, class: Option<&str>, eager: bool, alt: Option<&str>) -> String {
    let mut tag = format!("<img src=\"{}\"", escaped(&file.url));
    let mut add = |name: &str, value: &str| {
        tag.push_str(&format!(" {name}=\"{}\"", escaped(value)));
    };
    let all: Vec<_> = sizes(file).collect();
    if all.len() > 1 {
        // A browser takes the address up to the first space, and a comma at its end for the next one.
        let each = all.iter().map(|(url, width, _)| format!("{} {width}w", in_a_list(url)));
        add("srcset", &each.collect::<Vec<_>>().join(", "));
        add("sizes", shown.unwrap_or("100vw"));
    }
    if let Some((width, height)) = file.width.zip(file.height) {
        add("width", &width.to_string());
        add("height", &height.to_string());
    }
    add("alt", alt.unwrap_or(&file.alt));
    if let Some(class) = class {
        add("class", class);
    }
    if eager {
        add("fetchpriority", "high");
    } else {
        add("loading", "lazy");
        add("decoding", "async");
    }
    tag.push('>');

    tag
}

/// An address within a list of them, where a space and a comma mean something.
fn in_a_list(url: &str) -> String {
    url.replace(' ', "%20").replace(',', "%2C")
}

#[cfg(test)]
mod tests {
    use laravel::view::minijinja::{Environment, context};

    use super::*;

    fn size(name: &str, url: &str, width: u32, height: u32) -> Size {
        Size {
            name: name.to_owned(),
            label: name.to_owned(),
            url: url.to_owned(),
            width,
            height,
        }
    }

    fn photo() -> Attachment {
        let mut photo = Attachment::new("/media/1/photo.jpg", "photo.jpg", "image/jpeg");
        photo.picture = true;
        photo.alt = "A \"red\" bridge".to_owned();
        (photo.width, photo.height) = (Some(1500), Some(1001));
        photo.sizes = vec![
            size("thumbnail", "/media/1/photo-150.jpg", 150, 150),
            size("medium", "/media/1/photo-300.jpg", 300, 200),
            size("large", "/media/1/photo,1024.jpg", 1024, 683),
        ];

        photo
    }

    fn drawn(template: &str, file: Option<Attachment>) -> Result<String, String> {
        let mut environment = Environment::new();
        environment.add_function("image", image);
        environment.add_template("page.html", template).unwrap();
        let picture = Picture::of(file.map(Arc::new));

        environment
            .get_template("page.html")
            .unwrap()
            .render(context! { picture })
            .map_err(|error| format!("{error:#}"))
    }

    #[test]
    fn a_picture_is_fetched_in_the_size_that_a_screen_needs() {
        assert_eq!(
            drawn("{{ image(picture, sizes='50vw', class='cover') }}", Some(photo())).unwrap(),
            "<img src=\"/media/1/photo.jpg\" srcset=\"/media/1/photo-300.jpg 300w, /media/1/photo%2C1024.jpg 1024w, \
             /media/1/photo.jpg 1500w\" sizes=\"50vw\" width=\"1500\" height=\"1001\" \
             alt=\"A &quot;red&quot; bridge\" class=\"cover\" loading=\"lazy\" decoding=\"async\">"
        );
        let said = drawn("{{ image(picture, eager=true, alt='') }}", Some(photo())).unwrap();
        assert!(said.ends_with("alt=\"\" fetchpriority=\"high\">"), "{said}");
    }

    #[test]
    fn a_picture_whose_size_nobody_knows_is_shown_as_it_is() {
        let mut drawing = Attachment::new("/media/2/logo.svg", "logo.svg", "image/svg+xml");
        drawing.picture = true;

        assert_eq!(
            drawn("{{ image(picture) }}", Some(drawing)).unwrap(),
            "<img src=\"/media/2/logo.svg\" alt=\"\" loading=\"lazy\" decoding=\"async\">"
        );
    }

    #[test]
    fn where_there_is_no_picture_nothing_is_printed() {
        let mut paper = Attachment::new("/media/3/prices.pdf", "prices.pdf", "application/pdf");
        for file in [None, Some(paper.clone())] {
            assert_eq!(
                drawn("[{{ image(picture) }}{% if picture %}x{% endif %}]", file).unwrap(),
                "[]"
            );
        }
        paper.picture = true;
        assert_eq!(
            drawn(
                "{{ picture|safe }}{% if picture.width is none %}!{% endif %}",
                Some(paper)
            )
            .unwrap(),
            "/media/3/prices.pdf!"
        );
    }

    #[test]
    fn what_is_wrong_with_a_picture_is_said() {
        for (template, expected) in [
            (
                "{{ picture.src }}",
                "a picture has no `src`. It has: alt, height, sizes, url, width",
            ),
            (
                "{{ image('photo.jpg') }}",
                "`image` takes a picture, such as `entry.image`, and was given string",
            ),
            (
                "{{ image(picture, klass='x') }}",
                "`image` takes a picture, and then `sizes`, `class`, `eager` and `alt`",
            ),
        ] {
            let said = drawn(template, Some(photo())).unwrap_err();
            assert!(said.contains(expected), "{template}: {said}");
        }
        assert_eq!(
            drawn(
                "{% for size in picture.sizes %}{{ size.width }}x{{ size.height }} {% endfor %}",
                Some(photo())
            )
            .unwrap(),
            "300x200 1024x683 1500x1001 "
        );
    }
}
