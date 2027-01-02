//! The capabilities this package brings: WordPress's own, by WordPress's names, and the roles
//! that start with each.
//!
//! Each is a Spatie permission that `admin:install` creates. After that, the Roles screen and
//! Spatie decide who holds what, and every check here asks them.

use otwdesign_admin::Admin;
use otwdesign_admin::capability::{AUTHOR, CONTRIBUTOR, EDITOR};

use crate::registry::Type;

/// The seven capabilities of one kind of content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    /// Write entries of one's own, and see the list.
    pub edit: &'static str,
    /// Write other people's entries.
    pub edit_others: &'static str,
    /// Publish, and choose the date.
    pub publish: &'static str,
    /// Change entries that are published.
    pub edit_published: &'static str,
    /// Move one's own entries to the Trash, restore them and delete them.
    pub delete: &'static str,
    /// Move other people's entries to the Trash, restore them and delete them.
    pub delete_others: &'static str,
    /// Move entries that are published to the Trash, and restore and delete those that were.
    pub delete_published: &'static str,
}

/// WordPress's capabilities for posts.
pub const POSTS: Capabilities = Capabilities {
    edit: "edit_posts",
    edit_others: "edit_others_posts",
    publish: "publish_posts",
    edit_published: "edit_published_posts",
    delete: "delete_posts",
    delete_others: "delete_others_posts",
    delete_published: "delete_published_posts",
};

/// WordPress's capabilities for pages.
pub const PAGES: Capabilities = Capabilities {
    edit: "edit_pages",
    edit_others: "edit_others_pages",
    publish: "publish_pages",
    edit_published: "edit_published_pages",
    delete: "delete_pages",
    delete_others: "delete_others_pages",
    delete_published: "delete_published_pages",
};

/// Add, change and delete categories and tags: WordPress's one capability for both. Putting a
/// post under a category or giving it a tag asks only for the right to edit that post.
pub const MANAGE_CATEGORIES: &str = "manage_categories";

/// Open and save Settings → Reading, which decides whether search engines are asked to stay away.
/// WordPress asks for `manage_options` there, one capability for the settings of everything; here
/// each package has one for its own.
pub const MANAGE_READING: &str = "manage_reading_settings";

/// Open and save Appearance → Theme, for what the site is called, its logo and what can be set for its theme, and Appearance →
/// Menus. It is there where the site has a [theme](crate::Theme) or a [place for a menu](crate::Content::menu_place). As in
/// WordPress an administrator has it, and an editor doesn't.
pub const EDIT_THEME_OPTIONS: &str = "edit_theme_options";

/// Registers the sixteen capabilities with the admin, each with the roles WordPress gives it
/// to. The Administrator role gets every one, as it gets every capability registered with the
/// admin. A subscriber gets none.
pub(crate) fn register(admin: &mut Admin) {
    let everyone_who_writes = [EDITOR, AUTHOR, CONTRIBUTOR];
    let who_publishes = [EDITOR, AUTHOR];
    let editors = [EDITOR];

    admin.capability(POSTS.edit, "Edit posts").roles(everyone_who_writes);
    admin.capability(POSTS.edit_others, "Edit others' posts").roles(editors);
    admin.capability(POSTS.publish, "Publish posts").roles(who_publishes);
    admin
        .capability(POSTS.edit_published, "Edit published posts")
        .roles(who_publishes);
    admin
        .capability(POSTS.delete, "Delete posts")
        .roles(everyone_who_writes);
    admin
        .capability(POSTS.delete_others, "Delete others' posts")
        .roles(editors);
    admin
        .capability(POSTS.delete_published, "Delete published posts")
        .roles(who_publishes);

    admin
        .capability(MANAGE_CATEGORIES, "Manage categories and tags")
        .roles(editors);

    // Pages are an editor's: an author and a contributor write posts.
    for (name, label) in [
        (PAGES.edit, "Edit pages"),
        (PAGES.edit_others, "Edit others' pages"),
        (PAGES.publish, "Publish pages"),
        (PAGES.edit_published, "Edit published pages"),
        (PAGES.delete, "Delete pages"),
        (PAGES.delete_others, "Delete others' pages"),
        (PAGES.delete_published, "Delete published pages"),
    ] {
        admin.capability(name, label).roles(editors);
    }

    // Nobody's but an administrator's.
    admin.capability(MANAGE_READING, "Manage reading settings");
}

/// Registers the seven capabilities of a type that was added. Like those of pages they are an editor's.
pub(crate) fn register_those_of(added: &Type, admin: &mut Admin) {
    let names = added.kind.capabilities();
    let several = &added.nouns[1];

    for (name, label) in [
        (names.edit, format!("Edit {several}")),
        (names.edit_others, format!("Edit others' {several}")),
        (names.publish, format!("Publish {several}")),
        (names.edit_published, format!("Edit published {several}")),
        (names.delete, format!("Delete {several}")),
        (names.delete_others, format!("Delete others' {several}")),
        (names.delete_published, format!("Delete published {several}")),
    ] {
        admin.capability(name, label).roles([EDITOR]);
    }
}
