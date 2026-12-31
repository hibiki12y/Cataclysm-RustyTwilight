//! Boss and breather death callbacks (`C03:bosses`, `src/mondeath.cpp`):
//! `JACKSON`, `DARKMAN`, `KILL_BREATHERS`, `JABBERWOCK`, `GAMEOVER`, `AMIGARA`.

use super::{KillCredit, Monster, World};
use crate::world::gates;
use crate::MOVES_PER_TURN;

impl<'a> World<'a> {
    /// Run boss/breather death callbacks after `slain` has already been
    /// removed from `self.zombies`, dropped its loot once, and updated kills.
    pub(super) fn run_boss_death(
        &mut self,
        slain: &Monster<'a>,
        _credit: KillCredit,
        run_breathers: bool,
    ) {
        if !self.in_wave(gates::COMBAT_BOSS_POWERS) {
            return;
        }
        let Some(def) = slain.definition else {
            return;
        };
        let deaths = &def.life.death_functions;
        if deaths.is_empty() {
            return;
        }
        if deaths.contains("JACKSON") {
            self.death_jackson();
        }
        if deaths.contains("DARKMAN") {
            let second = self.elapsed_moves / u64::from(MOVES_PER_TURN);
            self.shorten_effect("darkness", u32::MAX, second);
        }
        if deaths.contains("RATKING") && self.in_wave(gates::COMBAT_RATKING_CURSE) {
            let second = self.elapsed_moves / u64::from(MOVES_PER_TURN);
            self.shorten_effect("rat", u32::MAX, second);
        }
        if run_breathers && deaths.contains("KILL_BREATHERS") {
            self.death_kill_breathers();
        }
        if deaths.contains("AMIGARA") {
            self.death_amigara(slain.kind.id());
        }
        // `JABBERWOCK` grants the `VORPAL` weapon technique on qualifying
        // melee kills once CRT stores per-item martial technique lists; its
        // normal death (loot + kill) has already completed once.
        if deaths.contains("GAMEOVER") {
            self.die_from_needs();
        }
    }

    /// BN `mdeath::jackson`: turns every remaining `mon_zombie_dancer` into a
    /// `mon_zombie_hulk` in one pass.
    fn death_jackson(&mut self) {
        let wave = self.wave();
        let now = self.elapsed_moves;
        let data = self.map.catalog();
        let Some(hulk_def) = data.monster_definition("mon_zombie_hulk") else {
            return;
        };
        for m in &mut self.zombies {
            if m.kind.id() == "mon_zombie_dancer" {
                m.transform(hulk_def);
                m.timers.boss_form = Some("mon_zombie_hulk".to_owned());
                m.restart_named_attacks(data, now, wave);
            }
        }
    }

    /// BN `mdeath::kill_breathers`: kills every other `mon_breather_hub` and
    /// `mon_breather` in the active zone iteratively without re-entering
    /// `death_kill_breathers`.
    fn death_kill_breathers(&mut self) {
        let slots: Vec<usize> = self
            .zombies
            .iter()
            .filter(|m| matches!(m.kind.id(), "mon_breather_hub" | "mon_breather"))
            .map(|m| m.spawn_index)
            .collect();
        let mut blasts = crate::world::ranged::BlastQueue::default();
        for slot in slots {
            if let Some(index) = self.monster_index(slot) {
                self.remove_slain_monster_inner(
                    index,
                    KillCredit::Other,
                    0,
                    &mut blasts,
                    false,
                    true,
                );
            }
        }
        blasts.resolve(self);
    }

    /// BN `mdeath::amigara`: removes `amigara` from the survivor when the last
    /// monster of this species dies. Artifact spawning/events remain in W21.
    fn death_amigara(&mut self, kind: &str) {
        if self.zombies.iter().any(|m| m.kind.id() == kind) {
            return;
        }
        let second = self.elapsed_moves / u64::from(MOVES_PER_TURN);
        self.shorten_effect("amigara", u32::MAX, second);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::ailments::Dose;
    use crate::{Action, Catalog, MapSpec, Point, Survivor, Wave};
    use serde_json::json;

    fn at(x: u16, y: u16) -> Point {
        Point { x, y }
    }

    fn catalog() -> Catalog {
        let rows = json!([
            {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
            {"type":"effect_type","id":"amigara","rating":"bad"},
            {"type":"MONSTER_FACTION","name":"","by_mood":""},
            {"type":"MONSTER_FACTION","name":"zombie","by_mood":"zombie"},
            {"type":"MONSTER_FACTION","name":"nether","by_mood":"nether"},
            {"type":"MONSTER","id":"mon_zombie","name":"zombie","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":80,"speed":70,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":1,"melee_dice_sides":1,"volume":"62500 ml","flags":["SEES"]},
            {"type":"MONSTER","id":"mon_zombie_dancer","name":"dancer","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":80,"speed":70,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":1,"melee_dice_sides":1,"volume":"62500 ml","flags":["SEES"]},
            {"type":"MONSTER","id":"mon_zombie_hulk","name":"hulk","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":400,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"200000 ml","flags":["SEES"]},
            {"type":"MONSTER","id":"mon_zombie_jackson","name":"jackson","default_faction":"zombie",
             "species":["ZOMBIE"],"hp":100,"speed":90,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"death_function":["JACKSON"],
             "special_attacks":[["JACKSON",1]]},
            {"type":"MONSTER","id":"mon_breather_hub","name":"hub","default_faction":"nether",
             "species":["NETHER"],"hp":100,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES","IMMOBILE"],"death_function":["KILL_BREATHERS"]},
            {"type":"MONSTER","id":"mon_breather","name":"breather","default_faction":"nether",
             "species":["NETHER"],"hp":100,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES","IMMOBILE"],"death_function":["KILL_BREATHERS"]},
            {"type":"MONSTER","id":"mon_jabberwock","name":"jabberwock","default_faction":"nether",
             "species":["ABERRATION"],"hp":50,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"death_function":["JABBERWOCK"]},
            {"type":"MONSTER","id":"mon_amigara","name":"amigara","default_faction":"nether",
             "species":["NETHER"],"hp":50,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"death_function":["AMIGARA"]},
            {"type":"MONSTER","id":"mon_gameover","name":"gameover","default_faction":"nether",
             "species":["NETHER"],"hp":50,"speed":100,"aggression":-100,"morale":100,
             "vision_day":10,"vision_night":10,"melee_dice":0,"volume":"62500 ml",
             "flags":["SEES"],"death_function":["GAMEOVER"]},
        ]);
        Catalog::from_json(&rows.to_string()).unwrap()
    }

    fn setup(data: &Catalog) -> World<'_> {
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": vec![".........."; 10],
            "fill_ter": "t_floor",
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), at(0, 0)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.seed_combat(7);
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_disease_progression().unwrap();
        w.enable_parasites().unwrap();
        w.enable_combat().unwrap();
        w.enable_lifecycle(7).unwrap();
        w.enable_monster_tactics().unwrap();
        w
    }

    /// Checks that killing Jackson turns every `mon_zombie_dancer` into a
    /// `mon_zombie_hulk` in one pass.
    #[test]
    fn jackson_death_releases_all_dancers_at_once() {
        let data = catalog();
        let mut w = setup(&data);
        w.spawn_monster(at(5, 5), "mon_zombie_jackson").unwrap();
        w.spawn_monster(at(6, 5), "mon_zombie").unwrap();
        w.spawn_monster(at(7, 5), "mon_zombie").unwrap();
        w.apply(Action::Wait);
        assert_eq!(
            w.zombies
                .iter()
                .filter(|m| m.kind.id() == "mon_zombie_dancer")
                .count(),
            2
        );
        let j = w
            .zombies
            .iter()
            .position(|m| m.kind.id() == "mon_zombie_jackson")
            .unwrap();
        w.kill_monster(j);
        assert_eq!(
            w.zombies
                .iter()
                .filter(|m| m.kind.id() == "mon_zombie_dancer")
                .count(),
            0
        );
        assert_eq!(
            w.zombies
                .iter()
                .filter(|m| m.kind.id() == "mon_zombie_hulk")
                .count(),
            2
        );
        // Snapshot round-trip preserves the transformed hulks.
        let saved = w.snapshot().unwrap();
        let mut restored = setup(&data);
        restored
            .spawn_monster(at(5, 5), "mon_zombie_jackson")
            .unwrap();
        restored.spawn_monster(at(6, 5), "mon_zombie").unwrap();
        restored.spawn_monster(at(7, 5), "mon_zombie").unwrap();
        restored
            .restore_snapshot(&saved, |_| Err(anyhow::anyhow!("no other zone")))
            .unwrap();
        assert_eq!(
            restored
                .zombies
                .iter()
                .filter(|m| m.kind.id() == "mon_zombie_hulk")
                .count(),
            2
        );
    }

    /// Checks that `KILL_BREATHERS` kills every remaining breather and hub in
    /// the active zone without panicking or recursing.
    #[test]
    fn kill_breathers_removes_all_in_zone() {
        let data = catalog();
        let mut w = setup(&data);
        w.spawn_monster(at(2, 2), "mon_breather_hub").unwrap();
        w.spawn_monster(at(3, 2), "mon_breather").unwrap();
        w.spawn_monster(at(4, 2), "mon_breather").unwrap();
        w.kill_monster(0);
        assert!(w.zombies.is_empty());
    }

    /// Checks that `AMIGARA` clears the `amigara` effect only on the last
    /// monster of its kind, records each kill once, and `GAMEOVER` kills the
    /// survivor while recording its kill once.
    #[test]
    fn amigara_jabberwock_and_gameover_record_kills_once() {
        let data = catalog();
        let mut w = setup(&data);
        w.dose_at(
            Dose {
                id: "amigara",
                seconds: 60,
                part: None,
                intensity: 1,
            },
            0,
        )
        .unwrap();
        w.spawn_monster(at(2, 2), "mon_amigara").unwrap();
        w.spawn_monster(at(3, 2), "mon_amigara").unwrap();
        w.kill_monster(0);
        assert_eq!(w.kills(), 1);
        assert!(w.zombies.iter().any(|m| m.kind.id() == "mon_amigara"));
        assert!(
            w.shorten_effect("amigara", 0, 0),
            "amigara must remain active until the last monster dies"
        );
        w.kill_monster(0);
        assert_eq!(w.kills(), 2);
        assert!(
            !w.shorten_effect("amigara", 0, 0),
            "amigara must clear when the last monster dies"
        );

        w.spawn_monster(at(4, 2), "mon_jabberwock").unwrap();
        w.kill_monster(0);
        assert_eq!(w.kills(), 3);

        w.spawn_monster(at(5, 2), "mon_gameover").unwrap();
        w.kill_monster(0);
        assert_eq!(w.kills(), 4);
        assert_eq!(w.hp(), 0);
    }
}
