//! Something to read on the example site: a bakery that doesn't exist, its blog, its pages and the handbook of its machines.

use laravel::console::{Console, command};
use laravel::db::{self, values};
use laravel::model::create;
use laravel::time::ToSpan;
use otwdesign_content::{Entry, Kind, Status};
use spatie_tags::{HasTags, Tag, Tags};

use crate::models::Account;

/// The numbers of the two pictures that the site's library has.
const HILLS: i64 = 1;
const SEA: i64 = 2;

/// A post: its title, what is written in it, its summary, its picture, its category and its tags.
struct Post {
    title: &'static str,
    body: &'static str,
    excerpt: &'static str,
    picture: Option<i64>,
    category: &'static str,
    tags: &'static [&'static str],
}

/// A page or a chapter with those below it.
struct Below {
    title: &'static str,
    body: &'static str,
    children: &'static [Below],
}

/// The latest first.
const POSTS: [Post; 13] = [
    Post {
        title: "Everything a text can hold",
        body: EVERYTHING,
        excerpt: "Headings, lists, a table, code, quotes and pictures: each of them once.",
        picture: Some(HILLS),
        category: "News",
        tags: &["Rye", "Ovens"],
    },
    Post {
        title: "We open at seven from June on",
        body: "<p>Half of the village leaves for work before we unlock the door. From June on we open at seven, from Tuesday to \
               Saturday.</p><p>The first loaves come out of the oven at half past six. Whoever smells them may knock.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &[],
    },
    Post {
        title: "A rye loaf that keeps for a week",
        body: "<p>Rye holds water better than wheat does, and that is the whole secret.</p><h2>The evening before</h2>\
               <p>Stir the starter, the flour and the water together, and leave them where it is warm.</p>\
               <h2>In the morning</h2><p>Add the salt, shape the loaf, and let it rest for an hour.</p>\
               <p>Bake it dark. A pale rye loaf is an unfinished one.</p>",
        excerpt: "Rye holds water better than wheat does, and that is the whole secret.",
        picture: Some(SEA),
        category: "Recipes",
        tags: &["Rye", "Sourdough"],
    },
    Post {
        title: "What the old oven taught us",
        body: "<p>It was built in 1924, and it never had a number that was right.</p><p>So we learned to put a hand in.</p>",
        excerpt: "",
        picture: Some(HILLS),
        category: "News",
        tags: &["Ovens"],
    },
    Post {
        title: "How to feed a sourdough starter",
        body: "<p>Once a day, with as much flour as there is starter, and as much water as there is flour.</p>\
               <ul><li>Throw half of it away first.</li><li>Use flour that wasn't bleached.</li><li>Keep it out of the sun.</li></ul>",
        excerpt: "",
        picture: None,
        category: "Recipes",
        tags: &["Sourdough"],
    },
    Post {
        title: "Plum cake for a long table",
        body: "<p>Two kilos of plums, and nobody has to count slices.</p>",
        excerpt: "",
        picture: Some(SEA),
        category: "Recipes",
        tags: &[],
    },
    Post {
        title: "Where our flour comes from",
        body: "<p>From a mill that is eleven kilometres away. We can hear when it doesn't run.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &["Rye"],
    },
    Post {
        title: "The day the starter climbed out of its jar",
        body: "<p>It had been a warm night.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &["Sourdough"],
    },
    Post {
        title: "Rolls for a whole street",
        body: "<p>Two hundred and forty of them, before breakfast.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &[],
    },
    Post {
        title: "Why we don't slice bread",
        body: "<p>A loaf that is cut is old by the evening. Ask us for a knife instead.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &[],
    },
    Post {
        title: "Butter biscuits in an hour",
        body: "<p>Flour, butter, sugar: three, two, one.</p>",
        excerpt: "",
        picture: Some(HILLS),
        category: "Recipes",
        tags: &[],
    },
    Post {
        title: "A book about bread",
        body: "<p>We read it on a Monday, when we are closed.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &[],
    },
    Post {
        title: "Hello",
        body: "<p>This is our first post. We bake, and now we write as well.</p>",
        excerpt: "",
        picture: None,
        category: "News",
        tags: &[],
    },
];

const EVERYTHING: &str = r#"<p>This post has each thing once that somebody can write into a text. It is for whoever makes the site look good.</p>
<h2>Words</h2>
<p>Some are <strong>strong</strong>, some are <em>soft</em>, some lead <a href="/about">to another page</a>, and some are <code>for a machine</code>.</p>
<blockquote><p>Bread is the only thing that gets better when somebody else makes it.</p></blockquote>
<h3>A list</h3>
<ul><li>Flour</li><li>Water<ul><li>Cold in summer</li><li>Warm in winter</li></ul></li><li>Salt</li></ul>
<h3>A list with numbers</h3>
<ol><li>Mix</li><li>Wait</li><li>Bake</li></ol>
<h2>Pictures</h2>
<p><img class="alignleft" src="/pictures/hills.svg" alt="Green hills" width="320" height="160">This text stands beside a picture. There is enough of it to run around the picture and go on below it, so that one sees how much room is left between the two, and what becomes of the last line where the picture ends. On a narrow screen there may be no room for both.</p>
<figure><img src="/pictures/sea.svg" alt="The sea in the evening" width="640" height="320"><figcaption>A picture with words below it.</figcaption></figure>
<h2>A table</h2>
<table><thead><tr><th scope="col">Loaf</th><th scope="col">Flour</th><th scope="col">Hours</th><th scope="col">Keeps for</th></tr></thead><tbody><tr><td>Rye</td><td>Rye and a little wheat</td><td>14</td><td>A week</td></tr><tr><td>Rolls</td><td>Wheat</td><td>3</td><td>A morning</td></tr><tr><td colspan="4">Nobody sells what is left. It goes to the hens.</td></tr></tbody></table>
<h2>Code</h2>
<pre><code class="language-rust">/// How much water a dough takes.
fn water(flour: f64, is_rye: bool) -> f64 { if is_rye { flour * 0.85 } else { flour * 0.65 } } // and a line that is longer than a phone is wide
</code></pre>
<figure class="code">
<figcaption>src/dough.rs</figcaption>
<pre><code class="language-rust">let rye = water(500.0, true);</code></pre>
</figure>
<h2>Notes</h2>
<aside class="note">
<p><strong>Note:</strong> The oven stays warm until noon.</p>
</aside>
<aside class="note is-tip">
<p><strong>Tip:</strong> Weigh the water as well.</p>
</aside>
<aside class="note is-warning">
<p><strong>Warning:</strong> The handle is hot. It was hot yesterday too.</p>
</aside>
<hr>
<p>That is all of it.</p>"#;

const PAGES: [Below; 2] = [
    Below {
        title: "About",
        body: "<p>Four people, one oven, and a door that sticks when it rains.</p>",
        children: &[
            Below {
                title: "Team",
                body: "<p>Whoever gets up first lights the oven.</p>",
                children: &[],
            },
            Below {
                title: "Opening hours",
                body: "<table><tbody><tr><th>Tuesday to Friday</th><td>7:00 to 18:00</td></tr><tr><th>Saturday</th>\
                       <td>7:00 to 13:00</td></tr></tbody></table>",
                children: &[],
            },
        ],
    },
    Below {
        title: "Legal notice",
        body: "<p>This bakery doesn't exist.</p>",
        children: &[],
    },
];

const DOCS: [Below; 2] = [
    Below {
        title: "The big oven",
        body: "<p>Everything about the machine at the back.</p>",
        children: &[
            Below {
                title: "Heat it up",
                body: "<p>It takes two hours.</p><h2>Before you start</h2><p>Look whether the chimney is open.</p>\
                       <h2>The first fire</h2><p>Small wood first.</p><h3>In winter</h3><p>Begin an hour earlier.</p>",
                children: &[Below {
                    title: "When it smokes",
                    body: "<p>Close the door, and open the window.</p>",
                    children: &[],
                }],
            },
            Below {
                title: "Clean it",
                body: "<p>On Mondays, when it is cold.</p>",
                children: &[],
            },
        ],
    },
    Below {
        title: "The mixer",
        body: "<p>It is louder than it looks.</p>",
        children: &[],
    },
];

/// Write posts, pages and docs for the example site, by the first test account.
#[command("e2e:write")]
async fn write(console: &mut Console) -> laravel::Result<()> {
    let author = Account::query()
        .first()
        .await?
        .ok_or_else(|| laravel::Error::msg("Run e2e:seed first"))?;
    let now = laravel::now().timestamp();
    for (ago, post) in (1_i64..).zip(&POSTS) {
        let entry = create!(Entry {
            kind: Kind::Post,
            title: post.title,
            slug: slug(post.title),
            body: post.body,
            excerpt: post.excerpt,
            status: Status::Publish,
            author_id: author.id,
            featured_media: post.picture,
            published_at: now.saturating_sub((ago * 24 * 5).hours())?,
            month: 0,
        })
        .await?;
        let mut terms = vec![term("content_category", post.category).await?];
        for tag in post.tags {
            terms.push(term("content_tag", tag).await?);
        }
        entry.taggable().attach(&terms).await?;
    }
    let mut written = 0;
    for (kind, tops) in [(Kind::Page, &PAGES), (Kind::own("docs"), &DOCS)] {
        // Each with the key of the one it stands under, and its place there.
        let mut waiting: Vec<(&Below, Option<i64>, i32)> =
            (0..).zip(tops).map(|(place, top)| (top, None, place)).collect();
        while let Some((below, parent, place)) = waiting.pop() {
            let entry = create!(Entry {
                kind: kind,
                title: below.title,
                slug: slug(below.title),
                body: below.body,
                excerpt: "",
                status: Status::Publish,
                author_id: author.id,
                parent_id: parent,
                menu_order: place,
                published_at: now.saturating_sub(1.hours())?,
                month: 0,
            })
            .await?;
            waiting.extend(
                (0..)
                    .zip(below.children)
                    .map(|(place, child)| (child, Some(entry.id), place)),
            );
            written += 1;
        }
    }
    db::table("content_terms")
        .filter(db::col("slug").eq("recipes"))
        .update(values! { description: "What we bake at home." })
        .await?;
    console.line(format!("Wrote {} posts and {written} pages and docs", POSTS.len()));

    Ok(())
}

/// The key of the category or tag of this name.
async fn term(kind: &str, name: &str) -> laravel::Result<i64> {
    Ok(Tags::<Tag>::new("en")?.find_or_create(name, Some(kind)).await?.id)
}

fn slug(title: &str) -> String {
    let words = title.to_lowercase().replace('\'', "");
    let words: Vec<&str> = words
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();

    words.join("-")
}
