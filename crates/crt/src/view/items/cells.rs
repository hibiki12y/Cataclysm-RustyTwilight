//! The cells and refusals of BN's item windows that need more than the item:
//! the skills of the reader, the recipes of a book or the rules of a use.
use crt_core::{
    crafting::{Recipe, Requirements},
    ItemDefinition, ItemInstance, Named,
};

use crate::{
    controls::Session,
    view::{layers::wear_denial_words, uses, View},
};

/// The figures of one row and why BN draws it gray.
#[derive(Default)]
pub(super) struct Cells {
    pub figures: Vec<String>,
    pub denial: Option<String>,
}

impl View {
    pub(super) fn cell_columns(&self, action: Option<&str>) -> Vec<&'static str> {
        let tr = |ko, en| self.language.text(ko, en);
        match action {
            Some("apply") => vec![tr("행동", "ACTION")],
            Some("read") => vec![
                tr("배울 기술 (현재)", "TRAINS (CURRENT)"),
                tr("제작법", "RECIPES"),
                tr("한 장 시간", "CHAPTER IN"),
            ],
            Some("disassemble") => vec![tr("얻는 것", "YIELD"), tr("시간", "TIME")],
            _ => Vec::new(),
        }
    }

    /// None leaves the row as it is. The rules of all uses are read once.
    pub(super) fn item_cells(
        &self,
        session: &Session,
        action: Option<&str>,
        items: &[ItemInstance],
    ) -> Option<Vec<Cells>> {
        let world = &session.mission.world;
        let lang = self.language;
        let cells: Box<dyn Fn(&ItemInstance) -> Cells + '_> = match action? {
            "apply" => {
                let uses = world.item_uses();
                Box::new(move |it| {
                    let (label, denial) = uses::purpose(session, &uses, it.id, lang);
                    Cells {
                        figures: vec![label],
                        denial,
                    }
                })
            }
            "read" => Box::new(move |it| self.book_cells(session, it)),
            "disassemble" => Box::new(move |it| self.parts_cells(session, it)),
            "wear" | "take_off" => Box::new(move |it| Cells {
                denial: world.wear_denial(it.id).map(|why| {
                    let (ko, en) = wear_denial_words(why);
                    lang.text(ko, en).to_owned()
                }),
                ..Default::default()
            }),
            _ => return None,
        };
        Some(items.iter().map(cells).collect())
    }

    pub(crate) fn item_denial(
        &self,
        session: &Session,
        action: &str,
        it: ItemInstance,
    ) -> Option<String> {
        self.item_cells(session, Some(action), &[it])?.pop()?.denial
    }

    /// BN `read_inventory_preset`.
    fn book_cells(&self, session: &Session, it: &ItemInstance) -> Cells {
        let world = &session.mission.world;
        let data = world.map().catalog();
        let lang = self.language;
        let kind = world.item_id(it.kind);
        let Some((recipes, book)) = session
            .mission
            .recipes()
            .and_then(|recipes| Some((recipes, recipes.chapter(kind)?)))
        else {
            return Cells::default();
        };
        let level = |skill: &str| world.training().map_or(0, |t| t.level(skill));
        let mut denial = None;
        let trains = match &book.skill {
            _ if book.martial_art.is_some() => lang.text("무술", "martial arts").to_owned(),
            None => String::new(),
            Some(skill) => {
                let (name, now) = (lang.named(data, Named::Skill, skill), level(skill));
                let (from, to) = (book.required, book.max_level);
                if now < from {
                    denial = Some(
                        lang.text(
                            &format!("이해하려면 {name} {from}이(가) 필요합니다. 현재 {now}"),
                            &format!("{name} {from} needed to understand.  You have {now}"),
                        )
                        .to_owned(),
                    );
                    lang.text(
                        &format!("{name} {from}에서 {to}까지 ({now})"),
                        &format!("{name} from {from} to {to} ({now})"),
                    )
                    .to_owned()
                } else {
                    lang.text(
                        &format!("{name} {to}까지 ({now})"),
                        &format!("{name} to {to} ({now})"),
                    )
                    .to_owned()
                }
            }
        };
        if world.training().is_some_and(|t| t.has_trait("ILLITERATE")) {
            denial = Some(
                lang.text("글을 읽지 못합니다!", "You're illiterate!")
                    .to_owned(),
            );
        }
        let unlearned = |recipe: &&Recipe| {
            recipe.book_learn.contains_key(kind) && !session.mission.knows_recipe(&recipe.id)
        };
        let recipes = match recipes.recipes.values().filter(unlearned).count() {
            0 => String::new(),
            n => n.to_string(),
        };
        let time = world
            .chapter_moves(book)
            .map(|moves| self.approximate(moves));
        Cells {
            figures: vec![trains, recipes, time.unwrap_or_default()],
            denial,
        }
    }

    /// BN `disassemble_inventory_preset`.
    fn parts_cells(&self, session: &Session, it: &ItemInstance) -> Cells {
        let world = &session.mission.world;
        let data = world.map().catalog();
        let name = |id: &str| {
            data.item_definition(id)
                .map_or(id, |def| self.language.item_name(def))
                .to_owned()
        };
        let Some((recipes, def)) = session
            .mission
            .recipes()
            .zip(world.item_definition(it.kind))
        else {
            return Cells::default();
        };
        let (parts, moves) = if let Some(recipe) = recipes.disassembly(&def.id) {
            let parts = recipe
                .requirements
                .components
                .iter()
                .filter_map(|group| {
                    group.iter().find(|part| {
                        let def = data.item_definition(&part.id);
                        let whole = |def: &ItemDefinition| !def.flags.contains("UNRECOVERABLE");
                        part.recoverable && def.is_some_and(whole)
                    })
                })
                .map(|part| format!("{} {}", part.count, name(&part.id)))
                .collect::<Vec<_>>();
            (parts, recipe.time_moves)
        } else if let Some(pages) = recipes.paper_pages(def) {
            (vec![format!("{pages} {}", name("paper"))], pages * 10)
        } else {
            return Cells::default();
        };
        Cells {
            figures: vec![parts.join(", "), self.approximate(moves)],
            denial: world
                .dismantling_lack(recipes, &def.id)
                .map(|need| self.lacking(session, &need)),
        }
    }

    fn lacking(&self, session: &Session, need: &Requirements) -> String {
        let data = session.mission.world.map().catalog();
        let lang = self.language;
        let qualities = need.qualities.iter().flatten().map(|need| {
            let quality = lang.named(data, Named::Quality, &need.id);
            let (amount, level) = (need.amount, need.level);
            let tools = if amount == 1 { "tool" } else { "tools" };
            lang.text(
                &format!("{quality} {level} 이상인 도구 {amount}개"),
                &format!("{amount} {tools} with {quality} of {level} or more"),
            )
            .to_owned()
        });
        let tools = need.tools.iter().flatten().map(|tool| {
            let name = data
                .item_definition(&tool.id)
                .map_or(tool.id.as_str(), |def| lang.item_name(def));
            match tool.count {
                n @ 1.. => lang
                    .text(
                        &format!("{name} (충전량 {n})"),
                        &format!("a {name} with {n} charges"),
                    )
                    .to_owned(),
                _ => name.to_owned(),
            }
        });
        // BN names the first of the tools that would do.
        let name = qualities.chain(tools).next().unwrap_or_default();
        lang.text(&format!("필요: {name}"), &format!("You need {name}."))
            .to_owned()
    }

    /// The largest unit alone, as in BN `to_string_clipped`.
    fn approximate(&self, moves: u32) -> String {
        self.shelf_life(u64::from(moves.div_ceil(crt_core::MOVES_PER_TURN)).max(1))
    }
}
