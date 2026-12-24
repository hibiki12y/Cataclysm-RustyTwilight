//! BN `mon_spellcasting_actor::load_internal`: reads `spell_data` (`id`,
//! `min_level`, `hit_self`) and `cooldown` from a `type: "spell"` attack.

use anyhow::{ensure, Result};
use serde::Deserialize;

use super::AttackDeclaration;

/// Parsed settings of a BN `type: "spell"` monster special attack.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MonsterSpell {
    pub(crate) spell_id: String,
    pub(crate) level: u8,
    pub(crate) hit_self: bool,
    pub(crate) cooldown: u32,
}

#[derive(Deserialize)]
struct RawAttack {
    spell_data: RawSpellData,
}

#[derive(Deserialize)]
struct RawSpellData {
    id: String,
    #[serde(default)]
    min_level: i32,
    #[serde(default)]
    hit_self: bool,
}

impl MonsterSpell {
    pub(crate) fn read(attack: &AttackDeclaration) -> Result<Self> {
        let raw: RawAttack = attack.read()?;
        ensure!(!raw.spell_data.id.is_empty(), "empty spell_data.id");
        let level = raw.spell_data.min_level.clamp(0, i32::from(u8::MAX)) as u8;
        Ok(Self {
            spell_id: raw.spell_data.id,
            level,
            hit_self: raw.spell_data.hit_self,
            cooldown: attack.cooldown,
        })
    }
}
