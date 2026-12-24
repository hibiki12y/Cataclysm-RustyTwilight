//! Camera photography (`iuse::camera`). Photos store their subject, quality,
//! position, and timestamp in the camera's own `NativeItemState::vars` under
//! BN's `CAMERA_EXTENDED_PHOTOS` key, so they follow the physical item and
//! survive save/restore with no changes to `WorldSnapshot`.

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{UseDenial, UseReport, Used};
use crate::{
    random::Random,
    world::{gates, MonsterCondition, World},
    Point,
};

/// BN item var holding the JSON array of saved photos.
const PHOTOS_VAR: &str = "CAMERA_EXTENDED_PHOTOS";
/// BN shutter time cost in moves (`p->moves -= 50`).
const SHUTTER_MOVES: u32 = 50;
/// BN shutter sound volume (`se.volume = 50`).
const SHUTTER_VOLUME: u8 = 50;
/// Salt for the dedicated camera RNG stream.
const CAMERA_SALT: u64 = 0x6361_6d65_7261_3031;

/// One photograph stored on a camera item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhotoRecord {
    /// Subject label: monster id(s), `"self"`, or terrain id.
    pub subject: String,
    /// BN photo quality from `0` (worst) to `5` (best).
    pub quality: u8,
    /// World moves when the photo was taken.
    pub at: u64,
    /// Map square photographed (after focus clamping).
    pub position: Point,
    /// Whether the shutter focused off the intended square or subject.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incorrect_focus: bool,
    /// Species ids captured in the frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub monsters: Vec<String>,
}

/// BN `iuse::camera` quality calculation.
pub(super) fn compute_quality(
    dist: u16,
    pro: bool,
    blind: bool,
    incorrect_focus: bool,
    rolls: &mut Random,
) -> u8 {
    let dist = i32::from(dist);
    let penalty = (dist + rolls.below(dist as u64 + 1) as i32) * 2;
    let bonus = if pro { 5 + rolls.below(6) as i32 } else { 0 };
    let mut quality = (20 - penalty + bonus).clamp(0, 5) as u8;
    if blind {
        quality /= 2;
    }
    if incorrect_focus {
        quality = quality.saturating_sub(1);
    }
    quality
}

impl<'a> World<'a> {
    fn camera_charge(&self, id: u64) -> u32 {
        if let Some((_, c)) = self.power(id) {
            return c;
        }
        if let Some(c) = self.tool_charges(id) {
            return c;
        }
        self.items
            .ammo
            .installed
            .get(&id)
            .and_then(|ins| ins.batch.stored_charges)
            .unwrap_or(0)
    }

    fn drain_camera_charge(&mut self, id: u64, cost: u32) -> bool {
        // The charge can be in a carried cell, which `power` names.
        if self
            .power(id)
            .is_some_and(|(holder, _)| self.drain(holder, cost))
        {
            return true;
        }
        if let Some(ins) = self.items.ammo.installed.get_mut(&id) {
            if let Some(stored) = ins.batch.stored_charges.as_mut() {
                if *stored >= cost {
                    *stored -= cost;
                    return true;
                }
            }
        }
        false
    }

    fn is_camera(&self, id: u64) -> bool {
        self.instance(id)
            .and_then(|it| self.uses_of(it.kind))
            .is_some_and(|uses| uses.values().any(|a| a.action == "CAMERA"))
    }

    /// Read all photographs stored on camera `id`.
    pub fn camera_photos(&self, id: u64) -> Vec<PhotoRecord> {
        let Some(raw) = self
            .items
            .native
            .get(id)
            .and_then(|st| st.vars.get(PHOTOS_VAR))
        else {
            return Vec::new();
        };
        serde_json::from_str(raw).unwrap_or_default()
    }

    /// Remove all photographs from camera `id`.
    pub fn wipe_camera_photos(&mut self, id: u64) -> Result<()> {
        ensure!(
            self.in_wave(gates::MISC_INSTRUMENTS_CAMERA),
            "camera rules are not active"
        );
        ensure!(self.is_camera(id), "item is not a camera");
        if self
            .item_state(id)
            .is_some_and(|st| st.vars.contains_key(PHOTOS_VAR))
        {
            self.update_item_state(id, |state| {
                state.vars.remove(PHOTOS_VAR);
            })?;
        }
        Ok(())
    }

    /// Take a photograph of `target` with camera `id`, recording subject and
    /// quality on the camera item itself. Mutates a clone and commits only on
    /// success so battery, noise, blinds, and time stay untouched on error.
    pub fn take_photo(&mut self, id: u64, target: Point) -> Result<PhotoRecord> {
        ensure!(
            self.in_wave(gates::MISC_INSTRUMENTS_CAMERA),
            "camera rules are not active"
        );
        ensure!(self.hp > 0, "only the living take photos");
        ensure!(self.map.at(target).is_some(), "target is outside the map");
        let item = self.instance(id).context("no such item")?;
        ensure!(item.position.is_none(), "pick the camera up first");
        ensure!(self.is_camera(id), "item is not a camera");
        let def = self.item_definition(item.kind).context("missing camera")?;
        let cost = def.charges_per_use;
        ensure!(self.camera_charge(id) >= cost, "not enough battery charge");
        let pro = def.flags.contains("CAMERA_PRO");

        let mut next = self.clone();
        // Follow sight line from player to target; stop at last visible square.
        let origin = next.player;
        let mut focus = origin;
        let mut incorrect_focus = false;
        let mut hit_monster: Option<usize> = None;
        let mut path: Vec<Point> = origin.line_to(target).collect();
        if path.is_empty() {
            path.push(origin);
        }
        for (idx, p) in path.iter().copied().enumerate() {
            if p != origin && !next.sees(origin, p) {
                incorrect_focus = true;
                break;
            }
            focus = p;
            if let Some(mon_idx) = next
                .zombies
                .iter()
                .position(|m| m.hp > 0 && m.position == p)
            {
                let small = next.zombies[mon_idx]
                    .definition
                    .is_some_and(|d| d.combat.size_penalty >= 30);
                let in_bounds = p.x.abs_diff(target.x).max(p.y.abs_diff(target.y)) <= 2;
                if p != target && small {
                    continue;
                }
                if !in_bounds {
                    incorrect_focus = true;
                    hit_monster = Some(mon_idx);
                    break;
                }
                if p == target {
                    hit_monster = Some(mon_idx);
                    break;
                }
            }
            if idx + 1 == path.len() {
                focus = p;
            }
        }

        let dist = origin.x.abs_diff(focus.x).max(origin.y.abs_diff(focus.y));
        let blind = next.bile_blinded() || next.eyes_fail();
        let existing_len = next.camera_photos(id).len() as u64;
        let mut rolls = Random(
            next.elapsed_moves
                ^ (id.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                ^ existing_len
                ^ CAMERA_SALT,
        );
        let quality = compute_quality(dist, pro, blind, incorrect_focus, &mut rolls);

        let mut monsters = Vec::new();
        let subject = if let Some(mi) = hit_monster {
            let kind = next.zombies[mi].kind.id().to_owned();
            monsters.push(kind.clone());
            // BN flash-blinds nearby seeing monsters on non-selfie shots.
            if dist < 4
                && rolls.below(u64::from(dist) + 2) == 0
                && next.zombies[mi]
                    .definition
                    .is_some_and(|d| d.flags.contains("SEES"))
            {
                let slot = next.zombies[mi].spawn_index;
                let secs = 5 + rolls.below(6) as u32;
                let _ = next.afflict_monster(slot, MonsterCondition::Blind, secs, 0);
            }
            kind
        } else if focus == origin {
            "self".to_owned()
        } else {
            next.map
                .at(focus)
                .map(|c| c.terrain.id.clone())
                .unwrap_or_else(|| "unknown".to_owned())
        };

        if cost > 0 {
            ensure!(
                next.drain_camera_charge(id, cost),
                "not enough battery charge"
            );
        }

        let record = PhotoRecord {
            subject,
            quality,
            at: next.elapsed_moves,
            position: focus,
            incorrect_focus,
            monsters,
        };
        let mut photos = next.camera_photos(id);
        photos.push(record.clone());
        let encoded = serde_json::to_string(&photos).context("encode camera photos")?;
        next.update_item_state(id, |state| {
            state.vars.insert(PHOTOS_VAR.to_owned(), encoded);
        })?;

        next.noise(origin, SHUTTER_VOLUME, next.elapsed_moves);
        let cost_moves = next.elapsed_cost(SHUTTER_MOVES);
        next.work(cost_moves)?;
        *self = next;
        Ok(record)
    }

    /// `uses.rs` entry for `CAMERA`: snaps the nearest visible monster, or a
    /// selfie if none is visible.
    pub(super) fn use_camera(&self, id: u64) -> Option<Result<Used<'a>, UseDenial>> {
        if !self.in_wave(gates::MISC_INSTRUMENTS_CAMERA) {
            return None;
        }
        let kind = self.instance(id)?.kind;
        let def = self.item_definition(kind)?;
        let cost = def.charges_per_use;
        if self.camera_charge(id) < cost {
            return Some(Err(UseDenial::NeedsCharges(cost)));
        }
        let target = self
            .zombies
            .iter()
            .filter(|m| m.hp > 0 && self.sees(self.player, m.position))
            .min_by_key(|m| {
                let d = self
                    .player
                    .x
                    .abs_diff(m.position.x)
                    .max(self.player.y.abs_diff(m.position.y));
                (d, m.spawn_index)
            })
            .map_or(self.player, |m| m.position);
        let mut next = self.clone();
        // `take_photo` advances time itself, so return `moves: 0`.
        if next.take_photo(id, target).is_err() {
            return Some(Err(UseDenial::KeepsState));
        }
        Some(Ok(Used {
            world: next,
            report: UseReport {
                before: kind,
                after: kind,
                moves: 0,
                care: None,
            },
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data as catalog, Calendar, Cell, Map, Survivor, Wave};

    fn world(wave: bool) -> World<'static> {
        let data = catalog();
        let floor = Cell {
            terrain: data.terrain("t_floor").unwrap(),
            furniture: None,
        };
        let mut w = World::new(
            Map::from_cells(data, 15, 15, vec![floor; 225]),
            Point { x: 7, y: 7 },
        )
        .unwrap();
        if wave {
            w.enable_wave(Wave::CURRENT).unwrap();
        }
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_senses(Calendar::default()).unwrap();
        w
    }

    fn give(w: &mut World<'_>, id: &str) -> u64 {
        let kind = w.map.catalog().item_kind(id).unwrap();
        w.give_starting_item(kind).unwrap()
    }

    fn give_camera(w: &mut World<'_>, id: &str, charges: u32) -> u64 {
        let cam = give(w, id);
        if id == "camera_pro" {
            w.set_initial_charge(cam, charges).unwrap();
        } else {
            let cell = give(w, "light_battery_cell");
            w.set_initial_charge(cell, charges).unwrap();
            w.install_cell(cam, cell);
        }
        cam
    }

    /// Before `MISC_INSTRUMENTS_CAMERA`, `CAMERA` is not offered and
    /// `take_photo` refuses cleanly.
    #[test]
    fn camera_waits_for_its_wave() {
        let mut w = world(false);
        let cam = give_camera(&mut w, "camera_pro", 50);
        assert!(w.item_uses().iter().all(|u| u.action.action != "CAMERA"));
        assert!(w.take_photo(cam, Point { x: 7, y: 7 }).is_err());
    }

    /// Taking a photo records subject, quality (0..=5), and timestamp on the
    /// camera item, spends 5 battery charges, and survives snapshot restore.
    #[test]
    fn photo_records_subject_quality_and_persists_across_snapshot() {
        let fresh = world(true);
        let mut w = fresh.clone();
        let cam = give_camera(&mut w, "camera_pro", 50);
        let target = Point { x: 9, y: 7 };
        w.spawn_monster(target, "mon_zombie").unwrap();
        let photo = w.take_photo(cam, target).unwrap();
        assert_eq!(photo.subject, "mon_zombie");
        assert_eq!(photo.monsters, vec!["mon_zombie".to_owned()]);
        assert!(photo.quality <= 5);
        assert_eq!(w.camera_photos(cam), vec![photo]);
        assert_eq!(w.camera_charge(cam), 45);
        assert!(w.sound_at(w.player) >= SHUTTER_VOLUME.saturating_sub(1));

        let mut restored = fresh;
        restored.spawn_monster(target, "mon_zombie").unwrap();
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.camera_photos(cam), w.camera_photos(cam));
    }

    /// Pro camera bonus raises quality over a standard camera, and wiping
    /// clears the camera's photo list cleanly.
    #[test]
    fn pro_quality_bonus_and_wipe_storage() {
        let mut r1 = Random(123);
        let mut r2 = Random(123);
        let std_q = compute_quality(6, false, false, false, &mut r1);
        let pro_q = compute_quality(6, true, false, false, &mut r2);
        assert!(pro_q >= std_q);

        let mut w = world(true);
        let cam = give_camera(&mut w, "camera", 20);
        let photo = w.take_photo(cam, w.player).unwrap();
        assert_eq!(photo.subject, "self");
        assert_eq!(photo.quality, 5);
        assert_eq!(w.camera_photos(cam).len(), 1);
        w.wipe_camera_photos(cam).unwrap();
        assert!(w.camera_photos(cam).is_empty());
    }

    /// Using a camera through `use_item` works when charged and refuses when
    /// battery is below `charges_per_use` (5).
    #[test]
    fn camera_use_item_checks_charge() {
        let mut w = world(true);
        let cam = give_camera(&mut w, "camera_pro", 3);
        let slot = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == cam && u.action.action == "CAMERA")
            .expect("camera offered")
            .slot;
        assert!(w.use_item(cam, slot).is_err());
        assert!(w.camera_photos(cam).is_empty());

        let mut w = world(true);
        let cam = give_camera(&mut w, "camera_pro", 20);
        let slot = w
            .item_uses()
            .into_iter()
            .find(|u| u.item == cam && u.action.action == "CAMERA")
            .expect("camera offered")
            .slot;
        w.use_item(cam, slot).unwrap();
        assert_eq!(w.camera_photos(cam).len(), 1);
    }

    /// Taking a photo with 1 of 2 stacked cameras isolates it via
    /// `update_item_state`: the second camera stays untagged and both restore
    /// cleanly from a snapshot.
    #[test]
    fn stacked_cameras_isolate_state_on_photo() {
        let fresh = world(true);
        let mut w = fresh.clone();
        let kind = w.map.catalog().item_kind("camera_pro").unwrap();
        let cam1 = w.give_starting_item(kind).unwrap();
        let cam2 = w.give_starting_item(kind).unwrap();
        w.set_initial_charge(cam1, 50).unwrap();
        w.set_initial_charge(cam2, 50).unwrap();
        let photo = w.take_photo(cam1, w.player).unwrap();
        assert_eq!(w.camera_photos(cam1), vec![photo]);
        assert!(w.camera_photos(cam2).is_empty());

        let mut restored = fresh;
        let snap = w.snapshot().unwrap();
        restored
            .restore_snapshot(&snap, |_| unreachable!())
            .unwrap();
        assert_eq!(restored.camera_photos(cam1), w.camera_photos(cam1));
        assert!(restored.camera_photos(cam2).is_empty());
    }

    /// Exceeding `NativeItemState::MAX_BYTES` in `CAMERA_EXTENDED_PHOTOS`
    /// fails atomically without draining battery, emitting noise, or advancing
    /// `elapsed_moves`.
    #[test]
    fn full_photo_storage_rolls_back_atomically() {
        let mut w = world(true);
        let cam = give_camera(&mut w, "camera_pro", 50);
        // Fill just under MAX_BYTES so the next PhotoRecord overflows it.
        let pad = "x".repeat(crate::character::NativeItemState::MAX_BYTES - 120);
        let full = serde_json::to_string(&vec![PhotoRecord {
            subject: pad,
            quality: 5,
            at: 0,
            position: w.player,
            incorrect_focus: false,
            monsters: Vec::new(),
        }])
        .unwrap();
        w.update_item_state(cam, |state| {
            state.vars.insert(PHOTOS_VAR.to_owned(), full);
        })
        .unwrap();
        let before_charge = w.camera_charge(cam);
        let before_moves = w.elapsed_moves;
        assert!(w.take_photo(cam, w.player).is_err());
        assert_eq!(w.camera_charge(cam), before_charge);
        assert_eq!(w.elapsed_moves, before_moves);
        assert_eq!(w.sound_at(w.player), 0);
    }
}
