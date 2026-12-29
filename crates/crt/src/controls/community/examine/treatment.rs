//! BN game::npc_menu → Use item on. Only the final body-part choice is a deed.
use super::*;
use crate::view::{
    seconds,
    uses::{remedy_denial_message, strength},
};
use crt_core::{CareReport, Item, UseDenial, UseRule};

const CANCEL: u64 = 7;

#[derive(Clone, Copy)]
struct Remedy {
    item: u64,
    slot: usize,
    kind: Item,
    count: u16,
    key: u64,
}

impl Remedy {
    fn part(self, part: BodyPart) -> u64 {
        self.key | (1 + part.main_index() as u64)
    }

    fn record(self, id: u32, part: BodyPart) -> String {
        format!("{id} {} {} {}", self.item, self.slot, part.id())
    }
}

/// A delayed row must still refer to the same patient, copy and use. Hash all
/// their bytes as in the dialogue picker. Suffixes 1–6 name parts and 7 cancels.
fn remedies(world: &World, id: u32) -> Vec<Remedy> {
    let mut seen = std::collections::BTreeSet::new();
    world
        .resident_remedies(id)
        .into_iter()
        .map(|(item, slot, kind)| {
            // The use id of a liquid is that of its vessel. Replacing the
            // contents or spending a dose invalidates the old body window.
            let (contents, count) = world.contents(item).filter(|c| c.kind == kind).map_or_else(
                || (0, world.pack_charges(item).unwrap_or(1)),
                |c| (c.id, c.charges),
            );
            let hash = id
                .to_le_bytes()
                .into_iter()
                .chain(item.to_le_bytes())
                .chain((slot as u64).to_le_bytes())
                .chain(contents.to_le_bytes())
                .chain(count.to_le_bytes())
                .chain(world.item_id(kind).bytes())
                .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
                    (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
                });
            let mut key = (1 << 63) | (hash << 3);
            while !seen.insert(key) {
                key = (1 << 63) | key.wrapping_add(8);
            }
            Remedy {
                item,
                slot,
                kind,
                count,
                key,
            }
        })
        .collect()
}

fn resolve(world: &World, id: u32, key: u64) -> Option<Remedy> {
    remedies(world, id)
        .into_iter()
        .find(|remedy| remedy.key == key)
}

pub(super) fn open(game: &mut Session, id: u32) {
    if game.mission.world.resident_remedies(id).is_empty() {
        game.cancel();
        game.observe_message(Message::new(Tone::Plain, "아무것도 안 함", "Never mind"));
    } else {
        game.npc_page(row(id, ITEM), None);
    }
}

fn denial(world: &World, npc: &Npc, kind: Item, why: &UseDenial) -> Message {
    if *why == UseDenial::Incompatible {
        let name = |lang| control::shown_name(world, npc.id, &npc.name, lang);
        return Message::new(
            Tone::Warn,
            &format!("{}에게는 맞지 않는 치료품입니다.", name(Language::Ko)),
            &format!(
                "{}'s biology is not compatible with that item.",
                name(Language::En)
            ),
        );
    }
    remedy_denial_message(world, kind, why)
}

pub(super) fn items(list: &mut ListPanel, world: &World, npc: &Npc, lang: Language) {
    list.title = lang
        .text("어떤 물품을 사용합니까?", "Use which item?")
        .into();
    let options = remedies(world, npc.id);
    // The terminal sends j and k for Down and Up, even in a lettered list.
    let letter = |r: &Remedy| {
        world
            .item_letter(r.item)
            .filter(|key| key.is_ascii_alphanumeric() && !"jkqQPR".contains(*key))
    };
    let reserved: String = options.iter().filter_map(letter).collect();
    let mut automatic = "abcdefghilmnotuvxyzABCDEFGHILMNOTUVXYZ0123456789"
        .chars()
        .filter(|&key| !reserved.contains(key));
    for r in options {
        let mut cells = vec![lang.item_name_of(world, r.kind).to_owned()];
        if r.count > 1 {
            cells.push(format!("×{}", r.count));
        }
        let detail = match world.resident_remedy_cost(npc.id, r.item, r.slot) {
            Ok(cost) => {
                cells.push(format!("{}{}", seconds(cost.into()), lang.text("초", "s")));
                String::new()
            }
            Err(why) => denial(world, npc, r.kind, &why).text(lang).to_owned(),
        };
        list.rows.push(PanelRow {
            shortcut: letter(&r).or_else(|| automatic.next()),
            detail,
            ..PanelRow::new(r.key, cells)
        });
    }
}

fn preview(world: &World, id: u32, r: Remedy, part: BodyPart, lang: Language) -> String {
    let Some((_, action)) = world.use_action(r.item, r.slot) else {
        return String::new();
    };
    let UseRule::Heal(rule) = &action.rule else {
        return String::new();
    };
    let level = world.skill("firstaid");
    let mut text = Vec::new();
    let hp = world.resident_remedy_healing(id, r.item, r.slot, part);
    if hp > 0 {
        text.push(format!("+{hp} HP"));
    }
    for (label, power) in [
        (lang.text("붕대", "Bandage"), rule.bandage.at(level)),
        (lang.text("소독", "Disinfect"), rule.disinfect.at(level)),
    ] {
        if power > 0 {
            text.push(format!("{label} {}", strength(lang, power)));
        }
    }
    for effect in world
        .resident_effects(id)
        .iter()
        .filter(|e| e.part == part.id())
    {
        let (label, chance) = match effect.id {
            "bleed" => (lang.text("지혈", "Stop bleeding"), rule.bleed),
            "bite" => (lang.text("물린 상처 세척", "Clean bite"), rule.bite),
            "infected" => (lang.text("감염 치료", "Cure infection"), rule.infect),
            _ => continue,
        };
        text.push(format!("{label} {}%", chance.ppm / 10_000));
    }
    text.join(" · ")
}

pub(super) fn parts(list: &mut ListPanel, world: &World, npc: &Npc, key: u64, lang: Language) {
    let Some(r) = resolve(world, npc.id, key) else {
        return;
    };
    if !matches!(
        world.resident_remedy_cost(npc.id, r.item, r.slot),
        Ok(_) | Err(UseDenial::NoPartHelped)
    ) {
        return;
    }
    let eligible = world.resident_remedy_parts(npc.id, r.item, r.slot);
    let name = control::shown_name(world, npc.id, &npc.name, lang);
    let item = lang.item_name_of(world, r.kind);
    list.title = lang
        .text(
            &format!("{name}에게 {item}을(를) 사용할 부위를 선택하세요."),
            &format!("Select a body part of {name} for {item}:"),
        )
        .to_owned();
    let effects = world.resident_effects(npc.id);
    // Character::body_window uses uilist's DEFAULT_HOTKEYS on enabled rows.
    let mut keys = '1'..='6';
    for (part, mut cells) in body_rows(world, npc, lang) {
        cells.extend(
            effects
                .iter()
                .filter(|e| e.part == part.id())
                .filter_map(|e| effect_label(e, lang)),
        );
        let enabled = eligible.contains(&part);
        list.rows.push(PanelRow {
            enabled,
            shortcut: if enabled { keys.next() } else { None },
            detail: if enabled {
                preview(world, npc.id, r, part, lang)
            } else {
                lang.text(
                    "이걸 쓰더라도 딱히 아무 효과도 없을 것 같습니다.",
                    "You don't expect any effect from using this.",
                )
                .into()
            },
            ..PanelRow::new(r.part(part), cells)
        });
    }
    if eligible.is_empty() {
        list.title = denial(world, npc, r.kind, &UseDenial::NoPartHelped)
            .text(lang)
            .to_owned();
        list.rows.push(PanelRow {
            shortcut: Some('q'),
            ..PanelRow::new(r.key | CANCEL, [lang.text("취소", "Cancel")])
        });
    }
}

pub(super) fn choose(game: &mut Session, id: u32, selected: u64) -> Result<()> {
    let world = &game.mission.world;
    let npc = target(world, id).context("that resident is gone")?;
    match &game.panel.pages[2..] {
        [] => {
            let r = resolve(world, id, selected).context("that item is gone")?;
            let preferred = match world.resident_remedy_cost(id, r.item, r.slot) {
                Ok(_) => {
                    let parts = world.resident_remedy_parts(id, r.item, r.slot);
                    r.part(*parts.first().context("no body part to treat")?)
                }
                Err(UseDenial::NoPartHelped) => r.key | CANCEL,
                Err(why) => {
                    let message = denial(world, npc, r.kind, &why);
                    game.cancel();
                    game.observe_message(message);
                    return Ok(());
                }
            };
            game.npc_page(selected, Some(preferred));
            Ok(())
        }
        [item] => {
            let r = resolve(world, id, item.key).context("that item is gone")?;
            let parts = world.resident_remedy_parts(id, r.item, r.slot);
            if selected == r.key | CANCEL && parts.is_empty() {
                game.cancel();
                return Ok(());
            }
            let part = parts
                .into_iter()
                .find(|&part| r.part(part) == selected)
                .context("that body part cannot be treated")?;
            game.begin(
                EXAMINE.id,
                selected,
                Deed::Text {
                    field: "treat".into(),
                    text: r.record(id, part),
                },
            )
        }
        _ => bail!("unknown treatment page"),
    }
}

/// The record carries the actual identifiers. Regenerate the physical row
/// before charging anything, including when replaying without a visible menu.
pub(super) fn apply(game: &mut Session, selected: u64, text: &str) -> Result<Step> {
    let id = text
        .split_once(' ')
        .context("missing patient")?
        .0
        .parse::<u32>()?;
    let world = &mut game.mission.world;
    let npc = target(world, id).context("that resident is out of reach")?;
    let r = resolve(world, id, selected & !CANCEL).context("that remedy is gone")?;
    let part = world
        .resident_remedy_parts(id, r.item, r.slot)
        .into_iter()
        .find(|&part| r.part(part) == selected && r.record(id, part) == text)
        .context("invalid treatment")?;
    let names =
        [Language::Ko, Language::En].map(|lang| control::shown_name(world, id, &npc.name, lang));
    let care = world
        .use_resident_remedy(id, r.item, r.slot, part)?
        .care
        .context("missing treatment result")?;
    game.tell(result(names, care));
    Ok(Step::Then(After::Map))
}

fn result([ko, en]: [String; 2], care: CareReport) -> Message {
    let ko_part = Language::Ko.body_part(care.part);
    let en_part = Language::En.body_part(care.part);
    let mut ko = format!("{ko}의 {ko_part} 부위를 치료했습니다.");
    let mut en = format!("You treat {en}'s {en_part}.");
    if care.gained > 0 {
        let amount = format!(" (+{} HP)", care.gained);
        ko.push_str(&amount);
        en.push_str(&amount);
    }
    let mut tone = Tone::Good;
    for (outcome, success, failure) in [
        (
            care.bleed,
            ("상처를 지혈했습니다.", "You stop the bleeding."),
            ("출혈이 멈추지 않습니다.", "The bleeding goes on."),
        ),
        (
            care.bite,
            ("물린 상처를 씻었습니다.", "You clean the bite."),
            ("물린 상처가 남았습니다.", "The bite is still deep."),
        ),
        (
            care.infection,
            ("감염을 치료했습니다.", "You cure the infection."),
            ("감염이 남았습니다.", "The wound is still infected."),
        ),
        (
            (care.bandage > 0).then_some(true),
            ("붕대를 감았습니다.", "You apply a bandage."),
            ("", ""),
        ),
        (
            (care.disinfect > 0).then_some(true),
            ("상처를 소독했습니다.", "You disinfect the wound."),
            ("", ""),
        ),
    ] {
        let Some(ok) = outcome else { continue };
        let (k, e) = if ok {
            success
        } else {
            tone = Tone::Warn;
            failure
        };
        ko.push_str(&format!(" {k}"));
        en.push_str(&format!(" {e}"));
    }
    Message::new(tone, &ko, &en)
}
