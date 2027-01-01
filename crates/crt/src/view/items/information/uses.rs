//! The end of BN's item card: maintenance, value and the crafts the
//! survivor can name. Reading a card never commits a plan or spends time.
use crt_core::{crafting::RecipeCatalog, ItemDefinition, ItemInstance, World};

use super::{decimal, stores::listed, Section, View};
use crate::{mission::Mission, view::Language};

impl View {
    pub(super) fn final_sections(
        &self,
        game: &Mission,
        it: ItemInstance,
        def: &ItemDefinition,
    ) -> Vec<Section> {
        let world = &game.world;
        let lang = self.language;
        let mut sections = Vec::new();
        if let Some(recipes) = game.recipes() {
            sections.push(self.repair_lines(world, recipes, def));
            if let Some(parts) = self.disassembly_lines(world, recipes, def) {
                sections.push(parts);
            }
        }

        if let Some([price, barter]) = world.item_prices(it.id) {
            let mut value = Section::default();
            let money = |cents: i64| decimal(cents as f64 / 100.0);
            let label = lang.text("가격: ", "Price: ");
            value.join(format!("{label}${}", money(price)));
            if price != barter {
                let label = lang.text("거래 가치: ", "Barter value: ");
                value.end(format!("{label}${}", money(barter)));
            }
            sections.push(value);
        }

        if let Some(recipes) = game.recipes() {
            let kind = world
                .contents(it.id)
                .map(|stack| stack.kind)
                .or_else(|| world.nested(it.id).next().map(|child| child.kind))
                .unwrap_or(it.kind);
            let mut uses = Section::default();
            uses.line(ingredient_uses(lang, game, recipes, world.item_id(kind)));
            sections.push(uses);
        }
        sections
    }

    fn repair_lines(
        &self,
        world: &World,
        recipes: &RecipeCatalog,
        def: &ItemDefinition,
    ) -> Section {
        let mut section = Section::default();
        let lang = self.language;
        let data = world.map().catalog();
        let (tools, reinforce) = recipes.repair_options(def);
        let mut names: Vec<_> = tools
            .into_iter()
            .filter_map(|id| data.item_definition(id))
            .map(|tool| lang.item_name(tool))
            .collect();
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            section.line(
                lang.text(
                    "* 이 물품은 <bad>수리할 수 없습니다</bad>.",
                    "* This item is <bad>not repairable</bad>.",
                )
                .to_owned(),
            );
            return section;
        }
        let tools = match names.as_slice() {
            [head @ .., last] if head.len() > 1 => {
                format!("{}{}{last}", head.join(", "), lang.text(" 또는 ", ", or "))
            }
            _ => names.join(lang.text(" 또는 ", " or ")),
        };
        section.line(match lang.korean() {
            true => format!("<bold>수리</bold>하려면 {tools}(이)가 필요합니다."),
            false => format!("<bold>Repair</bold> using {tools}."),
        });
        if reinforce {
            section.line(
                lang.text(
                    "* 이 물품은 <good>보강</good>할 수 있습니다.",
                    "* This item can be <good>reinforced</good>.",
                )
                .to_owned(),
            );
        }
        section
    }

    fn disassembly_lines(
        &self,
        world: &World,
        recipes: &RecipeCatalog,
        def: &ItemDefinition,
    ) -> Option<Section> {
        let lang = self.language;
        let data = world.map().catalog();
        let (parts, moves) = self.disassembly_parts(world, recipes, def)?;
        if parts.is_empty() {
            return None;
        }
        let parts = listed(lang, &parts);
        let time = lang.long_duration(moves);
        let needs = recipes
            .disassembly(&def.id)
            .map(|r| r.requirements.reverse_tools())
            .unwrap_or_default();
        let tools = needs
            .tools
            .iter()
            .filter_map(|group| group.first())
            .map(|t| lang.tool_text(data, t, 1));
        let qualities = needs
            .qualities
            .iter()
            .filter_map(|group| group.first())
            .map(|q| lang.quality_text(data, q).trim_end_matches('.').to_owned());
        let needs = listed(lang, &tools.chain(qualities).collect::<Vec<_>>());
        let mut section = Section::default();
        section.line(match (lang.korean(), needs.is_empty()) {
            (true, true) => format!("<bold>분해</bold>하는 데 약 {time} 걸리며, {parts}(을)를 얻을 수 있습니다."),
            (true, false) => format!("<bold>분해</bold>하는 데 약 {time} 걸리며, {needs}(이)가 필요합니다.  <bold>분해 결과</bold>: {parts}"),
            (false, true) => format!("<bold>Disassembly</bold> takes about {time} and might yield: {parts}."),
            (false, false) => format!("<bold>Disassembly</bold> takes about {time}, requires {needs} and <bold>might yield</bold>: {parts}."),
        });
        Some(section)
    }
}

/// The BN cutoffs count recipes, not distinct result names. Check stock
/// only for the short list that actually prints individual products.
fn ingredient_uses(lang: Language, game: &Mission, recipes: &RecipeCatalog, id: &str) -> String {
    let world = &game.world;
    let data = world.map().catalog();
    let uses: Vec<_> = recipes
        .for_component(id)
        .filter(|r| data.item_definition(&r.result).is_some() && game.can_follow(&r.id))
        .take(25)
        .collect();
    match uses.len() {
        0 => lang
            .text(
                "이것으로 뭘 만들 수 있을지 아직 잘 모르겠습니다.",
                "You know of nothing you could craft with it.",
            )
            .to_owned(),
        25.. => lang
            .text(
                "제작 가능한 물품이 수십 종류도 넘습니다.",
                "You know dozens of things you could craft with it.",
            )
            .to_owned(),
        13..=24 => lang
            .text(
                "제작 가능한 물품이 다양합니다.",
                "You could use it to craft various other things.",
            )
            .to_owned(),
        _ => {
            let mut names: Vec<_> = uses
                .iter()
                .map(|r| {
                    let ready = world
                        .check_requirements(recipes, &r.requirements, 1)
                        .is_ok();
                    (lang.result_name(world, r), ready)
                })
                .collect();
            names.sort_unstable();
            let names: Vec<_> = names
                .into_iter()
                .map(|(name, ready)| {
                    if ready {
                        name.to_owned()
                    } else {
                        format!("<color_dark_gray>{name}</color>")
                    }
                })
                .collect();
            let label = lang.text("제작 가능한 물품: ", "You could use it to craft: ");
            format!("{label}{}", listed(lang, &names))
        }
    }
}
