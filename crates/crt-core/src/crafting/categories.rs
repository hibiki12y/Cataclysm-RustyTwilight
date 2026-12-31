//! Recipe tabs follow the order of the loaded data, including additional
//! subcategories that a mod appends to an existing tab.

use crate::catalog::optional;
use anyhow::{ensure, Context, Result};
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecipeCategory {
    pub id: String,
    pub subcategories: Vec<String>,
}

impl RecipeCategory {
    pub(super) fn append(tabs: &mut Vec<Self>, row: &Value) -> Result<()> {
        let id = optional::id(row)?;
        let name = id.strip_prefix("CC_").context("invalid recipe category")?;
        ensure!(
            !name.is_empty() && !name.chars().any(char::is_control),
            "invalid recipe category"
        );
        if row["is_hidden"] == true {
            return Ok(());
        }
        let subcategories = row["recipe_subcategories"]
            .as_array()
            .context("missing recipe subcategories")?;
        let prefix = format!("CSC_{name}_");
        let tab = if let Some(tab) = tabs.iter_mut().find(|tab| tab.id == id) {
            tab
        } else {
            tabs.push(Self {
                id: id.to_owned(),
                subcategories: Vec::new(),
            });
            tabs.last_mut().expect("inserted category")
        };
        for sub in subcategories {
            let sub = sub.as_str().context("invalid recipe subcategory")?;
            ensure!(
                (sub == "CSC_ALL" || sub.starts_with(&prefix))
                    && !sub.chars().any(char::is_control),
                "invalid recipe subcategory for {id}"
            );
            if !tab.subcategories.iter().any(|s| s == sub) {
                tab.subcategories.push(sub.to_owned());
            }
        }
        ensure!(!tab.subcategories.is_empty(), "empty recipe category {id}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::crafting::RecipeCatalog;

    /// A mod may add subcategories to an existing tab. Read both records
    /// with the real catalog and verify that hidden tabs and duplicate
    /// subcategories stay out of the menu and out of the recipe hash.
    #[test]
    fn scenario_crafting_tabs_keep_data_order() {
        let data = RecipeCatalog::from_json(r#"[
            { "type": "recipe_category", "id": "CC_FOOD", "recipe_subcategories": ["CSC_ALL", "CSC_FOOD_DRINKS"] },
            { "type": "recipe_category", "id": "CC_BUILDING", "is_hidden": true },
            { "type": "recipe_category", "id": "CC_ARCANA", "recipe_subcategories": ["CSC_ALL"] },
            { "type": "recipe_category", "id": "CC_FOOD", "recipe_subcategories": ["CSC_ALL", "CSC_FOOD_DRY"] }
        ]"#).unwrap();
        assert_eq!(data.categories.len(), 2);
        assert_eq!(data.categories[0].id, "CC_FOOD");
        assert_eq!(
            data.categories[0].subcategories,
            ["CSC_ALL", "CSC_FOOD_DRINKS", "CSC_FOOD_DRY"]
        );
        assert_eq!(data.categories[1].id, "CC_ARCANA");
        let old = RecipeCatalog::from_json("[]").unwrap();
        for learning in [false, true] {
            assert_eq!(data.rules(learning), old.rules(learning));
        }
        assert!(RecipeCatalog::from_json(r#"[{"type":"recipe_category", "id":"CC_FOOD","recipe_subcategories":["CSC_WEAPON_MODS"]}]"#).is_err());
    }
}
