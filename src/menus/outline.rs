//! A menu as it is kept: a list of items in the order one reads them, each with how many stand above it.
//!
//! So nothing in a menu stands under itself, whatever two people send at one moment, and what stands below an item are those
//! behind it, up to the next one that stands as high.

/// The most items a menu has.
pub(crate) const MOST_ITEMS: usize = 200;

/// The most levels a menu has: an item at the top, and four below it.
pub(crate) const MOST_LEVELS: usize = 5;

/// Where what stands below the item at `place` ends: the place behind the last of them.
pub(crate) fn end_below(levels: &[usize], place: usize) -> usize {
    let behind = &levels[place + 1..];
    let below = behind.iter().position(|level| *level <= levels[place]);

    place + 1 + below.unwrap_or(behind.len())
}

/// The levels of those items that stay, in their order, when the others are taken out: what stood below one of those takes its
/// place, as high as it stood.
///
/// Where a level was left out, as only something else can have stored it, the item stands right below the one above it.
pub(crate) fn without(levels: &[usize], stays: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut left = Vec::with_capacity(levels.len());
    // Those above the item that is looked at: as high as each stood, and how high what is right below it stands.
    let mut above: Vec<(usize, usize)> = Vec::new();
    for (place, &level) in levels.iter().enumerate() {
        while above.last().is_some_and(|(last, _)| *last >= level) {
            above.pop();
        }
        let now = above.last().map_or(0, |(_, below)| *below);
        let does = stays(place);
        if does {
            left.push(now);
        }
        above.push((level, now + usize::from(does)));
    }

    left
}

/// What `made` makes of each of `items`, of which the first stands as high as any, with what it made of those below it.
pub(crate) fn nested<T, M>(
    items: &[T],
    level: &impl Fn(&T) -> usize,
    made: &mut impl FnMut(&T, Vec<M>) -> M,
) -> Vec<M> {
    let mut all = Vec::new();
    let mut rest = items;
    while let Some((item, behind)) = rest.split_first() {
        let below = behind
            .iter()
            .position(|next| level(next) <= level(item))
            .unwrap_or(behind.len());
        let children = nested(&behind[..below], level, made);
        all.push(made(item, children));
        rest = &behind[below..];
    }

    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_item_is_made_with_those_below_it() {
        let items = [("a", 0), ("b", 1), ("c", 2), ("d", 1), ("e", 0)];
        let made = nested(&items, &|(_, level)| *level, &mut |(name, _), below: Vec<String>| {
            format!("{name}({})", below.join(" "))
        });

        assert_eq!(made, ["a(b(c()) d())", "e()"]);
    }

    #[test]
    fn what_stands_below_an_item_is_behind_it_up_to_the_next_that_stands_as_high() {
        let levels = [0, 1, 2, 1, 0, 0, 1];
        let ends: Vec<usize> = (0..levels.len()).map(|place| end_below(&levels, place)).collect();

        assert_eq!(ends, [4, 3, 3, 4, 5, 7, 7]);
    }

    #[test]
    fn what_stood_below_an_item_that_goes_takes_its_place() {
        let without_those = |levels: &[usize], gone: &[usize]| without(levels, |place| !gone.contains(&place));

        assert_eq!(without_those(&[0, 1, 2, 1, 0], &[]), [0, 1, 2, 1, 0]);
        assert_eq!(without_those(&[0, 1, 2, 1, 0], &[0]), [0, 1, 0, 0]);
        assert_eq!(without_those(&[0, 1, 2, 1, 0], &[1]), [0, 1, 1, 0]);
        assert_eq!(without_those(&[0, 1, 2, 1, 0], &[0, 1]), [0, 0, 0]);
        assert_eq!(without_those(&[0, 1, 2, 3, 2, 1], &[1, 2]), [0, 1, 1, 1]);
        assert_eq!(without_those(&[0, 1, 2], &[0, 1, 2]), Vec::<usize>::new());
        assert_eq!(without_those(&[], &[]), Vec::<usize>::new());
    }

    #[test]
    fn a_list_that_something_else_stored_has_no_level_left_out_afterwards() {
        let all = |levels: &[usize]| without(levels, |_| true);

        assert_eq!(all(&[3, 3, 7, 5, 0]), [0, 0, 1, 1, 0]);
        assert_eq!(all(&[0, 4, 2, 4]), [0, 1, 1, 2]);
    }
}
