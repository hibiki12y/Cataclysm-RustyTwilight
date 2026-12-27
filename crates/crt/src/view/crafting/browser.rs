//! BN category labels and the result page share the same localization and
//! truncation rules as the rest of the crafting screen.

use crt_core::{crafting::Recipe, Described};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, recipe_eta, Language, Session, View, AMBER, WATER};
use crate::{client::Command, controls::CraftMenu, view::panels::wrap};

impl Language {
    fn recipe_label(self, value: &str) -> &str {
        self.lookup_inline(value, None, None).unwrap_or_else(|| {
            if !self.korean() {
                return value;
            }
            match value {
                "FAVORITE" => "즐겨찾기",
                "RECENT" => "최근 제작",
                "HIDDEN" => "숨김",
                "ALL" => "전체",
                "WEAPON" => "무기",
                "AMMO" => "탄약",
                "FOOD" => "음식",
                "CHEM" => "화학",
                "ELECTRONIC" => "전자기기",
                "ARMOR" => "방어구",
                "OTHER" => "기타",
                "ANIMALS" => "동물",
                "TOOLS" => "도구",
                "MATERIALS" => "재료",
                "COMPONENTS" => "부품",
                "MEDICAL" => "의료",
                "CONTAINERS" => "용기",
                "TRAPS" => "함정",
                "BASHING" => "둔기",
                "CUTTING" => "절단",
                "PIERCING" => "관통",
                "RANGED" => "원거리",
                "DRINKS" => "음료",
                _ => value,
            }
        })
    }

    fn recipe_subcategory<'a>(self, tab: &str, sub: &'a str) -> &'a str {
        let name = tab.strip_prefix("CC_").unwrap_or(tab);
        let sub = sub.strip_prefix("CSC_").unwrap_or(sub);
        self.recipe_label(
            sub.strip_prefix(name)
                .and_then(|s| s.strip_prefix('_'))
                .unwrap_or(sub),
        )
    }

    /// Show the selected tab at every width. Move the visible strip toward
    /// it before dropping any long mod labels that no longer fit.
    pub(super) fn recipe_tabs(self, session: &Session, width: usize) -> Option<[String; 2]> {
        let menu = &session.crafting;
        let (tab, sub) = menu.selected_tab()?;
        let tabs = &session.mission.recipes()?.categories;
        let selected = tabs.iter().position(|c| c.id == tab)?;
        let labels: Vec<_> = tabs
            .iter()
            .map(|category| {
                let id = category.id.strip_prefix("CC_").unwrap_or(&category.id);
                let text = self.recipe_label(id);
                if category.id == tab {
                    format!("[{text}]")
                } else {
                    text.to_owned()
                }
            })
            .collect();
        let mut start = 0;
        let mut end = labels.len();
        let heading = loop {
            let left = if start > 0 { "‹ " } else { "" };
            let right = if end < labels.len() { " ›" } else { "" };
            let heading = format!("Tab  {left}{}{right}", labels[start..end].join("  "));
            if heading.width() <= width || end - start <= 1 {
                break heading;
            }
            if selected - start > end - selected - 1 {
                start += 1;
            } else {
                end -= 1;
            }
        };
        let subcategory = self.recipe_subcategory(tab, sub);
        let all = if menu.shows_unavailable() {
            self.text("  ·  미습득 포함", "  ·  Include unknown")
        } else {
            ""
        };
        Some([heading, format!("← {subcategory} →{all}")])
    }
}

impl View {
    pub(super) fn recipe_result(
        &self,
        session: &Session,
        recipe: &Recipe,
        width: usize,
        rows: u16,
    ) -> Vec<String> {
        let game = &session.mission;
        let data = game.world.map().catalog();
        let lang = self.language;
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let quantity = recipe
            .output(data, session.crafting.batch)
            .map_or_else(|_| "?".into(), |n| n.to_string());
        let mut lines = vec![
            self.paint(AMBER, line(lang.text("제작 결과", "Recipe result"))),
            self.paint(
                WATER,
                line(&format!("{}  ×{quantity}", lang.product(game, recipe))),
            ),
        ];
        if let Some(def) = data.item_definition(&recipe.result) {
            lines.push(line(&format!(
                "{}  {} g    {}  {} ml",
                lang.text("무게", "Weight"),
                def.weight_mg / 1000,
                lang.text("부피", "Volume"),
                def.volume_ml,
            )));
        }
        if let Some((text, context)) = data.description_entry(Described::Item, &recipe.result) {
            let body = lang.description_text(text, context);
            let available = usize::from(rows).saturating_sub(lines.len() + 6);
            lines.extend(wrap(&body, width).iter().take(available).map(|s| line(s)));
        }
        lines.push(line(
            lang.text("Esc / Enter  제작 목록", "Esc / Enter  Back to recipes"),
        ));
        lines
    }
}

/// Only the selected recipe needs an inventory and work site preview. The
/// list is a window around the cursor, even with large modded catalogs.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct RecipeSheet {
    tabs: Vec<RecipeTab>,
    subcategories: Vec<RecipeTab>,
    personal: bool,
    filter: String,
    show_all: bool,
    batch: bool,
    result: bool,
    selected: usize,
    total: usize,
    rows: Vec<RecipeRow>,
    details: Option<RecipeDetails>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct RecipeTab {
    label: String,
    active: bool,
    count: usize,
    pick: Command,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct RecipeRow {
    index: usize,
    label: String,
    favorite: bool,
    pick: Command,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct RecipeDetails {
    name: String,
    amount: String,
    duration: String,
    skill: Option<String>,
    book: Option<String>,
    problem: Option<&'static str>,
    speed: Option<String>,
    requirements: Vec<String>,
    detail: usize,
    description: Option<String>,
    size: Option<String>,
}

impl View {
    pub(crate) fn recipe_sheet(&self, session: &Session) -> Option<Box<RecipeSheet>> {
        let menu = &session.crafting;
        let (tab, sub) = menu.selected_tab()?;
        let game = &session.mission;
        let catalog = game.recipes()?;
        let lang = self.language;
        let world = &game.world;
        let data = world.map().catalog();
        let prefs = &session.scenario_controls;
        let recipes = menu.display_rows(session);
        let batch = menu.choosing_batch();
        let selected = if batch {
            usize::from(menu.batch - 1)
        } else {
            menu.index
        };
        let total = if batch {
            usize::from(CraftMenu::MAX_BATCH)
        } else {
            recipes.len()
        };
        let personal = tab == "CC_*" && menu.filter.is_empty();
        // Give a new survivor useful links from the initially empty Favorites
        // tab without inventing favorites or changing the BN category order.
        let mut counts = std::collections::BTreeMap::new();
        if personal && recipes.is_empty() {
            for recipe in menu.recipe_choices(game) {
                if !prefs.hidden_recipes.contains(&recipe.id) {
                    *counts.entry(recipe.category.as_str()).or_insert(0) += 1;
                }
            }
        }
        let tabs = catalog
            .categories
            .iter()
            .map(|category| RecipeTab {
                label: lang
                    .recipe_label(category.id.strip_prefix("CC_").unwrap_or(&category.id))
                    .into(),
                active: tab == category.id,
                count: counts
                    .get(category.id.as_str())
                    .copied()
                    .unwrap_or_default(),
                pick: Command::Action {
                    id: format!("recipe/tab/{}", category.id),
                },
            })
            .collect();
        let current = catalog
            .categories
            .iter()
            .find(|category| category.id == tab)?;
        let subcategories = current
            .subcategories
            .iter()
            .map(|id| RecipeTab {
                label: lang.recipe_subcategory(tab, id).into(),
                active: id == sub,
                count: 0,
                pick: Command::Action {
                    id: format!("recipe/sub/{tab}/{id}"),
                },
            })
            .collect();
        let first = selected.saturating_sub(25).min(total.saturating_sub(51));
        let rows = (first..total)
            .take(51)
            .filter_map(|index| {
                let recipe = recipes.get(if batch { menu.index } else { index })?;
                let name = lang.product(game, recipe);
                let (label, id) = if batch {
                    (
                        format!("×{}  {name}", index + 1),
                        format!("recipe/batch/{}/{}", index + 1, recipe.id),
                    )
                } else {
                    (name.to_owned(), format!("recipe/row/{}", recipe.id))
                };
                Some(RecipeRow {
                    index,
                    label,
                    favorite: prefs.favorite_recipes.contains(&recipe.id),
                    pick: Command::Action { id },
                })
            })
            .collect();
        let details = recipes.get(menu.index).map(|recipe| {
            let batch = menu.batch;
            let speed = world.craft_speed(catalog, &recipe.id, batch);
            let known = game.knows_recipe(&recipe.id);
            let book = (!known)
                .then(|| world.recipe_guide(catalog, &recipe.id))
                .flatten()
                .map(|guide| lang.item_name_by_id(data, &guide.book).to_owned());
            let problem = if !known && book.is_none() {
                Some(lang.text(
                    "아직 배우지 않은 제작법입니다.",
                    "You do not know this recipe.",
                ))
            } else {
                world
                    .craft_availability(catalog, &recipe.id, batch)
                    .err()
                    .map(|error| lang.craft_problem(&error.to_string()))
            };
            let skill = recipe.skill_used.as_deref().map(|id| {
                let level = game.training().map_or(0, |t| t.level(id));
                format!(
                    "{} {level}  ·  {} {}",
                    lang.skill(id),
                    lang.text("난이도", "Difficulty"),
                    recipe.difficulty
                )
            });
            let mut requirements =
                lang.requirement_rows(data, &recipe.requirements, &recipe.required_skills, batch);
            let start = menu.detail.saturating_sub(32);
            requirements = requirements.into_iter().skip(start).take(256).collect();
            RecipeDetails {
                name: lang.product(game, recipe).into(),
                amount: recipe
                    .output(data, batch)
                    .map_or_else(|_| "?".into(), |n| n.to_string()),
                duration: format!("{}s", recipe_eta(world, recipe, batch, speed.as_ref())),
                speed: speed.as_ref().map(|s| lang.speed_line(s)),
                skill,
                book,
                problem,
                requirements,
                detail: menu.detail - start,
                description: data
                    .description_entry(Described::Item, &recipe.result)
                    .map(|(text, context)| lang.description_text(text, context)),
                size: data.item_definition(&recipe.result).map(|def| {
                    format!(
                        "{} {} g  ·  {} {} ml",
                        lang.text("무게", "Weight"),
                        def.weight_mg / 1000,
                        lang.text("부피", "Volume"),
                        def.volume_ml
                    )
                }),
            }
        });
        Some(Box::new(RecipeSheet {
            tabs,
            subcategories,
            personal,
            filter: menu.filter.clone(),
            show_all: menu.shows_unavailable(),
            batch,
            result: menu.inspecting_result(),
            selected,
            total,
            rows,
            details,
        }))
    }
}
