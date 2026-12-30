//! Who may do what to which entry: WordPress's rules for posts and pages.
//!
//! A capability says what a person may do, and the entry says to whom: `edit_posts` opens a
//! person's own drafts, `edit_others_posts` everyone else's, `edit_published_posts` what is
//! already published. Every rule here is asked with the entry in hand, by the list, the form,
//! the save and the bulk actions alike, so that no door is wider than another.

use laravel::time::Timestamp;

use crate::entry::Status;

/// Whose entries a person is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Sight {
    /// The person's own key.
    pub(crate) me: i64,
    /// `edit_others_posts`: every entry, whoever wrote it.
    pub(crate) others: bool,
    /// `delete_others_posts`: other people's entries in the Trash that were public before. The
    /// person could have moved them there, so they are shown them there, to restore them.
    pub(crate) bin: bool,
}

/// What a rule needs to know of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Standing {
    pub(crate) author_id: i64,
    pub(crate) status: Status,
    /// The status an entry in the Trash had before, which decides who may restore and delete it.
    pub(crate) trashed_status: Option<Status>,
    /// The entry's date, when it has one this version reads.
    pub(crate) published_at: Option<Timestamp>,
    /// Whether the row is one this version doesn't know.
    odd: bool,
}

impl Standing {
    /// What the rules make of a row whose status is `status`, whose remembered status is
    /// `remembered` and whose date is `published_at`. `known` is the database's answer for the
    /// row to [`known`](crate::entry::known): whether it is a row this version could have
    /// written.
    ///
    /// A row that something else wrote in some other shape (under a status of its own, with a
    /// date that can't be read, published without the slug the public finds it by) is read as a
    /// draft, whatever else it says: it is not public, and it is shown only to someone who may
    /// edit other people's entries, who can open it and save it as something this version knows.
    pub(crate) fn of(
        author_id: i64,
        status: Status,
        remembered: Option<Status>,
        published_at: Option<Timestamp>,
        known: bool,
    ) -> Self {
        let odd = !known || status == Status::Unknown || remembered == Some(Status::Unknown) || published_at.is_none();

        Self {
            author_id,
            status: if odd { Status::Draft } else { status },
            trashed_status: if odd { None } else { remembered },
            published_at: if odd { None } else { published_at },
            odd,
        }
    }

    /// The same, from the texts a row holds.
    pub(crate) fn read(
        author_id: i64,
        status: &str,
        remembered: Option<&str>,
        published_at: Option<Timestamp>,
        known: bool,
    ) -> Self {
        let named = |name: &str| Status::named(name).unwrap_or(Status::Unknown);

        Self::of(author_id, named(status), remembered.map(named), published_at, known)
    }

    /// Whether the row is one this version doesn't know, read as a draft.
    pub(crate) fn is_odd(&self) -> bool {
        self.odd
    }

    /// The status that decides who may touch the entry. An entry in the Trash is judged by the
    /// status it had before: whoever may not delete a published post may not restore one
    /// either, or delete it for good.
    pub(crate) fn counts_as(&self) -> Status {
        match self.status {
            Status::Trash => self.trashed_status.unwrap_or(Status::Draft),
            status => status,
        }
    }

    /// Whether the entry is published or scheduled, or was when it went to the Trash. WordPress
    /// asks the same of both: a scheduled post is as good as published.
    pub(crate) fn published_like(&self) -> bool {
        self.counts_as() == Status::Publish
    }

    /// Whether the entry's date has come by `now`.
    fn due(&self, now: Timestamp) -> bool {
        self.published_at.is_some_and(|date| date <= now)
    }

    /// Whether the entry is public at `now`: published, and not for a later time. The same rule
    /// as [`public_at`](crate::entry::public_at), which asks it of the database.
    pub(crate) fn is_public(&self, now: Timestamp) -> bool {
        self.status == Status::Publish && self.due(now)
    }

    /// Whether the entry is published for a later time than `now`.
    pub(crate) fn is_scheduled(&self, now: Timestamp) -> bool {
        self.status == Status::Publish && !self.due(now)
    }

    pub(crate) fn in_trash(&self) -> bool {
        self.status == Status::Trash
    }

    /// Whether the entry is in the Trash and was public when it went there, or would be by `now`.
    fn binned_from_public(&self, now: Timestamp) -> bool {
        self.in_trash() && self.trashed_status == Some(Status::Publish) && self.due(now)
    }

    /// Whether the entry is shown to someone with `sight`: their own, what the public can read
    /// anyway, for someone who may delete other people's, what went to the Trash from there, and
    /// for someone who may edit other people's, everything. The one rule for every door: the
    /// list, the edit screen, the save and the bulk actions. It is
    /// [`shown_to`](crate::entry::shown_to), asked of a row in hand.
    pub(crate) fn shown_to(&self, sight: Sight, now: Timestamp) -> bool {
        sight.others
            || (!self.odd
                && (self.author_id == sight.me || self.is_public(now) || (sight.bin && self.binned_from_public(now))))
    }
}

/// What a person may do when writing entries of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Editing {
    /// The person's own key.
    pub(crate) me: i64,
    /// `edit_posts`: write entries of one's own.
    pub(crate) own: bool,
    /// `edit_others_posts`: write other people's.
    pub(crate) others: bool,
    /// `edit_published_posts`: change what is published.
    pub(crate) published: bool,
    /// `publish_posts`: publish, and choose the date.
    pub(crate) publish: bool,
    /// `delete_others_posts`, which adds to what the person is shown in the Trash.
    pub(crate) bin: bool,
}

impl Editing {
    /// Whether the person is shown the entry at all: their own, what they may edit of other
    /// people's, and what the public can read anyway. Someone else's draft is not theirs to
    /// read, so the list, its counts, its search and the parent picker leave it out, and every
    /// other door answers as if it weren't there.
    pub(crate) fn sees(&self, entry: &Standing, now: Timestamp) -> bool {
        entry.shown_to(self.sight(), now)
    }

    /// Whose entries the person is shown.
    pub(crate) fn sight(&self) -> Sight {
        Sight {
            me: self.me,
            others: self.others,
            bin: self.bin,
        }
    }

    /// Whether the person may open and save the entry.
    pub(crate) fn may_edit(&self, entry: &Standing) -> bool {
        self.own && (entry.author_id == self.me || self.others) && (!entry.published_like() || self.published)
    }

    /// The statuses the person's form may set for an entry that is `current` now (`None` for a
    /// new one). Publishing takes `publish_posts`. Without it, a published entry may stay
    /// published, and nothing else becomes so.
    pub(crate) fn statuses(&self, current: Option<Status>) -> Vec<Status> {
        let mut statuses = vec![Status::Draft, Status::Pending];
        if self.publish || current == Some(Status::Publish) {
            statuses.push(Status::Publish);
        }

        statuses
    }

    /// Whether the person may leave the entry as `asked`.
    pub(crate) fn may_set(&self, current: Option<Status>, asked: Status) -> bool {
        self.statuses(current).contains(&asked)
    }

    /// Whether the person chooses when an entry is published. A date in the past publishes
    /// under that date and one in the future schedules, so it goes with the right to publish.
    pub(crate) fn sets_date(&self) -> bool {
        self.publish
    }
}

/// What a person may do when trashing, restoring and deleting entries of one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Deleting {
    /// The person's own key.
    pub(crate) me: i64,
    /// `delete_posts`: delete entries of one's own.
    pub(crate) own: bool,
    /// `delete_others_posts`: delete other people's.
    pub(crate) others: bool,
    /// `delete_published_posts`: delete what is published.
    pub(crate) published: bool,
    /// `edit_others_posts`, which decides what the person is shown ([`Editing::sees`]).
    pub(crate) sees_others: bool,
}

impl Deleting {
    /// Whether the person is shown the entry: the same answer as [`Editing::sees`].
    pub(crate) fn sees(&self, entry: &Standing, now: Timestamp) -> bool {
        entry.shown_to(self.sight(), now)
    }

    /// Whose entries the person is shown: the same answer as [`Editing::sight`].
    pub(crate) fn sight(&self) -> Sight {
        Sight {
            me: self.me,
            others: self.sees_others,
            bin: self.others,
        }
    }

    /// Whether the person may move the entry to the Trash, restore it, or delete it for good.
    pub(crate) fn may_delete(&self, entry: &Standing) -> bool {
        self.own && (entry.author_id == self.me || self.others) && (!entry.published_like() || self.published)
    }
}

/// The date an entry carries after a save.
///
/// `stored` is the date it has now (`None` for a new entry) and `chosen` the date the person
/// typed, when they typed another than the form showed. Until an entry is published its date
/// follows its last save, so that publishing it later publishes it then and not on the day it
/// was begun. A date chosen for it is kept, and so is one that is still to come: that is how an
/// entry is scheduled.
pub(crate) fn date_after_save(
    now: Timestamp,
    stored: Option<Timestamp>,
    chosen: Option<Timestamp>,
    was_published: bool,
    stays_published: bool,
) -> Timestamp {
    match (chosen, stored) {
        (Some(chosen), _) => chosen,
        (None, Some(stored)) if (was_published && stays_published) || stored > now => stored,
        _ => now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: i64 = 7;
    const OTHER: i64 = 8;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    fn entry(author_id: i64, status: Status) -> Standing {
        Standing::of(author_id, status, None, Some(at(1_000)), true)
    }

    fn trashed(author_id: i64, was: Status) -> Standing {
        Standing::of(author_id, Status::Trash, Some(was), Some(at(1_000)), true)
    }

    /// WordPress's roles, as they hold the four writing capabilities.
    fn editing(role: &str) -> Editing {
        let (own, others, published, publish) = match role {
            "editor" => (true, true, true, true),
            "author" => (true, false, true, true),
            "contributor" => (true, false, false, false),
            _ => (false, false, false, false),
        };

        Editing {
            me: ME,
            own,
            others,
            published,
            publish,
            bin: role == "editor",
        }
    }

    fn deleting(role: &str) -> Deleting {
        let (own, others, published) = match role {
            "editor" => (true, true, true),
            "author" => (true, false, true),
            "contributor" => (true, false, false),
            _ => (false, false, false),
        };

        Deleting {
            me: ME,
            own,
            others,
            published,
            sees_others: role == "editor",
        }
    }

    #[test]
    fn an_entry_in_the_trash_is_judged_by_what_it_goes_back_to() {
        assert_eq!(trashed(ME, Status::Publish).counts_as(), Status::Publish);
        assert_eq!(trashed(ME, Status::Pending).counts_as(), Status::Pending);
        assert_eq!(entry(ME, Status::Trash).counts_as(), Status::Draft);
        assert!(trashed(ME, Status::Publish).published_like());
        assert!(!trashed(ME, Status::Draft).published_like());
        assert!(entry(ME, Status::Publish).published_like());
        assert!(!entry(ME, Status::Pending).published_like());
    }

    #[test]
    fn an_entry_is_public_from_its_date_on_and_only_while_published() {
        let published = entry(ME, Status::Publish);

        assert!(!published.is_public(at(999)));
        assert!(published.is_public(at(1_000)));
        assert!(published.is_public(at(1_001)));
        for status in [Status::Draft, Status::Pending, Status::Trash] {
            assert!(!entry(ME, status).is_public(at(2_000)), "{status:?}");
        }
        assert!(!trashed(ME, Status::Publish).is_public(at(2_000)));
    }

    #[test]
    fn each_role_edits_what_wordpress_lets_it_edit() {
        let every = [Status::Draft, Status::Pending, Status::Publish];
        let editor = editing("editor");
        let author = editing("author");
        let contributor = editing("contributor");
        let subscriber = editing("subscriber");

        for status in every {
            assert!(editor.may_edit(&entry(ME, status)), "{status:?}");
            assert!(editor.may_edit(&entry(OTHER, status)), "{status:?}");
            assert!(author.may_edit(&entry(ME, status)), "{status:?}");
            assert!(!author.may_edit(&entry(OTHER, status)), "{status:?}");
            assert!(!contributor.may_edit(&entry(OTHER, status)), "{status:?}");
            assert!(!subscriber.may_edit(&entry(ME, status)), "{status:?}");
        }
        // A contributor writes drafts and hands them in. Once published, the post is shut.
        assert!(contributor.may_edit(&entry(ME, Status::Draft)));
        assert!(contributor.may_edit(&entry(ME, Status::Pending)));
        assert!(!contributor.may_edit(&entry(ME, Status::Publish)));
        // In the Trash, a post is as shut as it was before it went there.
        assert!(contributor.may_edit(&trashed(ME, Status::Draft)));
        assert!(!contributor.may_edit(&trashed(ME, Status::Publish)));
    }

    #[test]
    fn each_capability_alone_opens_nothing_it_does_not_name() {
        let none = Editing {
            me: ME,
            own: false,
            others: false,
            published: false,
            publish: false,
            bin: false,
        };
        // Without `edit_posts`, the other three open nothing.
        let no_base = Editing {
            others: true,
            published: true,
            publish: true,
            ..none
        };
        assert!(!no_base.may_edit(&entry(ME, Status::Draft)));
        // `edit_others_posts` without `edit_published_posts` stops at what is published.
        let others_only = Editing {
            own: true,
            others: true,
            ..none
        };
        assert!(others_only.may_edit(&entry(OTHER, Status::Draft)));
        assert!(!others_only.may_edit(&entry(OTHER, Status::Publish)));
        // `edit_published_posts` without `edit_others_posts` stops at one's own.
        let published_only = Editing {
            own: true,
            published: true,
            ..none
        };
        assert!(published_only.may_edit(&entry(ME, Status::Publish)));
        assert!(!published_only.may_edit(&entry(OTHER, Status::Publish)));

        let nothing = Deleting {
            me: ME,
            own: false,
            others: false,
            published: false,
            sees_others: false,
        };
        let no_base = Deleting {
            others: true,
            published: true,
            ..nothing
        };
        assert!(!no_base.may_delete(&entry(ME, Status::Draft)));
        let others_only = Deleting {
            own: true,
            others: true,
            ..nothing
        };
        assert!(others_only.may_delete(&entry(OTHER, Status::Draft)));
        assert!(!others_only.may_delete(&entry(OTHER, Status::Publish)));
        assert!(!others_only.may_delete(&trashed(OTHER, Status::Publish)));
    }

    #[test]
    fn each_role_deletes_what_wordpress_lets_it_delete() {
        let editor = deleting("editor");
        let author = deleting("author");
        let contributor = deleting("contributor");

        for status in [Status::Draft, Status::Pending, Status::Publish] {
            assert!(editor.may_delete(&entry(OTHER, status)), "{status:?}");
            assert!(author.may_delete(&entry(ME, status)), "{status:?}");
            assert!(!author.may_delete(&entry(OTHER, status)), "{status:?}");
            assert!(!deleting("subscriber").may_delete(&entry(ME, status)), "{status:?}");
        }
        assert!(contributor.may_delete(&entry(ME, Status::Draft)));
        assert!(!contributor.may_delete(&entry(ME, Status::Publish)));
        assert!(!contributor.may_delete(&entry(OTHER, Status::Draft)));
        // What may not be trashed may not be restored or deleted for good either.
        assert!(contributor.may_delete(&trashed(ME, Status::Draft)));
        assert!(!contributor.may_delete(&trashed(ME, Status::Publish)));
        assert!(!author.may_delete(&trashed(OTHER, Status::Draft)));
    }

    #[test]
    fn a_person_is_shown_their_own_what_they_may_edit_and_what_is_public() {
        let now = at(2_000);
        let contributor = editing("contributor");
        let later = Standing::of(OTHER, Status::Publish, None, Some(at(3_000)), true);

        assert!(contributor.sees(&entry(ME, Status::Draft), now));
        assert!(contributor.sees(&trashed(ME, Status::Draft), now));
        assert!(contributor.sees(&entry(OTHER, Status::Publish), now));
        for hidden in [
            entry(OTHER, Status::Draft),
            entry(OTHER, Status::Pending),
            trashed(OTHER, Status::Publish),
            later,
        ] {
            assert!(!contributor.sees(&hidden, now), "{hidden:?}");
            assert!(editing("editor").sees(&hidden, now), "{hidden:?}");
            // The bulk actions are shown the same entries as the list.
            assert!(!deleting("contributor").sees(&hidden, now), "{hidden:?}");
            assert!(deleting("editor").sees(&hidden, now), "{hidden:?}");
        }
        assert!(deleting("contributor").sees(&entry(ME, Status::Draft), now));
        assert!(deleting("contributor").sees(&entry(OTHER, Status::Publish), now));
    }

    #[test]
    fn a_row_under_a_status_nobody_knows_is_a_draft_for_whoever_edits_other_peoples() {
        let now = at(2_000);
        let odd = [
            Standing::read(ME, "archived", None, Some(at(1_000)), true),
            Standing::read(ME, "Publish", None, Some(at(1_000)), true),
            Standing::read(ME, "publish", Some("weird"), Some(at(1_000)), true),
            Standing::read(ME, "trash", Some("Publish"), Some(at(1_000)), true),
            Standing::of(ME, Status::Unknown, None, Some(at(1_000)), true),
            Standing::of(ME, Status::Publish, Some(Status::Unknown), Some(at(1_000)), true),
            // A date that couldn't be read, and a row the database says it doesn't know.
            Standing::of(ME, Status::Publish, None, None, true),
            Standing::read(ME, "publish", None, Some(at(1_000)), false),
            Standing::read(ME, "trash", Some("publish"), Some(at(1_000)), false),
        ];
        for entry in odd {
            assert_eq!(
                (
                    entry.status,
                    entry.trashed_status,
                    entry.counts_as(),
                    entry.published_at
                ),
                (Status::Draft, None, Status::Draft, None),
                "{entry:?}"
            );
            assert!(entry.is_odd(), "{entry:?}");
            assert!(
                !entry.is_public(now) && !entry.in_trash() && !entry.published_like(),
                "{entry:?}"
            );
            // Its own author is not shown it, unless they may edit other people's.
            assert!(!editing("contributor").sees(&entry, now), "{entry:?}");
            assert!(!editing("author").sees(&entry, now), "{entry:?}");
            assert!(!deleting("author").sees(&entry, now), "{entry:?}");
            assert!(
                editing("editor").sees(&entry, now) && editing("editor").may_edit(&entry),
                "{entry:?}"
            );
            assert!(
                deleting("editor").sees(&entry, now) && deleting("editor").may_delete(&entry),
                "{entry:?}"
            );
        }
        // What this version knows is read as it is written.
        let known = Standing::read(ME, "trash", Some("publish"), Some(at(1_000)), true);
        assert_eq!(
            (known.status, known.trashed_status),
            (Status::Trash, Some(Status::Publish))
        );
        assert!(!known.is_odd());
        assert!(editing("contributor").sees(&known, now));
    }

    /// Whoever may move an entry to the Trash is shown it there, and so may restore it: someone
    /// who deletes other people's entries without editing them is shown what was public.
    #[test]
    fn what_went_to_the_trash_from_public_is_shown_to_whoever_deletes_other_peoples() {
        let now = at(2_000);
        let deletes_others = Deleting {
            me: ME,
            own: true,
            others: true,
            published: true,
            sees_others: false,
        };
        let own_only = Deleting {
            others: false,
            ..deletes_others
        };
        let was_public = trashed(OTHER, Status::Publish);

        assert!(deletes_others.sees(&entry(OTHER, Status::Publish), now));
        assert!(deletes_others.sees(&was_public, now) && deletes_others.may_delete(&was_public));
        assert!(!own_only.sees(&was_public, now));
        // What was never public stays hidden: a draft, and an entry scheduled for a time still
        // to come when it went to the Trash.
        let scheduled = Standing::of(OTHER, Status::Trash, Some(Status::Publish), Some(at(3_000)), true);
        for hidden in [
            trashed(OTHER, Status::Draft),
            trashed(OTHER, Status::Pending),
            scheduled,
        ] {
            assert!(!deletes_others.sees(&hidden, now), "{hidden:?}");
        }
        // The same answer for the list and the edit screen as for the bulk actions.
        let editing = Editing {
            me: ME,
            own: true,
            others: false,
            published: false,
            publish: false,
            bin: true,
        };
        assert_eq!(editing.sight(), deletes_others.sight());
        assert!(editing.sees(&was_public, now));
    }

    #[test]
    fn publishing_takes_the_right_to_publish() {
        let contributor = editing("contributor");
        let author = editing("author");

        assert_eq!(contributor.statuses(None), [Status::Draft, Status::Pending]);
        assert_eq!(
            contributor.statuses(Some(Status::Pending)),
            [Status::Draft, Status::Pending]
        );
        assert_eq!(author.statuses(None), [Status::Draft, Status::Pending, Status::Publish]);
        assert!(!contributor.may_set(None, Status::Publish));
        assert!(!contributor.may_set(Some(Status::Draft), Status::Publish));
        assert!(contributor.may_set(Some(Status::Draft), Status::Pending));
        assert!(author.may_set(Some(Status::Draft), Status::Publish));
        // What is published may stay published for someone who may edit it and not publish.
        assert!(contributor.may_set(Some(Status::Publish), Status::Publish));
        // Nobody's form sets Trash: that is the bulk action's, with its own rule.
        for role in ["editor", "author", "contributor"] {
            assert!(!editing(role).may_set(Some(Status::Draft), Status::Trash), "{role}");
        }
        assert!(!contributor.sets_date());
        assert!(author.sets_date());
    }

    #[test]
    fn a_date_follows_the_last_save_until_the_entry_is_published() {
        let now = at(5_000);
        let (earlier, later, chosen) = (Some(at(4_000)), Some(at(6_000)), Some(at(1_234)));

        // A new entry, and a draft saved again: now.
        assert_eq!(date_after_save(now, None, None, false, false), now);
        assert_eq!(date_after_save(now, earlier, None, false, false), now);
        // A draft published today is published today, not on the day it was begun.
        assert_eq!(date_after_save(now, earlier, None, false, true), now);
        // A published entry keeps its date while it stays published.
        assert_eq!(date_after_save(now, earlier, None, true, true), at(4_000));
        // Taken back to a draft, it follows its saves again.
        assert_eq!(date_after_save(now, earlier, None, true, false), now);
        // A date still to come is kept: the entry is scheduled, published or not yet.
        for (was, stays) in [(false, false), (false, true), (true, true), (true, false)] {
            assert_eq!(date_after_save(now, later, None, was, stays), at(6_000));
        }
        // A date the person chose is taken as chosen, past or future.
        assert_eq!(date_after_save(now, earlier, chosen, false, false), at(1_234));
        assert_eq!(date_after_save(now, None, chosen, false, true), at(1_234));
        assert_eq!(date_after_save(now, later, chosen, true, true), at(1_234));
    }
}
