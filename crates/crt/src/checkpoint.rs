//! Rebuild a short mission from its actions. The simulation is the only authority for
//! door changes, pickups, enemy credit, pursuit targets and the combat RNG stream.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use crt_core::{BodyPart, Catalog, Item, Point, Survivor, WeaponWear, ZombieKind};
use serde::{Deserialize, Serialize};

use crate::controls::{gear_for_key, ItemMenu, Mode, Session};
use crate::mission::{Mission, PickupMode};

const FORMAT: &str = "crt-save-v1";
const VERSION: &str = env!("CARGO_PKG_VERSION");
const BEFORE_LIQUIDS: &str = "0.13.0";
const BEFORE_BATTERIES: &str = "0.13.1";
const BEFORE_WEAR: &str = "0.13.2";
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    format: String,
    version: String,
    seed: Option<u64>,
    survival: bool,
    survivor: Option<Survivor>,
    shelter_item: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    water_kit: bool,
    #[serde(default)]
    pickup: PickupMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weapon_wear: Option<WeaponWear>,
    actions: String,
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
        if version != VERSION {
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
            VERSION | BEFORE_LIQUIDS | BEFORE_BATTERIES | BEFORE_WEAR
        ),
        "save requires CRT {}",
        game.version
    );
    ensure!(
        stored == checksum(&serde_json::to_vec(&game)?),
        "save checksum mismatch"
    );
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
        game.weapon_wear.is_some() == (game.survival && game.version == VERSION),
        "invalid saved weapon wear mode"
    );
    ensure!(
        game.menu.power.is_none()
            || (game.survival && matches!(game.version.as_str(), BEFORE_WEAR | VERSION)),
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
                    && (matches!(key, 'f' | '/' | '!' | '=') || gear_for_key(key).is_some()))),
        "invalid saved action"
    );
    Ok(game)
}

pub fn load<'a>(path: &Path, data: &'a Catalog) -> Result<Session<'a>> {
    decode(&read(path)?, data)
}

pub fn decode<'a>(bytes: &[u8], data: &'a Catalog) -> Result<Session<'a>> {
    let saved = parse(bytes)?;
    let mission = crate::load_mission(
        data,
        saved.seed,
        saved.survivor,
        saved.shelter_item.as_deref(),
        saved.pickup,
        saved.water_kit,
        // Do not roll new wear during combat that already happened. Keep the
        // same rule for the generated solution and for subsequent saves.
        saved.weapon_wear.unwrap_or(WeaponWear::Legacy),
    )?;
    ensure!(
        rules(data, &mission, &saved.version)? == saved.rules,
        "save data mismatch. Use the original BN data directory"
    );
    let mut session = Session::new(mission);
    session.replay(&saved.actions)?;
    ensure!(
        session.commands() == saved.actions,
        "inconsistent saved actions"
    );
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
    let game = Checkpoint {
        format: FORMAT.to_owned(),
        version: VERSION.to_owned(),
        seed: session.initial.valley.as_ref().map(|v| v.region.seed()),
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
        weapon_wear: session
            .initial
            .survival
            .then(|| session.initial.world.weapon_wear()),
        actions: session.commands().to_owned(),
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
