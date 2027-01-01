//! BN category labels and the result page share the same localization and
//! truncation rules as the rest of the crafting screen.

use std::collections::BTreeSet;

use crt_core::{crafting::Recipe, Described};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, Language, Session, View, AMBER, WATER};
use crate::{
    client::Command,
    controls::CraftMenu,
    view::{panels::wrap, requirement_text::TextLine},
};

impl Language {
    fn recipe_label(self, value: &str) -> &str {
        self.lookup_inline(value, None, None).unwrap_or_else(|| {
            if !self.korean() {
                return value;
            }
            match value {
                "FAVORITE" => "즐겨찾기",
                "RECENT" => "최근",
                "HIDDEN" => "숨김",
                "ALL" => "전체",
                "WEAPON" => "무기",
                "AMMO" => "탄약",
                "FOOD" => "식품",
                "CHEM" => "화학물",
                "ELECTRONIC" => "전자제품",
                "ARMOR" => "보호구",
                "OTHER" => "기타",
                "ANIMALS" => "동물",
                "TOOLS" => "도구",
                "MATERIALS" => "재료",
                "COMPONENTS" => "부품",
                "MEDICAL" => "의약품",
                "CONTAINERS" => "저장용기",
                "TRAPS" => "함정",
                "BASHING" => "타격무기",
                "CUTTING" => "베는무기",
                "PIERCING" => "관통무기",
                "RANGED" => "원거리무기",
                "DRINKS" => "음료",
                "ALCHEMY" => "연금술",
                "ARCANA" => "아르카나",
                "ARMS" => "팔",
                "ARROWS" => "화살",
                "BEAR ARMOR" => "곰 갑옷",
                "BREAD" => "빵",
                "BREW" => "주류",
                "BUILDING" => "건축",
                "CANINE ARMOR" => "개 보호구",
                "CBMS" => "CBM",
                "CHEMICALS" => "화학물질",
                "DRUGS" => "약물",
                "DRY" => "건조",
                "ELEPHANT ARMOR" => "코끼리 갑옷",
                "ENCHANTED" => "마법 물품",
                "ENCHANTING" => "마법 물품",
                "EQUINE ARMOR" => "말 보호구",
                "EQUINE STORAGE" => "말 저장공간",
                "EXPLOSIVE" => "폭발물",
                "FEET" => "발",
                "FUEL" => "연료",
                "HANDS" => "손",
                "HEAD" => "머리",
                "LAUNCHER" => "유탄 발사기",
                "LEGS" => "다리",
                "LIGHTING" => "조명",
                "MAGAZINES" => "탄창",
                "MAGITECH" => "마법공학",
                "MEAT" => "육류",
                "MODS" => "개조부품",
                "MUTAGEN" => "뮤타젠",
                "NESTED" => "집합",
                "OSTRICH ARMOR" => "타조 갑옷",
                "PARTS" => "차량 부품",
                "PASTA" => "면류",
                "PISTOL" => "권총류",
                "POTIONS" => "물약",
                "RIFLE" => "소총류",
                "RUNES" => "룬",
                "SEEDS" => "씨앗",
                "SHIELD" => "방패",
                "SHOT" => "산탄류",
                "SNACK" => "간식",
                "SPELLS" => "주문",
                "STORAGE" => "저장공간",
                "SUIT" => "전신",
                "TORSO" => "상체",
                "VEGGI" => "야채",
                "VEHICLE" => "차량",
                "WEAPONS" => "무기",
                _ => self.creation_fallback("recipe_category", value, false),
            }
        })
    }

    /// The label of a tab, or of `id` below it.
    #[cfg(test)]
    pub(in crate::view) fn recipe_tab<'a>(self, tab: &'a str, id: &'a str) -> &'a str {
        match id == tab {
            true => self.recipe_label(tab.strip_prefix("CC_").unwrap_or(tab)),
            false => self.recipe_subcategory(tab, id),
        }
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
        if let Some(body) = lang.catalog_description(data, Described::Item, &recipe.result) {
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
    #[serde(skip_serializing_if = "Option::is_none")]
    filter_help: Option<&'static [&'static str]>,
    show_all: bool,
    batch: bool,
    result: bool,
    selected: usize,
    total: usize,
    /// Recipes that the player took off this list.
    hidden: usize,
    rows: Vec<RecipeRow>,
    details: Option<RecipeDetails>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct RecipeTab {
    label: String,
    active: bool,
    /// A recipe below it is new.
    unread: bool,
    count: usize,
    pick: Command,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct RecipeRow {
    index: usize,
    label: String,
    favorite: bool,
    /// A known recipe that the cursor has not passed yet.
    unread: bool,
    /// Every material and tool is at hand.
    ready: bool,
    pick: Command,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct RecipeDetails {
    name: String,
    amount: String,
    problem: Option<&'static str>,
    /// The speed at this place and its colour.
    pace: Option<(String, u8)>,
    requirements: Vec<TextLine>,
    detail: usize,
    description: Option<String>,
    size: Option<String>,
}

/// Cached known/book-guided recipe ids grouped by `(category, subcategory)` so
/// moving the crafting cursor does not rescan the entire recipe catalog just
/// to compute unread tab dots (even as `read_recipes` grows on each step),
/// plus cached visible recipe ids and hidden count for the active view.
#[derive(Clone, Debug, Default)]
pub(crate) struct RecipeFreshCache {
    key: Option<RecipeFreshKey>,
    /// Grouped as `(category, subcategory, recipe_ids)` in deterministic order.
    groups: Vec<(String, String, Vec<String>)>,
    list_key: Option<RecipeListKey>,
    display_ids: Vec<String>,
    hidden_count: usize,
}

impl RecipeFreshCache {
    pub(crate) fn clear(&mut self) {
        self.key = None;
        self.groups.clear();
        self.list_key = None;
        self.display_ids.clear();
        self.hidden_count = 0;
    }
}

fn hash_strings<'a>(iter: impl Iterator<Item = &'a str>) -> (usize, u64) {
    let mut len = 0usize;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in iter {
        len += 1;
        for &b in s.as_bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (len, h)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecipeFreshKey {
    action: u64,
    elapsed_moves: u64,
    zone: String,
    elevation: i8,
    player: crt_core::Point,
    seed: Option<u64>,
    recipe_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RecipeListKey {
    world: RecipeFreshKey,
    tab: String,
    sub: String,
    filter: String,
    show_all: bool,
    hidden: (usize, u64),
    favorites: (usize, u64),
    recent: (usize, u64),
}

impl RecipeFreshKey {
    fn of(session: &Session, recipe_count: usize) -> Self {
        let world = &session.mission.world;
        Self {
            action: session.action_number(),
            elapsed_moves: world.elapsed_moves(),
            zone: world.active_zone().to_owned(),
            elevation: world.elevation(),
            player: world.player(),
            seed: session.mission.seed(),
            recipe_count,
        }
    }

    fn matches(&self, session: &Session, recipe_count: usize) -> bool {
        let world = &session.mission.world;
        self.action == session.action_number()
            && self.elapsed_moves == world.elapsed_moves()
            && self.elevation == world.elevation()
            && self.player == world.player()
            && self.seed == session.mission.seed()
            && self.recipe_count == recipe_count
            && self.zone == world.active_zone()
    }
}

impl View {
    #[cfg(test)]
    pub(crate) fn recipe_sheet(&self, session: &Session) -> Option<Box<RecipeSheet>> {
        self.recipe_sheet_cached(session, None)
    }

    pub(crate) fn recipe_sheet_cached(
        &self,
        session: &Session,
        mut cache: Option<&mut RecipeFreshCache>,
    ) -> Option<Box<RecipeSheet>> {
        let menu = &session.crafting;
        let (tab, sub) = menu.selected_tab()?;
        let game = &session.mission;
        let catalog = game.recipes()?;
        let lang = self.language;
        let world = &game.world;
        let data = world.map().catalog();
        let prefs = &session.scenario_controls;
        let (recipes, hidden_count): (Vec<&Recipe>, usize) = match cache.as_deref_mut() {
            Some(c) if !menu.sorts_unread() => {
                let hidden = hash_strings(prefs.hidden_recipes.iter().map(String::as_str));
                let favorites = hash_strings(prefs.favorite_recipes.iter().map(String::as_str));
                let recent = hash_strings(prefs.recent_recipes.iter().map(String::as_str));
                let hit = c.list_key.as_ref().is_some_and(|k| {
                    k.world.matches(session, catalog.recipes.len())
                        && k.tab == tab
                        && k.sub == sub
                        && k.filter == menu.filter
                        && k.show_all == menu.shows_unavailable()
                        && k.hidden == hidden
                        && k.favorites == favorites
                        && k.recent == recent
                });
                if hit {
                    let rows = c
                        .display_ids
                        .iter()
                        .filter_map(|id| catalog.get(id))
                        .collect();
                    (rows, c.hidden_count)
                } else {
                    let rows = menu.display_rows(session);
                    let hc = menu.hidden_count(session);
                    c.display_ids = rows.iter().map(|r| r.id.clone()).collect();
                    c.hidden_count = hc;
                    c.list_key = Some(RecipeListKey {
                        world: RecipeFreshKey::of(session, catalog.recipes.len()),
                        tab: tab.to_owned(),
                        sub: sub.to_owned(),
                        filter: menu.filter.clone(),
                        show_all: menu.shows_unavailable(),
                        hidden,
                        favorites,
                        recent,
                    });
                    (rows, hc)
                }
            }
            _ => (menu.display_rows(session), menu.hidden_count(session)),
        };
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
        // The known recipes that are neither hidden nor read, by their tab.
        let unread = |recipe: &Recipe| {
            !prefs.read_recipes.contains(&recipe.id) && game.can_follow(&recipe.id)
        };
        let fresh: BTreeSet<(&str, &str)> = if let Some(cache) = cache {
            if !cache
                .key
                .as_ref()
                .is_some_and(|k| k.matches(session, catalog.recipes.len()))
            {
                let mut grouped = std::collections::BTreeMap::<(&str, &str), Vec<String>>::new();
                for recipe in CraftMenu::default().rows(game) {
                    grouped
                        .entry((recipe.category.as_str(), recipe.subcategory.as_str()))
                        .or_default()
                        .push(recipe.id.clone());
                }
                cache.groups = grouped
                    .into_iter()
                    .map(|((cat, sub), ids)| (cat.to_owned(), sub.to_owned(), ids))
                    .collect();
                cache.key = Some(RecipeFreshKey::of(session, catalog.recipes.len()));
            }
            cache
                .groups
                .iter()
                .filter(|(_, _, ids)| {
                    ids.iter().any(|id| {
                        !prefs.hidden_recipes.contains(id) && !prefs.read_recipes.contains(id)
                    })
                })
                .map(|(cat, sub, _)| (cat.as_str(), sub.as_str()))
                .collect()
        } else {
            CraftMenu::default()
                .rows(game)
                .into_iter()
                .filter(|recipe| {
                    !prefs.hidden_recipes.contains(&recipe.id)
                        && !prefs.read_recipes.contains(&recipe.id)
                })
                .map(|recipe| (recipe.category.as_str(), recipe.subcategory.as_str()))
                .collect()
        };
        let tabs = catalog
            .categories
            .iter()
            .map(|category| RecipeTab {
                label: lang
                    .recipe_label(category.id.strip_prefix("CC_").unwrap_or(&category.id))
                    .into(),
                active: tab == category.id,
                unread: fresh.iter().any(|(id, _)| *id == category.id),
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
                unread: fresh.contains(&(tab, id.as_str()))
                    || id == "CSC_ALL" && fresh.iter().any(|(id, _)| *id == tab),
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
                    unread: !batch && unread(recipe),
                    ready: world
                        .check_requirements(
                            catalog,
                            &recipe.requirements,
                            if batch { index as u16 + 1 } else { 1 },
                        )
                        .is_ok(),
                    pick: Command::Action { id },
                })
            })
            .collect();
        let details = recipes.get(menu.index).map(|recipe| {
            let batch = menu.batch;
            let speed = world.craft_speed(catalog, &recipe.id, batch);
            let known = game.knows_recipe(&recipe.id);
            let book = !known && world.recipe_guide(catalog, &recipe.id).is_some();
            let problem = if !known && !book {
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
            let mut requirements = lang.recipe_text(game, recipe, batch, speed.as_ref());
            let start = menu.detail.saturating_sub(32);
            requirements = requirements.into_iter().skip(start).take(256).collect();
            RecipeDetails {
                name: lang.product(game, recipe).into(),
                amount: recipe
                    .output(data, batch)
                    .map_or_else(|_| "?".into(), |n| n.to_string()),
                problem,
                pace: speed.as_ref().map(|speed| lang.craft_pace(speed)),
                requirements,
                detail: menu.detail - start,
                description: lang.catalog_description(data, Described::Item, &recipe.result),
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
            filter_help: menu.editing.then(|| lang.recipe_filter_help()),
            show_all: menu.shows_unavailable(),
            batch,
            result: menu.inspecting_result(),
            selected,
            total,
            hidden: hidden_count,
            rows,
            details,
        }))
    }
}
