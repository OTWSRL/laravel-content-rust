//! Appearance → Theme: what the site is called and how it looks, for whoever may set it and is no developer.

use std::sync::Arc;

use laravel::prelude::Request;
use otwdesign_admin::{Asks, Field, Group, Invalid, Person, SettingsScreen, Values};

use crate::capability::EDIT_THEME_OPTIONS;

use super::definition::{Definition, Setting, SettingKind};
use super::engine::Engine;
use super::stored::{Looks, keep_looks, looks};

/// The screen's address is `{admin}/settings/theme`.
const SLUG: &str = "theme";

const TITLE: &str = "site_title";
const TAGLINE: &str = "tagline";
const LOGO: &str = "logo";
const ICON: &str = "icon";

/// What a theme calls a setting may be the name of one of the fields above.
fn field_of(setting: &str) -> String {
    format!("theme_{setting}")
}

pub(crate) struct Appearance;

/// What the theme says of itself. While somebody works on it, that is what its file says now.
pub(crate) async fn definition() -> laravel::Result<(Arc<Engine>, Arc<Definition>)> {
    let engine: Arc<Engine> = laravel::resolve::<Engine>().await?.into();
    let definition = engine.theme.definition(&engine.files).map_err(laravel::Error::msg)?;

    Ok((engine, definition))
}

impl SettingsScreen for Appearance {
    fn slug(&self) -> &str {
        SLUG
    }

    fn label(&self) -> &str {
        "Theme"
    }

    fn capability(&self) -> &str {
        EDIT_THEME_OPTIONS
    }

    /// What is set here is words and colours, as in a post, and nobody asks for a password there.
    fn asks(&self) -> Asks {
        Asks::Never
    }

    async fn groups(&self, _: &Request) -> laravel::Result<Vec<Group>> {
        let (engine, definition) = definition().await?;
        let mut groups = vec![
            Group::new("Your site")
                .field(Field::text(TITLE, "Site title").help(format!(
                    "Left empty, it is the name of the application: {}",
                    engine.name
                )))
                .field(Field::text(TAGLINE, "Tagline").help("In a few words, explain what this site is about."))
                .field(
                    Field::attachment(LOGO, "Logo")
                        .pictures()
                        .buttons("Set logo", "Replace logo", "Remove logo"),
                )
                .field(
                    Field::attachment(ICON, "Site icon")
                        .pictures()
                        .buttons("Set site icon", "Replace site icon", "Remove site icon")
                        .help("What a browser shows in the tab. It should be square, and at least 512 pixels wide."),
                ),
        ];
        if !definition.settings.is_empty() {
            let named = Group::new(engine.theme.name(&definition));
            let named = match &definition.description {
                Some(description) => named.text(description.as_str()),
                None => named,
            };
            groups.push(
                definition
                    .settings
                    .iter()
                    .fold(named, |group, (name, setting)| group.field(field(name, setting))),
            );
        }

        Ok(groups)
    }

    async fn load(&self) -> laravel::Result<Values> {
        let Looks {
            title,
            tagline,
            logo,
            icon,
            theme,
        } = looks().await?;
        let key = |id: Option<i64>| id.map(|id| id.to_string()).unwrap_or_default();
        let mut values = Values::from([
            (TITLE.to_owned(), title),
            (TAGLINE.to_owned(), tagline),
            (LOGO.to_owned(), key(logo)),
            (ICON.to_owned(), key(icon)),
        ]);
        let (_, definition) = definition().await?;
        // What was chosen for another theme, or before the choices were others, isn't what this one shows.
        let chosen = definition
            .settings
            .iter()
            .filter_map(|(name, setting)| Some((name, setting.fitting(theme.get(name)?)?)));
        values.extend(chosen.map(|(name, chosen)| (field_of(name), chosen)));

        Ok(values)
    }

    async fn save(&self, values: Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        let value = |key: &str| values.get(key).cloned().unwrap_or_default();
        let (_, definition) = definition().await?;
        // What was chosen for a setting that this theme doesn't have stays for the one that does.
        let mut theme = looks().await?.theme;
        for (name, setting) in definition.settings.iter() {
            // The form holds each to its kind. Only a file that was changed since can have another.
            let Some(chosen) = setting.fitting(&value(&field_of(name))) else {
                continue;
            };
            // Whoever left it as the theme has it is given what the theme has later, too.
            if chosen == setting.initial() {
                theme.remove(name);
            } else {
                theme.insert(name.to_owned(), chosen);
            }
        }
        keep_looks(&Looks {
            title: value(TITLE),
            tagline: value(TAGLINE),
            logo: value(LOGO).parse().ok(),
            icon: value(ICON).parse().ok(),
            theme,
        })
        .await?;

        Ok(Ok(()))
    }
}

/// The field in which `setting` is chosen.
fn field(name: &str, setting: &Setting) -> Field {
    let (key, label) = (field_of(name), setting.label.as_str());
    let field = match &setting.kind {
        SettingKind::Text(_) => Field::text(key, label),
        SettingKind::Textarea(_) => Field::textarea(key, label),
        SettingKind::Select { choices, .. } => {
            Field::select(key, label, choices.iter().map(|(word, name)| (word, name.as_str()))).required()
        }
        SettingKind::Checkbox(_) => Field::checkbox(key, label),
        SettingKind::Color(_) => Field::color(key, label).required(),
        SettingKind::Image => Field::attachment(key, label).pictures(),
    };
    let field = field.initial(setting.initial());

    match &setting.help {
        Some(help) => field.help(help.as_str()),
        None => field,
    }
}
