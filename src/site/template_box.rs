//! The box "Template" on the form of a page, where the theme has templates to choose from: WordPress's Page Attributes.

use laravel::db::{self, col, values};
use laravel::prelude::Request;
use otwdesign_admin::{Extension, Field, Invalid, Person, Values};

use super::appearance::definition;
use super::mark;

/// Where the template is kept that was chosen for a page.
const TEMPLATES: &str = "content_templates";

const TEMPLATE: &str = "template";

/// What stands for the one that the theme takes by itself. Every other choice is a file's name, and ends with `.html`.
const DEFAULT: &str = "default";

pub(crate) struct TemplateBox;

/// The template that was chosen for the page `id`.
pub(crate) async fn chosen_for(id: i64) -> laravel::Result<Option<String>> {
    db::table(TEMPLATES)
        .filter(col("entry_id").eq(id))
        .value(TEMPLATE)
        .await
}

impl Extension for TemplateBox {
    fn id(&self) -> &str {
        "content_template"
    }

    fn title(&self) -> Option<&str> {
        Some("Template")
    }

    fn at_side(&self) -> bool {
        true
    }

    async fn fields(&self, _: &Request, _: Option<&str>) -> laravel::Result<Vec<Field>> {
        let (_, definition) = definition().await?;
        if definition.templates.is_empty() {
            return Ok(Vec::new());
        }
        let named = definition
            .templates
            .iter()
            .map(|(file, name)| (file.to_owned(), name.clone()));
        let choices = std::iter::once((DEFAULT.to_owned(), "Default template".to_owned())).chain(named);

        Ok(vec![
            Field::select(TEMPLATE, "Template", choices).required().initial(DEFAULT),
        ])
    }

    async fn load(&self, id: &str) -> laravel::Result<Values> {
        let (_, definition) = definition().await?;
        if definition.templates.is_empty() {
            return Ok(Values::new());
        }
        let chosen = chosen_for(id.parse()?).await?;

        Ok(chosen.map(|chosen| (TEMPLATE.to_owned(), chosen)).into_iter().collect())
    }

    async fn save(&self, id: &str, values: &Values, _: &Person) -> laravel::Result<Result<(), Invalid>> {
        let Some(chosen) = values.get(TEMPLATE) else {
            return Ok(Ok(()));
        };
        let id: i64 = id.parse()?;
        let chosen = Some(chosen.as_str()).filter(|chosen| *chosen != DEFAULT);
        if chosen == chosen_for(id).await?.as_deref() {
            return Ok(Ok(()));
        }
        match chosen {
            Some(chosen) => {
                db::table(TEMPLATES)
                    .upsert(values! { entry_id: id, template: chosen }, ["entry_id"], [TEMPLATE])
                    .await?;
            }
            None => {
                db::table(TEMPLATES).filter(col("entry_id").eq(id)).delete().await?;
            }
        }
        // The page is another now, whether anything else of it was changed or not.
        mark::changed().await?;

        Ok(Ok(()))
    }
}
