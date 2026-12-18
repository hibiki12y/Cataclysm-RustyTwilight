//! Rebuild a mission or encounter from its actions. The simulation is the only authority for
//! door changes, pickups, enemy credit, pursuit targets and the combat RNG stream.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use crt_core::{
    BodyPart, Catalog, Item, MapLibrary, Outcome, Point, Survivor, WeaponWear, ZombieKind,
};
use serde::{Deserialize, Serialize};

use crate::controls::{gear_for_key, ItemMenu, Mode, Session};
use crate::mission::{Mission, PickupMode, ShelterKit};

const FORMAT: &str = "crt-save-v1";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const BEFORE_LIQUIDS: &str = "0.13.0";
const BEFORE_BATTERIES: &str = "0.13.1";
const BEFORE_WEAR: &str = "0.13.2";
const BEFORE_HAND_ARMOR: &str = "0.13.3";
const BEFORE_ENCOUNTERS: &str = "0.13.4";

fn supports_hand_armor(version: &str) -> bool {
    matches!(version, BEFORE_ENCOUNTERS | VERSION)
}

// Encounters have no deadline. Bound the full checkpoint, including the action history.
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Checkpoint {
    format: String,
    version: String,
    seed: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) encounter: Option<String>,
    survival: bool,
    survivor: Option<Survivor>,
    shelter_item: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    water_kit: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    armor_kit: bool,
    #[serde(default)]
    pickup: PickupMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weapon_wear: Option<WeaponWear>,
    actions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    legacy_pickup: Option<u64>,
    #[serde(default)]
    menu: ItemMenu,
    mode: Mode,
    guide: bool,
    rules: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileContents {
    game: Checkpoint,
    checksum: u64,
}

// FNV-1a over a stable byte representation detects accidental corruption across platforms.
// This is a local save format, with no authenticity or anti-cheat guarantee.
fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Include every potential door replacement, the generated tiles and the initial ground supplies.
fn rules(data: &Catalog, initial: &Mission, version: &str) -> Result<u64> {
    let map = initial.world.map();
    let mut bytes = serde_json::to_vec(&(
        data.terrains().collect::<Vec<_>>(),
        data.furnishings().collect::<Vec<_>>(),
        data.battery_capacity(),
        data.bandage(),
        data.stamina_rules(),
        Item::WEAPONS.map(|item| (data.item_id(item), data.weapon_stats(item))),
        Item::ARMORS.map(|item| (data.item_id(item), data.armor_stats(item))),
        BodyPart::ALL.map(BodyPart::id),
        data.hit_weights(),
        ZombieKind::ALL.map(|kind| (kind.id(), data.zombie_stats(kind))),
        map.width(),
        map.height(),
        initial.limit,
    ))?;
    for y in 0..map.height() {
        for x in 0..map.width() {
            let point = Point { x, y };
            let cell = map.at(point).expect("in-bounds square");
            serde_json::to_writer(
                &mut bytes,
                &(&cell.terrain.id, cell.furniture.map(|f| &f.id)),
            )?;
        }
    }
    // Placement order assigns the physical ids. Persist the resolved rules
    // and BN names, never a transient index into a particular catalog.
    for it in initial.world.instances() {
        let pos = it.position.map(|p| (p.x, p.y));
        let id = data.item_id(it.kind);
        // Verify the fields that were serialized when the checkpoint was written.
        let mut legacy;
        let mut definition = data.item_definition(id);
        if matches!(version, BEFORE_LIQUIDS | BEFORE_BATTERIES | BEFORE_WEAR) {
            legacy = definition.cloned();
            if let Some(def) = &mut legacy {
                def.durability = None;
                if matches!(version, BEFORE_LIQUIDS | BEFORE_BATTERIES) {
                    def.battery = None;
                }
                if version == BEFORE_LIQUIDS {
                    def.container = None;
                    def.liquid = false;
                }
            }
            definition = legacy.as_ref();
        }
        serde_json::to_writer(
            &mut bytes,
            &(
                it.id,
                pos,
                id,
                it.count,
                definition,
                data.weapon_stats(it.kind),
            ),
        )?;
        if supports_hand_armor(version) {
            serde_json::to_writer(&mut bytes, &data.armor_stats(it.kind))?;
        }
        if let Some(stack) = initial.world.contents(it.id) {
            let liquid = data.item_id(stack.kind);
            serde_json::to_writer(
                &mut bytes,
                &(
                    it.id,
                    stack.id,
                    liquid,
                    stack.charges,
                    data.item_definition(liquid),
                ),
            )?;
        }
    }
    if let Some(encounter) = &initial.encounter {
        let start = initial.world.player();
        serde_json::to_writer(
            &mut bytes,
            &(
                &encounter.id,
                start.x,
                start.y,
                initial.world.unplaced_monsters(),
            ),
        )?;
        for actor in initial.world.monsters() {
            let pos = actor.position;
            serde_json::to_writer(&mut bytes, &(pos.x, pos.y, actor.definition))?;
            for &(item, count) in actor.death_loot() {
                let id = data.item_id(item);
                serde_json::to_writer(
                    &mut bytes,
                    &(
                        id,
                        count,
                        data.item_definition(id),
                        data.weapon_stats(item),
                        data.armor_stats(item),
                    ),
                )?;
            }
        }
    }
    Ok(checksum(&bytes))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular save file"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "save file too large");
    Ok(bytes)
}

fn parse(bytes: &[u8]) -> Result<Checkpoint> {
    let FileContents {
        game,
        checksum: stored,
    } = serde_json::from_slice(bytes).context("invalid CRT save file")?;
    ensure!(game.format == FORMAT, "unsupported save format");
    ensure!(
        matches!(
            game.version.as_str(),
            VERSION
                | BEFORE_LIQUIDS
                | BEFORE_BATTERIES
                | BEFORE_WEAR
                | BEFORE_HAND_ARMOR
                | BEFORE_ENCOUNTERS
        ),
        "save requires CRT {}",
        game.version
    );
    ensure!(
        stored == checksum(&serde_json::to_vec(&game)?),
        "save checksum mismatch"
    );
    if let Some(id) = &game.encounter {
        ensure!(
            game.version == VERSION
                && game.survival
                && game.seed.is_some()
                && !id.is_empty()
                && !id.chars().any(char::is_control)
                && !game.guide
                && game.mode != Mode::Overmap
                && game.shelter_item.is_none()
                && !game.armor_kit
                && !game.water_kit
                && game.legacy_pickup.is_none(),
            "invalid encounter save"
        );
    }
    if game.seed.is_none() {
        ensure!(
            !game.survival && !game.guide && game.mode != Mode::Overmap,
            "invalid relay save"
        );
    }
    ensure!(
        game.survival == game.survivor.is_some(),
        "invalid saved survivor"
    );
    ensure!(
        game.survival || game.shelter_item.is_none(),
        "invalid saved shelter item"
    );
    ensure!(
        !game.water_kit
            || (game.survival && game.shelter_item.is_none() && game.version != BEFORE_LIQUIDS),
        "invalid saved water kit"
    );
    ensure!(
        !game.armor_kit
            || (game.survival
                && !game.water_kit
                && game.shelter_item.is_none()
                && supports_hand_armor(&game.version)),
        "invalid saved armor kit"
    );
    ensure!(
        game.weapon_wear.is_some()
            == (game.survival
                && matches!(
                    game.version.as_str(),
                    BEFORE_HAND_ARMOR | BEFORE_ENCOUNTERS | VERSION
                )),
        "invalid saved weapon wear mode"
    );
    ensure!(
        game.menu.power.is_none()
            || (game.survival
                && matches!(
                    game.version.as_str(),
                    BEFORE_WEAR | BEFORE_HAND_ARMOR | BEFORE_ENCOUNTERS | VERSION
                )),
        "invalid saved battery selection"
    );
    ensure!(
        game.survival || game.mode != Mode::Reach,
        "invalid reach mode"
    );
    ensure!(
        game.survival || game.pickup != PickupMode::Dangerous,
        "invalid pickup mode"
    );
    ensure!(game.menu.valid(game.mode), "invalid saved item menu");
    // In particular, reject restart commands before replaying any untrusted input.
    ensure!(
        game.actions
            .chars()
            .all(|key| "0123456789wasdhjklyubnoc.,;*".contains(key)
                || (game.survival
                    && (matches!(key, 'f' | '/' | '!' | '=')
                        || gear_for_key(key).is_some()
                        || (supports_hand_armor(&game.version) && matches!(key, '[' | ']'))))),
        "invalid saved action"
    );
    Ok(game)
}

/// Decide which data to load from the verified file. A valley save may use
/// a partial catalog without any mapgen groups.
pub fn load(path: &Path) -> Result<Checkpoint> {
    parse(&read(path)?)
}

/// When storage was full, neither gloves nor a shield could be picked up.
/// Trying on the shield can now also fail because the weapon needs both hands.
fn was_unwearable(session: &Session, id: u64) -> bool {
    let world = &session.mission.world;
    world.shield_instance().is_none()
        && world.gloves_instance().is_none()
        && matches!(
            world.pickup_preview(id),
            Outcome::Worn(Item::Dynamic(_)) | Outcome::HandsBusy
        )
}

/// Old manual sessions could end with a failed attempt to pick up gloves or
/// a shield without room in the jacket. Only the last failed command survives
/// in the log. Retain its feedback separately until the next action so a
/// second reload cannot turn it into a successful pickup or revive an old hit.
fn replay_actions(session: &mut Session, saved: &Checkpoint) -> Result<()> {
    let actions = saved.actions.as_str();
    let pickup = actions.rsplit_once(',').and_then(|(before, tail)| {
        let id = tail.strip_suffix('.')?.parse::<u64>().ok()?;
        Some((before, id))
    });
    let mut failed = saved.legacy_pickup;
    let mut expected = actions;
    let mut start = 0;
    if let Some((before, id)) = pickup.filter(|_| {
        !supports_hand_armor(&saved.version)
            && saved.pickup != PickupMode::Automatic
            && saved.survival
    }) {
        session.replay(before)?;
        start = before.len();
        if was_unwearable(session, id) {
            failed = Some(id);
            expected = before;
        }
    }
    session.replay(&expected[start..])?;
    ensure!(session.commands() == expected, "inconsistent saved actions");
    if let Some(id) = failed {
        ensure!(
            (saved.legacy_pickup.is_none() || supports_hand_armor(&saved.version))
                && !saved.armor_kit
                && !session.mission.phase.finished()
                && was_unwearable(session, id),
            "invalid legacy pickup"
        );
        session.mission.world.clear_action_feedback();
        session.mission.last = Some((Outcome::NoStorage, 0));
        session.legacy_pickup = Some(id);
    }
    Ok(())
}

#[cfg(test)]
pub fn decode<'a>(bytes: &[u8], data: &'a Catalog) -> Result<Session<'a>> {
    restore(parse(bytes)?, data, None)
}

pub fn restore<'a>(
    saved: Checkpoint,
    data: &'a Catalog,
    maps: Option<&MapLibrary>,
) -> Result<Session<'a>> {
    let mission = if let Some(id) = &saved.encounter {
        Mission::build_encounter(
            data,
            maps.context("missing encounter maps")?,
            id,
            saved.seed.context("missing encounter seed")?,
            saved.survivor.context("missing encounter survivor")?,
            saved.pickup,
            saved.weapon_wear.context("missing encounter wear mode")?,
        )?
    } else {
        crate::load_mission(
            data,
            saved.seed,
            saved.survivor,
            saved.shelter_item.as_deref(),
            saved.pickup,
            if saved.water_kit {
                ShelterKit::Water
            } else if saved.armor_kit {
                ShelterKit::Armor
            } else {
                ShelterKit::Standard
            },
            // Do not roll new wear during combat that already happened. Keep the
            // same rule for the generated solution and for subsequent saves.
            saved.weapon_wear.unwrap_or(WeaponWear::Legacy),
        )?
    };
    ensure!(
        rules(data, &mission, &saved.version)? == saved.rules,
        "save data mismatch. Use the original BN data directory"
    );
    let mut session = Session::new(mission);
    replay_actions(&mut session, &saved)?;
    ensure!(
        saved.mode != Mode::Reach || !session.mission.phase.finished(),
        "cannot aim after the mission has ended"
    );
    ensure!(
        saved.menu.power.is_none() || session.battery_controls_enabled(),
        "cannot change battery charge after the mission has ended"
    );
    ensure!(
        saved.menu.valid_source(&session.mission.world, saved.mode),
        "invalid saved item selection"
    );
    session.mode = saved.mode;
    session.menu = saved.menu;
    session.guide = saved.guide;
    Ok(session)
}

pub fn encode(data: &Catalog, session: &Session) -> Result<Vec<u8>> {
    // Reject an oversized history before copying it into the checkpoint and checksum buffer.
    ensure!(
        session.commands().len() as u64 <= MAX_BYTES,
        "save file too large"
    );
    let game = Checkpoint {
        format: FORMAT.to_owned(),
        version: VERSION.to_owned(),
        seed: session.initial.seed(),
        encounter: session.initial.encounter.as_ref().map(|e| e.id.clone()),
        survival: session.initial.survival,
        survivor: session.initial.world.survivor(),
        shelter_item: session
            .initial
            .valley
            .as_ref()
            .and_then(|v| v.shelter_item)
            .map(|item| data.item_id(item).to_owned()),
        pickup: PickupMode::of(&session.initial.world),
        water_kit: session.initial.has_water_kit(),
        armor_kit: session.initial.has_armor_kit(),
        weapon_wear: session
            .initial
            .survival
            .then(|| session.initial.world.weapon_wear()),
        actions: session.commands().to_owned(),
        legacy_pickup: session.legacy_pickup,
        menu: session.menu.clone(),
        mode: session.mode,
        guide: session.guide,
        rules: rules(data, &session.initial, VERSION)?,
    };
    let contents = FileContents {
        checksum: checksum(&serde_json::to_vec(&game)?),
        game,
    };
    let bytes = serde_json::to_vec_pretty(&contents)?;
    ensure!(bytes.len() as u64 <= MAX_BYTES, "save file too large");
    Ok(bytes)
}

pub struct Slot<'a> {
    pub path: &'a Path,
    pub data_dir: &'a Path,
    pub data: &'a Catalog,
}

impl Slot<'_> {
    /// Probe an explicit autosave destination before starting an interactive mission.
    pub fn check(&self) -> Result<()> {
        let (tmp, file) = self.prepare()?;
        drop(file);
        fs::remove_file(tmp)?;
        Ok(())
    }

    fn prepare(&self) -> Result<(PathBuf, File)> {
        let path = self.path;
        if Catalog::is_data_file(path) {
            // The catalog scans nested directories too.
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            ensure!(
                !parent
                    .canonicalize()?
                    .starts_with(self.data_dir.canonicalize()?),
                "choose a save path outside the BN data directory"
            );
        }
        match fs::symlink_metadata(path) {
            Ok(_) => {
                parse(&read(path)?)
                    .context("refusing to overwrite an unrelated or invalid save file")?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut name = path
            .file_name()
            .context("missing save file name")?
            .to_owned();
        name.push(format!(".{}.tmp", std::process::id()));
        let tmp = path.with_file_name(name);
        let file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        Ok((tmp, file))
    }

    /// Write a sibling file first so a failed write cannot truncate the previous checkpoint.
    pub fn save(&self, session: &Session) -> Result<()> {
        let bytes = encode(self.data, session)?;
        let (tmp, mut file) = self.prepare()?;
        let result = (|| -> io::Result<()> {
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        Ok(result?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kill the prisoner, collect the loot and wait past the former 64 KiB limit.
    /// Replaying the checkpoint must preserve the elapsed time, actors and physical ids.
    #[test]
    fn long_encounter_history_survives_a_round_trip() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let (data, maps) = Catalog::load_with_maps(&root).unwrap();
        let mission = Mission::build_encounter(
            &data,
            &maps,
            "prison_1_b_9_hidden",
            42,
            Survivor::new(&data),
            PickupMode::Automatic,
            WeaponWear::Normal,
        )
        .unwrap();
        let mut session = Session::new(mission);
        session.replay("ssss").unwrap();
        session.replay(&".".repeat(65_536)).unwrap();
        assert!(session.commands().len() > 64 * 1024);

        let bytes = encode(&data, &session).unwrap();
        let restored = restore(parse(&bytes).unwrap(), &data, Some(&maps)).unwrap();
        assert_eq!(
            crate::report(&restored.mission),
            crate::report(&session.mission)
        );
        assert_eq!(restored.commands(), session.commands());
    }
}
