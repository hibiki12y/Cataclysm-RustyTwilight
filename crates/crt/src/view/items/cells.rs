//! The cells and refusals of BN's item windows that need more than the item:
//! the skills of the reader, the recipes of a book or the rules of a use.
use crt_core::{
    crafting::{Recipe, RecipeCatalog, Requirements},
    ItemDefinition, ItemInstance, Named, WieldDenial, World,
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
                tr("훈련 (현재)", "TRAINS (CURRENT)"),
                tr("제작법", "RECIPES"),
                tr("흥미", "FUN"),
                tr("챕터당", "CHAPTER IN"),
            ],
            Some("disassemble") => vec![tr("획득", "YIELD"), tr("소요시간", "TIME")],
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
                let mut uses = world.item_uses();
                uses.extend(world.ground_uses());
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
            "wield" => {
                let near = world.with_cargo_at_hand();
                Box::new(move |it| Cells {
                    denial: near
                        .wield_check(it.id)
                        .and_then(Result::err)
                        .map(|why| self.wield_refusal(world, it, why)),
                    ..Default::default()
                })
            }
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

    /// BN `Character::can_wield`.
    fn wield_refusal(&self, world: &World, it: &ItemInstance, why: WieldDenial) -> String {
        let name = |kind| {
            world
                .item_definition(kind)
                .map_or("", |def| self.language.item_name(def))
        };
        let own = name(it.kind);
        let (ko, en) = match why {
            WieldDenial::NoArms => (
                "뭔가 들고 싶다면 최소한 팔이 하나는 있어야 합니다.".into(),
                "You need at least one arm to even consider wielding something.".into(),
            ),
            WieldDenial::HeldFast(kind) if kind == it.kind && it.equipped => (
                format!("{own}을(를) 손에서 놓을 수 없습니다."),
                format!("You cannot unwield your {own}."),
            ),
            WieldDenial::HeldFast(kind) => (
                format!("{} 때문에 {own}을(를) 손에 들 수 없습니다.", name(kind)),
                format!(
                    "The {} is preventing you from wielding the {own}.",
                    name(kind)
                ),
            ),
            WieldDenial::HandsHindered => (
                "착용한 장비 탓에 양손을 쓰는데 걸리적거립니다.".into(),
                "Something you are wearing hinders the use of both hands.".into(),
            ),
            WieldDenial::OneArm => (
                format!("{own}은(는) 한손만으로 들 수 없습니다."),
                format!("The {own} can't be wielded with only one arm."),
            ),
            WieldDenial::TooWeakForOneArm => (
                format!("{own}을(를) 한 손으로 들기에는 힘이 부족합니다."),
                format!("You are too weak to wield {own} with only one arm."),
            ),
            WieldDenial::TooHeavy => ("너무 무겁습니다.".into(), "It is too heavy.".into()),
            WieldDenial::NoRoom => (
                "소지품에 넣을 공간이 없습니다.".into(),
                "There is no room for it in your inventory.".into(),
            ),
            WieldDenial::Unsuitable => (
                "이 물품은 손에 들 수 없습니다.".into(),
                "You can't wield that item.".to_owned(),
            ),
        };
        if self.language.korean() {
            ko
        } else {
            en
        }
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
                lang.text("당신은 문맹입니다!", "You're illiterate!")
                    .to_owned(),
            );
        }
        if denial.is_none() && world.too_dark_to_read() {
            denial = Some(
                lang.text("너무 어두워서 읽을 수 없습니다!", "It's too dark to read!")
                    .to_owned(),
            );
        }
        let fun = world.book_fun(recipes, kind);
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
            figures: vec![
                trains,
                recipes,
                if fun == 0 {
                    String::new()
                } else {
                    format!("{fun:+}")
                },
                time.unwrap_or_default(),
            ],
            denial,
        }
    }

    /// The item card and the disassembly selector preview the same
    /// recoverable alternative from each group, including paper from books.
    pub(super) fn disassembly_parts(
        &self,
        world: &World,
        recipes: &RecipeCatalog,
        def: &ItemDefinition,
    ) -> Option<(Vec<String>, u32)> {
        let data = world.map().catalog();
        let part = |id: &str, count: u32| {
            let kind = data.item_kind(id)?;
            let name = self.language.counted_item(world, kind, u64::from(count));
            Some(format!("{count} {name}"))
        };
        if let Some(recipe) = recipes.disassembly(&def.id) {
            let parts = recipe
                .requirements
                .components
                .iter()
                .filter_map(|group| {
                    let first = group.iter().find(|p| {
                        p.recoverable
                            && data
                                .item_definition(&p.id)
                                .is_some_and(|d| !d.flags.contains("UNRECOVERABLE"))
                    })?;
                    part(&first.id, first.count.unsigned_abs())
                })
                .collect();
            Some((parts, recipe.time_moves))
        } else {
            let pages = recipes.paper_pages(def)?;
            Some((vec![part("paper", pages)?], pages.checked_mul(10)?))
        }
    }

    /// BN `disassemble_inventory_preset`.
    fn parts_cells(&self, session: &Session, it: &ItemInstance) -> Cells {
        let world = &session.mission.world;
        let Some((recipes, def)) = session
            .mission
            .recipes()
            .zip(world.item_definition(it.kind))
        else {
            return Cells::default();
        };
        let Some((parts, moves)) = self.disassembly_parts(world, recipes, def) else {
            return Cells::default();
        };
        let denial = self.disassembly_prerequisite(world, it, def).or_else(|| {
            world
                .dismantling_lack(recipes, &def.id)
                .map(|need| self.lacking(session, &need))
        });
        Cells {
            figures: vec![parts.join(", "), self.approximate(moves)],
            denial,
        }
    }

    /// Explain position, contents, or active-charge blocks checked by `recovery_plan`.
    fn disassembly_prerequisite(
        &self,
        world: &World,
        it: &ItemInstance,
        def: &ItemDefinition,
    ) -> Option<String> {
        let lang = self.language;
        let held = world.weapon_instance() == Some(it.id)
            && world.in_wave(crt_core::gates::ITEMS_WIELD_ANY);
        if it.position.is_none() && it.equipped && !held {
            return Some(
                lang.text(
                    "분해하기 전에 먼저 벗어야 합니다.",
                    "Take it off before disassembling.",
                )
                .to_owned(),
            );
        }
        if world.holds_items(it.id) || world.carried_creature(it.id).is_some() {
            return Some(
                lang.text(
                    "분해하기 전에 먼저 비워야 합니다.",
                    "Empty it before disassembling.",
                )
                .to_owned(),
            );
        }
        if world.tool_running(it.id) {
            return Some(
                lang.text(
                    "분해하기 전에 먼저 꺼야 합니다.",
                    "Turn it off before disassembling.",
                )
                .to_owned(),
            );
        }
        if world.tool_charges(it.id).unwrap_or(0) > 0
            || world.battery(it.id).is_some_and(|b| b.charges > 0)
        {
            return Some(
                lang.text(
                    "분해하기 전에 먼저 비워야 합니다.",
                    "Unload it before disassembling.",
                )
                .to_owned(),
            );
        }
        if def.flags.contains("NO_DISASSEMBLE") {
            return Some(
                lang.text(
                    "이 물품은 분해할 수 없습니다.",
                    "This item cannot be disassembled.",
                )
                .to_owned(),
            );
        }
        None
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

#[cfg(test)]
mod tests {
    use crate::{
        client::{
            tests::{shelter, Table},
            Command, Input,
        },
        controls::gear_testing::give,
        view::{Language, View},
    };

    /// What: Disassembly rows explain why worn clothing and non-empty
    /// containers cannot be disassembled yet in both English and Korean, and
    /// pressing Enter surfaces that exact reason without spending time; taking
    /// the garment off clears the denial and allows disassembly.
    /// Why: issue #321 showed yields promised with only "That cannot be done
    /// right now." on worn socks and a full water bottle.
    /// How: wear socks and hold a filled plastic bottle in the shelter, inspect
    /// `item_denial` and Enter feedback in EN/KO, then take off the socks and
    /// confirm `item_denial` becomes `None`.
    #[test]
    fn disassembly_explains_worn_item_and_full_container_in_en_and_ko() {
        let mut run = shelter();
        let socks = give(&mut run, "socks");
        let water = give(&mut run, "water_clean");
        let bottle = run
            .mission
            .world
            .instances()
            .find(|it| {
                it.position.is_none()
                    && (run.mission.world.contents(it.id).is_some() || it.id == water)
                    && run.mission.world.holds_items(it.id)
            })
            .expect("carried full bottle")
            .id;

        let mut desk = Table::new(&run);
        desk.done(Command::Action { id: "wear".into() }, &mut run);
        run.menu.id = Some(socks);
        desk.press(Input::Enter, &mut run);
        assert!(run.mission.world.worn_armor_ids().any(|id| id == socks));

        let socks_inst = run.mission.world.instance(socks).unwrap();
        let bottle_inst = run.mission.world.instance(bottle).unwrap();
        let en = View {
            language: Language::En,
            color: false,
        };
        let ko = View {
            language: Language::Ko,
            color: false,
        };
        assert_eq!(
            en.item_denial(&run, "disassemble", socks_inst).as_deref(),
            Some("Take it off before disassembling.")
        );
        assert_eq!(
            ko.item_denial(&run, "disassemble", socks_inst).as_deref(),
            Some("분해하기 전에 먼저 벗어야 합니다.")
        );
        assert_eq!(
            en.item_denial(&run, "disassemble", bottle_inst).as_deref(),
            Some("Empty it before disassembling.")
        );
        assert_eq!(
            ko.item_denial(&run, "disassemble", bottle_inst).as_deref(),
            Some("분해하기 전에 먼저 비워야 합니다.")
        );

        let before = run.mission.world.elapsed_moves();
        desk.done(
            Command::Action {
                id: "disassemble".into(),
            },
            &mut run,
        );
        run.menu.id = Some(socks);
        desk.press(Input::Enter, &mut run);
        assert_eq!(run.mission.world.elapsed_moves(), before);
        let report = run.report.as_ref().expect("refusal report");
        assert_eq!(
            report.text(Language::En),
            "Take it off before disassembling."
        );
        assert_eq!(
            report.text(Language::Ko),
            "분해하기 전에 먼저 벗어야 합니다."
        );
        run.menu.id = Some(bottle);
        desk.press(Input::Enter, &mut run);
        assert_eq!(run.mission.world.elapsed_moves(), before);
        let report = run.report.as_ref().expect("bottle refusal report");
        assert_eq!(report.text(Language::En), "Empty it before disassembling.");
        assert_eq!(
            report.text(Language::Ko),
            "분해하기 전에 먼저 비워야 합니다."
        );
        desk.press(Input::Esc, &mut run);

        desk.done(
            Command::Action {
                id: "take_off".into(),
            },
            &mut run,
        );
        run.menu.id = Some(socks);
        desk.press(Input::Enter, &mut run);
        let bag_socks = run.mission.world.instance(socks).unwrap();
        assert_eq!(en.item_denial(&run, "disassemble", bag_socks), None);
    }
}
