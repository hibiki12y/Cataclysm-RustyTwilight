//! The sections of `item::info` about what an item holds, takes or teaches:
//! rounds, contents, gun modifications, books and the shelf life of food.
use std::collections::BTreeSet;

use crt_core::{Described, FoodStorage, Freshness, Item, ItemInstance, Named, World};

use super::{number, Section, View};
use crate::{mission::Mission, view::Language};

/// `enumerate_as_string`. The Korean of Bright Nights has no word for `and`.
pub(super) fn listed(lang: Language, names: &[String]) -> String {
    let (last, two) = match lang.korean() {
        true => (", ", ", "),
        false => (", and ", " and "),
    };
    match names {
        [a, b] => format!("{a}{two}{b}"),
        [head @ .., tail] if head.len() > 1 => format!("{}{last}{tail}", head.join(", ")),
        names => names.concat(),
    }
}

fn round_name<'a>(lang: Language, world: &'a World, id: &'a str) -> &'a str {
    lang.named(world.map().catalog(), Named::Ammunition, id)
}

/// `gunmod_location::name`: the translated id.
pub(in crate::view::items) fn place(lang: Language, id: &str) -> &str {
    lang.lookup_inline(id, None, None)
        .unwrap_or_else(|| lang.creation_fallback("gunmod_location", id, false))
}

impl View {
    /// The first line of `item::ammo_info` for a loose round.
    pub(super) fn round_type(&self, world: &World, kind: Item) -> Option<String> {
        let lang = self.language;
        let round = world.map().catalog().ammo_stats(kind)?;
        let label = lang.text("<bold>탄약 종류</bold>: ", "<bold>Ammunition type</bold>: ");
        Some(format!(
            "{label}{}",
            round_name(lang, world, &round.ammo_type)
        ))
    }

    /// How many rounds of each type fit.
    fn capacity(&self, out: &mut Section, world: &World, types: &BTreeSet<String>, room: u16) {
        let lang = self.language;
        let count = number(room.into());
        for id in types {
            let name = round_name(lang, world, id);
            out.line(match lang.korean() {
                true => format!("장탄량:{name} {count}발"),
                false => format!(
                    "Capacity: {count} round{} of {name}",
                    if room == 1 { "" } else { "s" }
                ),
            });
        }
    }

    /// The end of `item::gun_info`: the magazine and the rounds of the gun.
    pub(super) fn gun_store(&self, game: &Mission, it: ItemInstance, out: &mut Section) {
        let (world, lang) = (&game.world, self.language);
        let Some(gun) = world.fitted_gun_stats(it.id) else {
            return;
        };
        let state = world.ranged_weapon(it.id);
        let magazine = state.and_then(|state| state.magazine);
        if let Some(magazine) = magazine {
            let label = lang.text("장탄량: ", "Magazine: ");
            let name = self.item(game, magazine).1;
            out.line(format!("{label}<stat>{name}</stat>"));
        }
        let room = state.map_or(0, |state| state.capacity);
        if (magazine.is_some() || gun.integral()) && room > 0 {
            self.capacity(out, world, &gun.ammo_types, room);
        } else if magazine.is_none() && !gun.integral() {
            let names: Vec<_> = gun
                .ammo_types
                .iter()
                .map(|id| round_name(lang, world, id))
                .collect();
            out.line(format!(
                "{}{}",
                lang.text("사용 탄약: ", "Type: "),
                names.join(", ")
            ));
        }
    }

    /// The magazines that the gun takes.
    pub(super) fn magazine_names(&self, world: &World, it: ItemInstance) -> Section {
        let lang = self.language;
        let data = world.map().catalog();
        let mut out = Section::default();
        let fits: BTreeSet<_> = world
            .fitted_gun_stats(it.id)
            .into_iter()
            .filter(|gun| !gun.integral())
            .flat_map(|gun| gun.magazines.clone().into_values().flatten())
            .collect();
        let names: Vec<_> = fits
            .iter()
            .filter_map(|id| data.item_definition(id))
            .map(|def| lang.item_name(def).to_owned())
            .collect();
        if !names.is_empty() {
            let label = lang.text(
                "<bold>호환 탄창</bold>:",
                "<bold>Compatible magazines</bold>: ",
            );
            out.line(format!("{label}{}", listed(lang, &names)));
        }
        out
    }

    /// `item::magazine_info`.
    pub(super) fn magazine_lines(&self, world: &World, kind: Item) -> Section {
        let lang = self.language;
        let mut out = Section::default();
        let Some(magazine) = world.map().catalog().magazine_stats(kind) else {
            return out;
        };
        let sealed = world
            .map()
            .catalog()
            .item_definition(world.item_id(kind))
            .is_some_and(|def| def.flags.contains("NO_RELOAD"));
        if sealed {
            return out;
        }
        self.capacity(&mut out, world, &magazine.ammo_types, magazine.capacity);
        let moves = number(magazine.reload_time.into());
        out.line(match lang.korean() {
            true => format!("재장전 시간: 한 발 당 {moves} 행동력"),
            false => format!("Reload time: {moves} moves per round"),
        });
        out
    }

    /// The line of `item::gun_info` above the figures of an empty gun.
    pub(super) fn assumed_lines(&self, game: &Mission, it: ItemInstance) -> Section {
        let mut out = Section::default();
        if let Some(round) = game.world.assumed_round(it.id) {
            let label = self.language.text(
                "무기가 <bad>장전되지 않았습니다</bad>. 아래는 기본 탄약을 기준으로 한 능력치입니다: ",
                "Weapon is <bad>not loaded</bad>, so stats below assume the default ammo: ",
            );
            out.line(format!("{label}<stat>{}</stat>", self.item(game, round).1));
        }
        out
    }

    /// `item::contents_info`: the parts of a gun, then what is inside.
    pub(super) fn content_sections(&self, game: &Mission, it: ItemInstance) -> Vec<Section> {
        let (world, lang) = (&game.world, self.language);
        let data = world.map().catalog();
        let about = |kind| {
            lang.catalog_description(data, Described::Item, world.item_id(kind))
                .map(|text| text.to_string())
        };
        let mut all = Vec::new();
        for (_, kind) in world.gun_mods(it.id) {
            let Some(part) = data.gun_mod_stats(kind) else {
                continue;
            };
            let label = match part.permanent {
                true => lang.text("일체형 부품: ", "Integrated mod: "),
                false => lang.text("개조: ", "Mod: "),
            };
            let mut out = Section::default();
            let name = self.item(game, kind).1;
            out.line(format!(
                "{label}<bold>{name}</bold> ({})",
                place(lang, &part.location)
            ));
            about(kind).into_iter().for_each(|text| out.line(text));
            all.push(out);
        }
        let mut inside: Vec<(Item, String)> = Vec::new();
        let mut written = Vec::new();
        if let Some(stack) = world.contents(it.id) {
            inside.push((stack.kind, format!(" ×{}", stack.charges)));
        }
        for item in world.nested(it.id).filter(|item| item.depth == 1) {
            let text = world.item_writing(item.id, game.seed().unwrap_or(0));
            written.extend(text.map(|text| (inside.len(), lang.written(text))));
            inside.push((item.kind, String::new()));
        }
        let gun = world.ranged_weapon(it.id);
        if let Some((gun, magazine)) = gun.and_then(|gun| Some((gun, gun.magazine?))) {
            inside.push((magazine, format!(" ({}/{})", gun.rounds, gun.capacity)));
        } else if let Some((round, count)) = gun
            .and_then(|gun| Some((gun.ammo?, gun.rounds)))
            .or_else(|| world.magazine_load(it.id))
        {
            inside.push((round, format!(" ×{count}")));
        }
        let mut out = Section::default();
        for (i, (kind, count)) in inside.into_iter().enumerate() {
            out.line(match i {
                0 => lang
                    .text(
                        "<bold>물건 속 내용물</bold>:",
                        "<bold>Contents of this item</bold>:",
                    )
                    .to_owned(),
                _ => " ".into(),
            });
            out.line(format!("{}{count}", self.item(game, kind).1));
            let own = written.iter().find(|(at, _)| *at == i);
            let text = own.map(|(_, text)| text.clone()).or_else(|| about(kind));
            text.into_iter().for_each(|text| out.line(text));
        }
        all.push(out);
        all
    }

    /// `item::gunmod_info`.
    pub(super) fn gun_mod_sections(&self, game: &Mission, kind: Item) -> Vec<Section> {
        let (world, lang) = (&game.world, self.language);
        let data = world.map().catalog();
        let Some(part) = data.gun_mod_stats(kind) else {
            return Vec::new();
        };
        let facts = part.facts();
        let mut out = Section::default();
        let reach = data
            .item_definition(world.item_id(kind))
            .is_some_and(|def| def.flags.contains("REACH_ATTACK"));
        if reach {
            out.line(
                lang.text(
                    "총기에 장착하면, <info>인접하지 않은 적에게도 근접 공격</info>이 <good>가능해집니다</good>.",
                    "When attached to a gun, <good>allows</good> making <info>reach melee attacks</info> with it.",
                )
                .to_owned(),
            );
        }
        let plus = |value: i32| (value != 0).then(|| super::signed(value.into()));
        let plain = |value: Option<u16>| value.map(|value| number(value.into()));
        for (label, value) in [
            (
                lang.text("분산도 보정치: ", "Dispersion modifier: "),
                plus(part.dispersion),
            ),
            (
                lang.text("시야 분산도: ", "Sight dispersion: "),
                plain(part.sight_dispersion),
            ),
            (
                lang.text("조준 속도: ", "Aim speed: "),
                plain(part.aim_speed),
            ),
            (lang.text("사격 피해량: ", "Damage: "), plus(facts.damage)),
            (
                lang.text("장갑관통력: ", "Armor-pierce: "),
                plus(facts.pierce),
            ),
            (
                lang.text("조작성 보정치: ", "Handling modifier: "),
                plus(part.handling),
            ),
            (
                lang.text("사거리 보정치: ", "Range modifier: "),
                plus(part.range),
            ),
        ] {
            if let Some(value) = value {
                out.line(format!("{label}{value}"));
            }
        }
        for id in facts.ammo {
            let label = lang.text("탄약: ", "Ammo: ");
            out.line(format!(
                "{label}<stat>{}</stat>",
                round_name(lang, world, id)
            ));
        }
        if part.reload != 0 {
            let label = lang.text("재장전 보정치: ", "Reload modifier: ");
            out.line(format!("{label}{}%", number(part.reload.into())));
        }
        let mut slots = Section::default();
        if !part.add_mod.is_empty() {
            let label = lang.text(
                "<bold>부품 장착지점을 추가합니다: </bold>",
                "<bold>Adds mod locations: </bold> ",
            );
            let each: Vec<_> = part
                .add_mod
                .iter()
                .map(|(id, count)| format!("<bold>{count}</bold> {}", place(lang, id)))
                .collect();
            slots.line(format!("{label}{}.", each.join("; ")));
        }

        let mut fits = Section::default();
        let mut allowed = |title: &str, items: &BTreeSet<String>, groups: &[BTreeSet<String>]| {
            fits.line(title.to_owned());
            let info = |name: &str| format!("<info>{name}</info>");
            if !items.is_empty() {
                let names: Vec<_> = items
                    .iter()
                    .map(|id| {
                        let name = data.item_definition(id).map(|def| lang.item_name(def));
                        info(name.unwrap_or(id))
                    })
                    .collect();
                let label = lang.text("상세: ", "  Specific: ");
                fits.line(format!("{label}{}", listed(lang, &names)));
            }
            if !groups.is_empty() {
                let groups: Vec<_> = groups
                    .iter()
                    .map(|group| {
                        let names: Vec<_> = group
                            .iter()
                            .map(|id| info(lang.named(data, Named::WeaponCategory, id)))
                            .collect();
                        format!("[{}]", names.join(", "))
                    })
                    .collect();
                let label = lang.text("분류: ", "  Category: ");
                fits.line(format!(
                    "{label}{}",
                    groups.join(lang.text(" 또는 ", " or "))
                ));
            }
        };
        let title = lang.text("<bold>용도:</bold>", "<bold>Used on:</bold>");
        allowed(title, facts.targets, facts.categories);
        if !(facts.excludes.is_empty() && facts.excluded_categories.is_empty()) {
            let title = lang.text(
                "다음 물품에 <bold>사용할 수 없습니다</bold>:",
                "<bold>Cannot be used on:</bold>",
            );
            allowed(title, facts.excludes, facts.excluded_categories);
        }
        let label = lang.text("위치: ", "Location: ");
        fits.line(format!("{label}{}", place(lang, &part.location)));
        if !facts.blacklist.is_empty() {
            let label = lang.text(
                "<bold>부품 장착지점과 호환되지 않습니다: </bold>",
                "<bold>Incompatible with mod location: </bold> ",
            );
            let names: Vec<_> = facts.blacklist.iter().map(|id| place(lang, id)).collect();
            fits.line(format!("{label}{}.", names.join(", ")));
        }
        vec![out, slots, fits]
    }

    /// `item::book_info`. This port does not record which books were opened,
    /// so it does not tell that.
    pub(super) fn book_sections(&self, game: &Mission, kind: Item) -> Vec<Section> {
        let (world, lang) = (&game.world, self.language);
        let data = world.map().catalog();
        let id = world.item_id(kind);
        let Some((recipes, book)) = game.recipes().and_then(|all| Some((all, all.chapter(id)?)))
        else {
            return Vec::new();
        };
        let mut out = Section::default();
        let mut tell = |ko: String, en: String| out.line(if lang.korean() { ko } else { en });
        let level = |skill: &str| world.training().map_or(0, |t| t.level(skill));
        match &book.martial_art {
            Some(style) => {
                tell(
                    "일종의 <info>무술 훈련 지도서</info>입니다.".into(),
                    "Some sort of <info>martial arts training manual</info>.".into(),
                );
                let style = lang.style_name(data, style);
                tell(
                    format!("<info>{style}</info>(을)를 배울 수 있습니다."),
                    format!("You can learn <info>{style}</info> style from it."),
                );
            }
            None if book.skill.is_none() => {
                tell("재미를 위해 읽는 것입니다.".into(), "Just for fun.".into())
            }
            None => {}
        }
        if book.required == 0 {
            tell(
                "<info>초심자도 이해할 수 있습니다</info>.".into(),
                "It can be <info>understood by beginners</info>.".into(),
            );
        }
        if let Some(skill) = &book.skill {
            let name = lang.named(data, Named::Skill, skill);
            let [most, now, least] =
                [book.max_level, level(skill), book.required].map(|n| number(n.into()));
            tell(
                format!("<info>{name}기술</info>을 {most}까지 성장시킬 수 있습니다."),
                format!("Can bring <info>{name} skill to</info> {most}."),
            );
            tell(
                format!("당신의 현재 <stat>{name} 기술</stat>은 {now} 수준입니다."),
                format!("Your current <stat>{name} skill</stat> is {now}."),
            );
            if book.required != 0 {
                tell(
                    format!(
                        "이해하려면 <info>{name} 기술의 수준</info>이 {least}(은)는 되어야 합니다."
                    ),
                    format!("<info>Requires {name} level</info> {least} to understand."),
                );
            }
        }
        if book.intelligence != 0 {
            let need = number(book.intelligence.into());
            tell(
                format!("쉽게 읽으려면 <info>지능</info>이 {need}(은)는 되어야 합니다."),
                format!("Requires <info>intelligence of</info> {need} to easily read."),
            );
        }
        let minutes = book.moves / crt_core::MOVES_PER_TURN / 60;
        let time = number(minutes.into());
        let plural = if minutes == 1 { "" } else { "s" };
        match book.martial_art {
            Some(_) => tell(
                format!("이 책을 따라 <info>훈련</info>하는데 {time} <info>분</info>이 걸립니다."),
                format!("<info>A training session</info> with this book takes {time} <info>minute{plural}</info>."),
            ),
            None => tell(
                format!("이 책은 한 챕터를 읽는데 {time} <info>분이 걸립니다</info>."),
                format!("A chapter of this book takes {time} <info>minute{plural} to read</info>."),
            ),
        }

        let hidden = |recipe: &&crt_core::crafting::Recipe| {
            recipe.book_learn.get(id).is_some_and(|&level| level < 0)
                && !game.knows_recipe(&recipe.id)
        };
        let mut names: Vec<_> = recipes
            .recipes
            .values()
            .filter(|recipe| !hidden(recipe))
            .filter_map(|recipe| {
                let need = recipe.book_level(id, book.required)?;
                let name = lang.result_name(world, recipe);
                let known = game.knows_recipe(&recipe.id);
                let able = recipe.skill_used.as_ref().map_or(0, |id| level(id)) >= need;
                let ink = match (known, able) {
                    (true, _) => "white",
                    (_, true) => "dark_gray",
                    _ => "brown",
                };
                Some((name.to_owned(), format!("<color_{ink}>{name}</color>")))
            })
            .collect();
        names.sort();
        let more = recipes.recipes.values().any(|recipe| hidden(&recipe));
        let mut list = Section::default();
        if !names.is_empty() {
            let count = names.len();
            let names: Vec<_> = names.into_iter().map(|(_, name)| name).collect();
            let names = listed(lang, &names);
            list.line(match lang.korean() {
                true => format!("이 책에 실린 제작법 {count}개: {names}"),
                false => format!(
                    "This book contains {count} crafting recipe{}: {names}",
                    if count == 1 { "" } else { "s" }
                ),
            });
        }
        if more {
            let line = lang.text(
                "<good>제작법을 더</good> 알아내는데 도움이 될지도 모릅니다.",
                "It might help you figuring out some <good>more recipes</good>.",
            );
            list.line(line.to_owned());
        }
        vec![out, list]
    }

    /// The sentences of `item::food_info` about rot.
    pub(super) fn rot_lines(&self, world: &World, it: ItemInstance, out: &mut Section) {
        let lang = self.language;
        let Some(food) = world
            .food(it.id)
            .filter(|food| food.stats.spoils_seconds > 0)
        else {
            return;
        };
        let life = self.shelf_life(food.stats.spoils_seconds);
        out.line(match lang.korean() {
            true => format!("* 이 음식은 <neutral>썩을 수 있으며</neutral>, 상온에서 유통기한이 약 <info>{life}</info> 정도 될 것입니다."),
            false => format!("* This food is <neutral>perishable</neutral>, and at room temperature has an estimated nominal shelf life of <info>{life}</info>."),
        });
        let storage = food.temperature.map(|at| at.storage);
        let left = food.stats.spoils_seconds.saturating_sub(food.age_seconds);
        out.line(match storage {
            _ if food.preserved => self.kept_fresh(),
            Some(FoodStorage::Freezer) => self.kept_fresh(),
            Some(storage @ (FoodStorage::Fridge | FoodStorage::RootCellar)) => {
                let rot = storage.most_rot_per_hour();
                let left = self.shelf_life(left * 3600 / u64::from(rot));
                match lang.korean() {
                    true => format!("* 현재 보관 상태일 때 부패를 <neutral>부분적으로</neutral> 방지합니다. 최소한 <info>{left}</info>까지는 신선한 상태로 유지될 것입니다."),
                    false => format!("* Current storage conditions <neutral>partially</neutral> protect this item from rot.  It will stay fresh at least <info>{left}</info>."),
                }
            }
            _ => lang
                .text(
                    "* 현재 보관상태일 때 부패를 <bad>방지하지 못합니다</bad>.",
                    "* Current storage conditions <bad>do not</bad> protect this item from rot.",
                )
                .to_owned(),
        });
        if food.freshness == Freshness::Rotten {
            out.line(match world.training().is_some_and(|t| t.has_trait("SAPROPHAGE")) {
                true => lang.text(
                    "이 음식은 <neutral>부패</neutral>하기 시작했지만, <info>소화시킬 수 있습니다</info>.",
                    "This food has started to <neutral>rot</neutral>, but <info>you can tolerate it</info>.",
                ),
                false => lang.text(
                    "이 음식은 <bad>부패</bad>하기 시작했습니다. 이걸 <info>먹는 것</info>은 <bad>정말 좋지 못한 생각</bad>입니다.",
                    "This food has started to <bad>rot</bad>. <info>Eating</info> it would be a <bad>very bad idea</bad>.",
                ),
            }
            .to_owned());
        }
    }

    fn kept_fresh(&self) -> String {
        self.language
            .text(
                "* 현재 보관 상태일 때 부패가 <good>완전히 방지됩니다</good>. 반영구적으로 신선한 상태로 유지될 것입니다.",
                "* Current storage conditions <good>fully</good> protect this item from rot.  It will stay fresh indefinitely.",
            )
            .to_owned()
    }
}
