//! All entries of a type that stand under each other, as a page reads them: what is above one, below it and beside it.

use laravel::time::Timestamp;
use laravel::view::minijinja::value::Value;

use super::record::Record;

/// The public entries of a type in reading order: each one behind the one it stands under.
#[derive(Debug, Clone, Default)]
pub(crate) struct Tree(Vec<Node>);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) id: i64,
    /// What it is called. In a tree that a page is drawn with it is never empty.
    pub(crate) title: String,
    pub(crate) url: String,
    /// When it was last changed, where that is known.
    pub(crate) updated_at: Option<Timestamp>,
    /// How many stand above it.
    pub(crate) level: usize,
}

impl FromIterator<Node> for Tree {
    /// One that no address leads to is left out: a link to it would lead nowhere. What stands below it is one higher then.
    fn from_iter<T: IntoIterator<Item = Node>>(nodes: T) -> Self {
        let mut left_out: Vec<usize> = Vec::new();
        let kept = nodes.into_iter().filter_map(|mut node| {
            left_out.retain(|level| *level < node.level);
            if node.url.is_empty() {
                left_out.push(node.level);
                return None;
            }
            node.level -= left_out.len();

            Some(node)
        });

        Self(kept.collect())
    }
}

impl Tree {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn nodes(&self) -> &[Node] {
        &self.0
    }

    /// What is on the page `number` of a list of them all, where each shows as many as `each`. The first page is 1.
    pub(crate) fn page(&self, number: u64, each: u64) -> Vec<&Node> {
        let before = number.saturating_sub(1).saturating_mul(each);
        let [before, each] = [before, each].map(|nodes| usize::try_from(nodes).unwrap_or(usize::MAX));

        self.0.iter().skip(before).take(each).collect()
    }

    /// Gives each one the title that `titled` has for what somebody typed.
    pub(crate) fn fill_in_titles(&mut self, titled: impl Fn(&str) -> String) {
        for node in &mut self.0 {
            node.title = titled(&node.title);
        }
    }

    /// Those that stand right below `parent`, or under no other where there is none.
    pub(crate) fn right_below(&self, parent: Option<i64>) -> impl Iterator<Item = &Node> {
        let below = parent.map_or(&self.0[..], |parent| self.below(parent));
        // The first one stands as high as any.
        let level = below.first().map(|first| first.level);

        below.iter().filter(move |node| Some(node.level) == level)
    }

    fn place(&self, id: i64) -> Option<usize> {
        self.0.iter().position(|node| node.id == id)
    }

    /// What `id` stands under, from the top down.
    pub(crate) fn above(&self, id: i64) -> Vec<&Node> {
        let Some(place) = self.place(id) else {
            return Vec::new();
        };
        let mut above = Vec::new();
        let mut level = self.0[place].level;
        for node in self.0[..place].iter().rev() {
            if node.level < level {
                level = node.level;
                above.push(node);
            }
        }
        above.reverse();

        above
    }

    /// The one before `id` and the one behind it, in reading order.
    pub(crate) fn beside(&self, id: i64) -> [Option<&Node>; 2] {
        let Some(place) = self.place(id) else {
            return [None, None];
        };

        [
            place.checked_sub(1).map(|before| &self.0[before]),
            self.0.get(place + 1),
        ]
    }

    /// What stands below `id`, at any depth.
    fn below(&self, id: i64) -> &[Node] {
        let Some(place) = self.place(id) else {
            return &[];
        };
        let below = &self.0[place + 1..];
        let end = below
            .iter()
            .position(|node| node.level <= self.0[place].level)
            .unwrap_or(below.len());

        &below[..end]
    }

    /// The whole tree for a template, where `here` is the entry that is shown.
    pub(crate) fn whole(&self, here: Option<i64>) -> Value {
        self.branches(&self.0, here)
    }

    /// What stands under `id`, for a template.
    pub(crate) fn children(&self, id: i64, here: Option<i64>) -> Value {
        self.branches(self.below(id), here)
    }

    /// `nodes`, of which the first stands as high as any, each with those below it.
    fn branches(&self, nodes: &[Node], here: Option<i64>) -> Value {
        let mut above: Vec<i64> = Vec::new();
        if let Some(here) = here {
            above = self.above(here).iter().map(|node| node.id).collect();
        }

        branches(nodes, &|node| (here == Some(node.id), above.contains(&node.id)))
    }
}

/// `nodes` as items of a menu, each with those below it. `marks` says of one whether the page shown is that one, and whether
/// it stands somewhere under it.
fn branches(nodes: &[Node], marks: &impl Fn(&Node) -> (bool, bool)) -> Value {
    let mut items = Vec::new();
    let mut rest = nodes;
    while let Some((node, behind)) = rest.split_first() {
        let below = behind
            .iter()
            .position(|next| next.level <= node.level)
            .unwrap_or(behind.len());
        let (current, above) = marks(node);
        items.push(item(
            &node.title,
            &node.url,
            (current, current || above),
            false,
            branches(&behind[..below], marks),
        ));
        rest = &behind[below..];
    }

    items.into_iter().collect()
}

/// An item of a menu: a link, whether it leads to the page that is shown or to one above it, whether it opens in a new tab,
/// and the items below it.
pub(crate) fn item(title: &str, url: &str, (current, active): (bool, bool), new_tab: bool, children: Value) -> Value {
    Record::of(
        "an item of a menu",
        title,
        [
            ("title", title.into()),
            ("url", url.into()),
            ("current", current.into()),
            ("active", active.into()),
            ("new_tab", new_tab.into()),
            ("children", children),
        ],
    )
}

#[cfg(test)]
mod tests {
    use laravel::view::minijinja::{Environment, context};

    use super::*;

    fn tree() -> Tree {
        [
            (1, "Start", 0),
            (2, "Install", 1),
            (3, "On a server", 2),
            (4, "Use", 1),
            (5, "Reference", 0),
        ]
        .into_iter()
        .map(|(id, title, level)| Node {
            updated_at: None,
            id,
            title: title.to_owned(),
            url: format!("/docs/{id}"),
            level,
        })
        .collect()
    }

    #[test]
    fn what_is_above_below_and_beside_an_entry_is_read_from_the_order() {
        let tree = tree();
        let above = |id| tree.above(id).iter().map(|node| node.id).collect::<Vec<_>>();
        let beside = |id| tree.beside(id).map(|node| node.map(|node| node.id));

        assert_eq!(
            (above(3), above(4), above(1), above(99)),
            (vec![1, 2], vec![1], vec![], vec![])
        );
        assert_eq!(beside(1), [None, Some(2)]);
        assert_eq!(beside(4), [Some(3), Some(5)]);
        assert_eq!(beside(5), [Some(4), None]);
        assert_eq!(beside(99), [None, None]);

        let right_below = |parent| tree.right_below(parent).map(|node| node.id).collect::<Vec<_>>();
        assert_eq!(right_below(None), [1, 5]);
        assert_eq!(right_below(Some(1)), [2, 4], "those below them stand in between");
        assert_eq!(right_below(Some(2)), [3]);
        assert_eq!((right_below(Some(5)), right_below(Some(99))), (vec![], vec![]));
    }

    #[test]
    fn a_page_of_it_has_as_many_as_it_shows_and_one_behind_the_last_has_none() {
        let tree = tree();
        let page = |number, each| tree.page(number, each).iter().map(|node| node.id).collect::<Vec<_>>();

        assert_eq!((page(1, 2), page(2, 2), page(3, 2)), (vec![1, 2], vec![3, 4], vec![5]));
        assert_eq!((page(4, 2), page(u64::MAX, u64::MAX)), (vec![], vec![]));
    }

    #[test]
    fn what_no_address_leads_to_is_left_out_and_what_is_below_it_is_higher() {
        let of = |nodes: &[(i64, usize, bool)]| -> Vec<(i64, usize)> {
            let tree: Tree = nodes
                .iter()
                .map(|&(id, level, has_an_address)| Node {
                    updated_at: None,
                    id,
                    title: String::new(),
                    url: if has_an_address {
                        format!("/{id}")
                    } else {
                        String::new()
                    },
                    level,
                })
                .collect();

            tree.nodes().iter().map(|node| (node.id, node.level)).collect()
        };

        assert_eq!(
            of(&[
                (1, 0, true),
                (2, 1, false),
                (3, 2, true),
                (4, 3, false),
                (5, 4, true),
                (6, 2, true),
                (7, 1, true),
                (8, 0, false),
                (9, 1, true),
                (10, 0, true),
            ]),
            [(1, 0), (3, 1), (5, 2), (6, 1), (7, 1), (9, 0), (10, 0)]
        );
    }

    #[test]
    fn a_template_goes_down_the_tree_and_sees_where_it_is() {
        let mut environment = Environment::new();
        let page = "{% macro list(items) %}{% for item in items %}[{{ item.title }}{% if item.current %}!\
                    {% elif item.active %}*{% endif %}{{ list(item.children) }}]{% endfor %}{% endmacro %}{{ list(tree) }}";
        environment.add_template("page.html", page).unwrap();
        let drawn = |tree: Value| {
            environment
                .get_template("page.html")
                .unwrap()
                .render(context! { tree })
                .unwrap()
        };

        assert_eq!(
            drawn(tree().whole(Some(2))),
            "[Start*[Install![On a server]][Use]][Reference]"
        );
        assert_eq!(drawn(tree().children(1, Some(1))), "[Install[On a server]][Use]");
        assert_eq!(drawn(tree().children(5, None)), "");
        assert_eq!(drawn(Tree::default().whole(None)), "");
    }
}
