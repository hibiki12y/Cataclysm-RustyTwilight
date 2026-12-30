//! Small uses of BN's `iuse.cpp` that ask nothing: toys and bells, clothes
//! that unpack, the solar backpack, packages that come apart and arrows that
//! are set on fire.

use super::{UseDenial, UseReport, Used, World};
use crate::{
    character::{MoraleGain, MoraleSubject},
    crafting::ItemWork,
    world::{UseNote, MOVES_PER_TURN},
};

pub(super) const ARROW: &str = "ARROW_FLAMABLE";
const LIT_ARROW: &str = "arrow_flamming";
const DIE_SIDES: [u8; 7] = [4, 6, 8, 10, 12, 20, 50];
/// The name of BN's item variable, so that an imported die keeps its shape.
const DIE_VAR: &str = "die_num_sides";
const COW_BELL_VOLUME: u8 = 70;
const BELL_VOLUME: u8 = 40;

pub(super) fn is_trinket(action: &str) -> bool {
    matches!(
        action,
        "UNPACK_ITEM"
            | "PACK_ITEM"
            | "SOLARPACK"
            | "SOLARPACK_OFF"
            | "COIN_FLIP"
            | "MAGIC_8_BALL"
            | "RPGDIE"
            | "DOLLCHAT"
            | "BELL"
            | "DISASSEMBLE"
            | ARROW
    )
}

impl<'a> World<'a> {
    fn cable_system(&self) -> Option<bool> {
        let mut systems = self.installed_bionics().filter(|(b, _)| b.remote_j > 0);
        let (first, _) = systems.next()?;
        Some(self.bionic_active(&first.id))
    }

    pub(super) fn trinket_denial(&self, id: u64, action: &str) -> Option<UseDenial> {
        let worn = || self.worn_armor_ids().any(|it| it == id);
        match action {
            "RPGDIE" => self.is_riding().then_some(UseDenial::Mounted),
            "DISASSEMBLE" => {
                if self.is_riding() {
                    return Some(UseDenial::Mounted);
                }
                let ready = self.work_remaining(id, ItemWork::Dismantle).is_some();
                (!ready).then_some(UseDenial::CannotDismantle)
            }
            "DOLLCHAT" => {
                let kind = self.instance(id)?.kind;
                let needed = self.item_definition(kind)?.charges_per_use;
                let level = self.power(id).map_or(0, |(_, level)| level);
                (level < needed).then_some(UseDenial::Empty)
            }
            ARROW if self.oxygen().is_some() => Some(UseDenial::Underwater),
            ARROW => (!self.clone().take_fire(1)).then_some(UseDenial::NoFire),
            "PACK_ITEM" if worn() => Some(UseDenial::StillWorn),
            "SOLARPACK" => {
                if self.cable_system().is_none() {
                    return Some(UseDenial::NoCableSystem);
                }
                if !worn() {
                    return Some(UseDenial::NotWorn);
                }
                let other = self.worn_armor_ids().any(|other| {
                    self.instance(other)
                        .and_then(|it| self.item_definition(it.kind))
                        .is_some_and(|def| def.flags.contains("SOLARPACK_ON"))
                });
                if other {
                    return Some(UseDenial::SecondSolarArray);
                }
                self.renamed_denial(id, action)
            }
            "UNPACK_ITEM" | "PACK_ITEM" | "SOLARPACK_OFF" => self.renamed_denial(id, action),
            _ => None,
        }
    }

    fn renamed_denial(&self, id: u64, action: &str) -> Option<UseDenial> {
        self.rename(id, action)?.err()
    }

    fn rename(&self, id: u64, action: &str) -> Option<Result<Used<'a>, UseDenial>> {
        let kind = self.instance(id)?.kind;
        let rule = crate::catalog::renamed(self.item_id(kind), action)?;
        self.transform(id, &rule, None)
    }

    pub(super) fn use_trinket(&self, id: u64, action: &str) -> Option<Result<Used<'a>, UseDenial>> {
        if let Some(denial) = self.trinket_denial(id, action) {
            return Some(Err(denial));
        }
        let kind = self.instance(id)?.kind;
        let worn = self.worn_armor_ids().any(|it| it == id);
        let mut used = match action {
            "UNPACK_ITEM" | "PACK_ITEM" | "SOLARPACK" | "SOLARPACK_OFF" => {
                match self.rename(id, action)? {
                    Ok(used) => used,
                    denied => return Some(denied),
                }
            }
            _ => Used {
                world: self.clone(),
                report: UseReport {
                    before: kind,
                    after: kind,
                    moves: 0,
                    care: None,
                },
            },
        };
        let next = &mut used.world;
        next.clear_action_feedback();
        let note = match action {
            "UNPACK_ITEM" => UseNote::Unpacked(kind),
            "PACK_ITEM" => UseNote::Packed(kind),
            "SOLARPACK" => {
                if next.cable_system() == Some(false) {
                    next.note_use(UseNote::CableIsOff);
                }
                UseNote::SolarUnfolded
            }
            "SOLARPACK_OFF" if worn => UseNote::SolarUnplugged,
            "SOLARPACK_OFF" => UseNote::SolarFolded,
            "COIN_FLIP" => UseNote::Coin {
                item: kind,
                heads: next.toss(2) == 0,
            },
            "MAGIC_8_BALL" => UseNote::Answer {
                item: kind,
                answer: next.toss(20) as u8,
            },
            "RPGDIE" => {
                let sides = next.die_sides(id);
                UseNote::Die {
                    item: kind,
                    sides,
                    roll: next.toss(sides.into()) as u8 + 1,
                }
            }
            "DOLLCHAT" => next.talk(id)?,
            "BELL" => next.ring(id)?,
            ARROW => {
                next.take_fire(1);
                if next.weapon_instance() == Some(id) {
                    next.items.equip_weapon(None);
                }
                next.items.consume_one(id);
                next.hand_over(LIT_ARROW);
                used.report.moves = MOVES_PER_TURN;
                UseNote::ArrowLit
            }
            // [`ItemWork::Dismantle`] does the work.
            _ => return None,
        };
        next.note_use(note);
        Some(Ok(used))
    }

    /// A number below `n`.
    fn toss(&mut self, n: u32) -> u32 {
        let roll = self
            .needs
            .as_mut()
            .map(|needs| needs.rolls().below(n.into()));
        roll.map_or(0, |roll| roll as u32)
    }

    /// The first roll settles how many sides the die has.
    fn die_sides(&mut self, id: u64) -> u8 {
        let known = self
            .item_state(id)
            .and_then(|state| state.vars.get(DIE_VAR)?.parse::<f64>().ok())
            .map(|sides| sides as u8)
            .filter(|&sides| sides > 0);
        if let Some(sides) = known {
            return sides;
        }
        let sides = DIE_SIDES[self.toss(DIE_SIDES.len() as u32) as usize];
        // Without item state the die takes another shape at each roll.
        let _ = self.update_item_state(id, |state| {
            state.vars.insert(DIE_VAR.to_owned(), sides.to_string());
        });
        sides
    }

    fn talk(&mut self, id: u64) -> Option<UseNote> {
        let item = self.instance(id)?.kind;
        let needed = self.item_definition(item)?.charges_per_use;
        let speaker = self.item_id(item).to_owned();
        let lines = self.map.catalog().speech_for(&speaker).len();
        let line = self.toss(u32::try_from(lines).ok().filter(|&n| n > 0)?);
        let volume = self.map.catalog().speech_for(&speaker)[line as usize].1;
        if needed > 0 {
            let holder = self.power(id)?.0;
            self.drain(holder, needed);
        }
        // A world without senses has nobody who listens.
        let _ = self.emit_sound(self.player, volume);
        Some(UseNote::Speech {
            item,
            line: line as u16,
        })
    }

    fn ring(&mut self, id: u64) -> Option<UseNote> {
        let kind = self.instance(id)?.kind;
        let cow = self.item_id(kind) == "cow_bell";
        let volume = if cow { COW_BELL_VOLUME } else { BELL_VOLUME };
        let _ = self.emit_sound(self.player, volume);
        if cow && !self.is_deaf() {
            let factor = 1 + self
                .mutations
                .as_ref()
                .map_or(0, |m| m.category_level(self.map.catalog(), "CATTLE"))
                / 8;
            if self.toss(1 + factor) < factor {
                // A game without morale has nothing to gain.
                let _ = self.add_morale(&MoraleGain {
                    kind: "morale_music",
                    subject: MoraleSubject::None,
                    bonus: 1,
                    max: 15 * factor.min(10) as i32,
                    lasts: 60 * 60,
                    fades: 30 * 60,
                    capped: false,
                });
            }
        }
        Some(UseNote::Bell { cow })
    }

    /// What a doll said, in English.
    pub fn speech_line(&self, note: UseNote) -> Option<&str> {
        let UseNote::Speech { item, line } = note else {
            return None;
        };
        let lines = self.map.catalog().speech_for(self.item_id(item));
        lines.get(usize::from(line)).map(|(text, _)| text.as_str())
    }
}
