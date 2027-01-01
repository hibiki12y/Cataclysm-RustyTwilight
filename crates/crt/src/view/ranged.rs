//! Aiming reuses the normal local map. The preview shows the engine's
//! trajectory up to the first obstacle and never advances the simulation.

mod rounds;

use std::borrow::Cow;
use std::collections::HashSet;

use crt_core::{
    vehicles::TurretFault, AttackReport, AttackSource, Combatant, HitResult, Outcome, Point,
    RangedPreview, RangedWeaponState, ShotLine, ShotStop, World,
};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, seconds, View, AMBER, DANGER, DIM, MINT, PALE, RUST, SIDEBAR_COLS, WATER};
use crate::controls::AimCursor;
use crate::mission::Mission;
use crate::view::Language;

pub(super) struct Sight {
    pub target: Point,
    path: HashSet<Point>,
    preview: Result<RangedPreview, Outcome>,
    line: ShotLine,
    thrown: Option<u64>,
    turret: Option<TurretSight>,
    /// The long weapon in the hands takes the place of a gun.
    reach: bool,
    /// Signed offset from the survivor when a reach cursor extends across a border.
    offset: Option<[i16; 2]>,
}

/// What the map cursor of the turret list is aiming.
pub(crate) struct TurretAim {
    pub target: Point,
    /// The turrets that the confirmed square would use, or could.
    pub turrets: Vec<crt_core::vehicles::TurretRef>,
    pub group: bool,
    /// Whether the map shows the lines of fire.
    pub lines: bool,
}

impl TurretAim {
    /// The squares between the target and each turret that reaches it.
    pub fn paths(&self, world: &World) -> HashSet<Point> {
        let reaching = self
            .turrets
            .iter()
            .filter(|&&at| self.lines && world.turret_preview(at, self.target).is_ok());
        reaching
            .flat_map(|&at| world.turret_path(at, self.target))
            .collect()
    }
}

/// The sight of a vehicle turret instead of the weapon in the hands.
struct TurretSight {
    turrets: usize,
    group: bool,
    lines: bool,
    /// Why the square cannot be fired at.
    fault: Option<TurretFault>,
    gun: Option<crt_core::vehicles::TurretView>,
}

/// The name of an item type that a turret mounts or fires.
pub(crate) fn turret_name(language: Language, game: &Mission, kind: crt_core::Item) -> String {
    let view = View {
        language,
        color: false,
    };
    view.item(game, kind).1.to_owned()
}

/// Why a turret refuses, in the words of the player.
pub(crate) fn turret_fault(language: Language, fault: TurretFault, tanks: bool) -> String {
    use TurretFault::*;
    let (ko, en) = match fault {
        NoPower { need_kj, .. } => {
            return language
                .text(
                    "전력이 부족합니다: {} kJ 필요",
                    "Not enough power: needs {} kJ",
                )
                .replace("{}", &need_kj.to_string())
        }
        Broken => ("부서진 포탑입니다.", "The turret is broken."),
        Unsupported => ("쏠 수 없는 포탑입니다.", "This turret does not work."),
        NoAmmo if tanks => (
            "탱크에 맞는 액체가 부족합니다.",
            "Not enough liquid in the tanks.",
        ),
        NoAmmo => ("포탑에 탄약이 없습니다.", "The turret is out of ammo."),
        OutOfRange => ("포탑 사거리 밖입니다.", "Out of the turret's range."),
        NotAtControls => (
            "운전석에 앉거나 포탑 칸에 서세요.",
            "Sit at the controls or stand at the turret.",
        ),
        HandOnly => (
            "포탑 칸에 서야 쏠 수 있습니다.",
            "You must stand at this turret to fire it.",
        ),
        ArmedHands => (
            "손에 든 무기를 먼저 내리세요.",
            "Put away your weapon first.",
        ),
        OutOfReach => ("포탑 옆에서 하세요.", "Stand next to the turret."),
        NoMagazine => (
            "맞는 탄약이나 탄창이 없습니다.",
            "No fitting ammo or magazine.",
        ),
        Full => ("이미 가득 찼습니다.", "It is already full."),
        Empty => ("장전된 탄약이 없습니다.", "It is not loaded."),
        TanksOnly => (
            "이 포탑은 탱크의 액체를 씁니다.",
            "This turret uses liquid from the tanks.",
        ),
        NoUnload => (
            "이 포탑의 탄약은 뺄 수 없습니다.",
            "This turret cannot be unloaded.",
        ),
        NoStorage => ("뺀 탄약을 둘 곳이 없습니다.", "No room for the rounds."),
        Blocked => ("지금은 할 수 없습니다.", "You cannot do that now."),
    };
    language.text(ko, en).to_owned()
}

/// A long weapon has no spread and nothing to aim or to load.
pub(super) fn reach_preview(
    world: &World,
    target: Point,
    line: &ShotLine,
) -> Result<RangedPreview, Outcome> {
    if !world.weapon_reaches(target) {
        return Err(Outcome::OutOfRange);
    }
    let here = world.player();
    Ok(RangedPreview {
        range: u16::from(world.reach()),
        distance: here.x.abs_diff(target.x).max(here.y.abs_diff(target.y)),
        dispersion: 0,
        move_cost: world.attack_cost(),
        aim_cost: 0,
        blocked_at: match line.stop {
            Some(ShotStop::Obstacle(at)) => Some(at),
            _ => None,
        },
        cover_at: None,
        shots: 1,
        burst_penalty: 0,
    })
}

impl Sight {
    pub fn new(world: &World, cursor: AimCursor) -> Self {
        let AimCursor {
            target,
            thrown,
            reach,
            offset,
        } = cursor;
        // The core names only what the survivor can see on the way.
        let line = if reach {
            if let Some(off) = offset {
                world.reach_line_offset(off)
            } else {
                world.reach_line(target)
            }
        } else {
            world.shot_line(target)
        };
        let preview = match thrown {
            _ if reach => match offset {
                Some(off) => world.reach_preview_offset(off, &line),
                None => reach_preview(world, target, &line),
            },
            Some(id) => world.throw_preview(id, target),
            None => world.shot_preview(target),
        };
        Self {
            target,
            path: line.reach.iter().copied().collect(),
            preview,
            line,
            thrown,
            turret: None,
            reach,
            offset,
        }
    }

    /// The path, range and spread from the turret that the confirmed square
    /// would use first. Nothing unseen is named.
    pub fn turret(world: &World, aim: TurretAim) -> Self {
        let shown = aim.paths(world);
        let TurretAim {
            target,
            turrets,
            group,
            lines,
        } = aim;
        let reaching = turrets
            .iter()
            .find(|&&at| world.turret_preview(at, target).is_ok());
        let at = reaching.or(turrets.first()).copied();
        let preview = at.map_or(Err(TurretFault::Unsupported), |at| {
            world.turret_preview(at, target)
        });
        let path = at.map_or_else(Vec::new, |at| world.turret_path(at, target));
        let stop = preview
            .as_ref()
            .ok()
            .and_then(|p| p.blocked_at)
            .filter(|&at| world.can_see(at))
            .map(ShotStop::Obstacle);
        Self {
            target,
            path: shown,
            line: ShotLine {
                reach: path,
                meets: None,
                stop,
            },
            turret: Some(TurretSight {
                turrets: turrets.len(),
                group,
                lines,
                fault: preview.as_ref().err().copied(),
                gun: at.and_then(|at| world.turret(at)),
            }),
            preview: preview.map_err(|_| Outcome::OutOfRange),
            thrown: None,
            reach: false,
            offset: None,
        }
    }

    /// Keep the player and intervening monsters and residents visible. The selected
    /// monster is identified by name and HP in the side panel.
    pub fn marker(&self, point: Point, occupied: bool) -> Option<(u8, char)> {
        if point == self.target {
            Some((AMBER, 'X'))
        } else if occupied {
            None
        } else if self.preview.as_ref().is_ok_and(|p| {
            // Nothing is marked behind a closed corner, only its two walls.
            p.blocked_at == Some(point) && self.path.contains(&point)
                || matches!(self.line.stop, Some(ShotStop::Corner { walls, .. }) if walls.contains(&point))
        }) {
            Some((DANGER, '×'))
        } else if self
            .preview
            .as_ref()
            .is_ok_and(|p| p.cover_at == Some(point))
        {
            Some((AMBER, '•'))
        } else if self.path.contains(&point) {
            Some((WATER, '•'))
        } else {
            None
        }
    }
}

impl View {
    pub(super) fn thrown_label(
        &self,
        world: &World,
        kind: crt_core::Item,
    ) -> Option<crt_core::ThrownTool> {
        world
            .incendiaries_enabled()
            .then(|| world.map().catalog().thrown_tool(kind))
            .flatten()
    }

    pub(super) fn thrown_hint(&self, world: &World, kind: crt_core::Item) -> Option<&'static str> {
        if !world.incendiaries_enabled() {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        match self.thrown_label(world, kind) {
            Some(crt_core::ThrownTool::Molotov) => {
                return Some(tr("부딪히면 3×3칸에 불", "Fire on 3x3 at impact"));
            }
            Some(crt_core::ThrownTool::Acid) => {
                return Some(tr("부딪히면 3×3칸에 산", "Acid on 3x3 at impact"));
            }
            _ => {}
        }
        match world.item_id(kind) {
            "molotov" => Some(tr("불을 붙인 뒤 던지세요.", "Light it, then throw it.")),
            "grenade_inc" => Some(tr("신관 5s  불길 5칸", "Fuse 5s  Flames 5")),
            _ => None,
        }
    }

    pub(super) fn pulse_label(&self, world: &World, kind: crt_core::Item) -> Option<&'static str> {
        let pulse = world.pulse_radii(kind)?;
        Some(match (pulse.emp, pulse.scrambler) {
            (Some(_), Some(_)) => self.language.text("EMP·교란", "EMP + IFF"),
            (Some(_), _) => "EMP",
            _ => self.language.text("스크램블러", "Scrambler"),
        })
    }

    /// What a bomb does, to name it instead of a plain blast: its flash and
    /// cloud, or else its electronic pulse.
    pub(super) fn bomb_label(&self, world: &World, kind: crt_core::Item) -> Option<String> {
        let Some(payload) = world.payload(kind) else {
            return self.pulse_label(world, kind).map(str::to_owned);
        };
        let flash = payload.flash.map(|_| self.language.text("섬광", "Flash"));
        let cloud = payload.cloud.map(|c| self.language.field_name(c.kind));
        let parts: Vec<_> = flash.into_iter().chain(cloud).collect();
        Some(parts.join(" + "))
    }

    /// The lines of the throw panel for a flash and a cloud. A cloud or flash
    /// can reach further than the pressure, whose radius then gets a line.
    fn payload_hints(&self, world: &World, kind: crt_core::Item, preview: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let Some(tool) = world.payload_tool(kind) else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        if tool.payload.flash.is_some() {
            lines.push(tr("눈멂·기절·청력 손상", "Blinds, stuns, deafens").to_owned());
        }
        if let Some(cloud) = tool.payload.cloud {
            let name = self.language.field_name(cloud.kind);
            lines.push(if cloud.min == cloud.max {
                format!("{name} {}", cloud.max)
            } else {
                format!("{name} {}-{}", cloud.min, cloud.max)
            });
        }
        if let Some(pressure) = tool.pressure.filter(|p| p.radius < preview) {
            lines.push(format!("{} {}", tr("폭압", "Blast"), pressure.radius));
        }
        lines
    }

    /// A delayed blast is still ticking while another weapon is in use.
    /// Use absolute world time so walking speed cannot distort the warning.
    pub(super) fn explosive_warning(&self, game: &Mission, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let explosives = world.active_explosives();
        let next = explosives
            .iter()
            .min_by_key(|it| it.detonate_at)
            .expect("active explosive");
        let left = seconds(next.detonate_at.saturating_sub(world.elapsed_moves()));
        let location = if world.senses_enabled() && !world.can_see(next.position) {
            tr("시야 밖", "Unseen").to_owned()
        } else {
            format!("({},{})", next.position.x, next.position.y)
        };
        let kind = world.map().catalog().item_kind(&next.item_id);
        let thrown = kind.and_then(|k| self.thrown_label(world, k));
        let mut warning = if let Some(tool) = thrown {
            use crt_core::ThrownTool;
            let name = match tool {
                ThrownTool::Incendiary => tr("소이탄", "Incendiary"),
                ThrownTool::Firecracker | ThrownTool::FirecrackerPack => tr("폭죽", "Firecracker"),
                ThrownTool::Molotov => tr("화염병", "Molotov"),
                ThrownTool::Acid => tr("산성 폭탄", "Acid bomb"),
            };
            let rounds = match (tool, next.rounds) {
                (ThrownTool::FirecrackerPack, Some(n)) => {
                    let ko = format!(" 남은 발수 {n}");
                    let en = format!(" {n} left");
                    self.language.text(&ko, &en).to_owned()
                }
                _ => String::new(),
            };
            format!(" ^ {name} {left}s{rounds}   {location}")
        } else {
            let label = kind
                .and_then(|kind| self.bomb_label(world, kind))
                .unwrap_or_else(|| tr("폭발까지", "Blast in").to_owned());
            let mut text = format!(
                " ^ {label} {left}s   {location}   {} {}",
                tr("반경", "Radius"),
                next.stats.radius
            );
            if next.stats.fragment_range > 0 {
                text.push_str(&format!(
                    "  {} {}",
                    tr("파편", "Fragments"),
                    next.stats.fragment_range
                ));
            }
            text
        };
        if explosives.len() > 1 {
            warning.push_str(&format!("   ^ ×{}", explosives.len()));
        }
        self.paint(DANGER, fit_name(&warning, usize::from(cols)))
    }

    pub(super) fn ranged_keys(&self, game: &Mission) -> [String; 2] {
        let tr = |ko, en| self.language.text(ko, en);
        let first = if game.tutorial().is_some() || game.encounter.is_some() {
            tr(
                " WASD 이동·공격 O/C 문 / 공격 . 대기 I 소지품 F 치료",
                " WASD move/hit O/C door / reach . wait I bag F treat",
            )
        } else if game.stair_guide_enabled() {
            tr(
                " WASD O/C 문 / 공격 . 대기 M 지도 G 계단 I 가방 F 치료",
                " WASD O/C door / hit . wait M map G stairs I bag F heal",
            )
        } else if game.campaign.is_some() {
            tr(
                " WASD O/C 문 / 공격 . 대기 M 지도 G 출구 I 가방 F 치료",
                " WASD O/C door / reach . wait M map G exit I bag F treat",
            )
        } else {
            tr(
                " WASD O/C 문 / 공격 . 대기 M 지도 G 경로 I 가방 F 치료",
                " WASD O/C door / reach . wait M map G path I bag F treat",
            )
        };
        let second = if game.character().is_some() {
            tr(
                " * 조준 : 장전 - 해제 ? 전투 % 인물 P 저장 R 리셋 Q 종료",
                " * aim : load - unload ? log % bio P save R reset Q quit",
            )
        } else {
            tr(
                " * 조준 : 장전 - 빼기 ? 전투 P 저장 R 재시작 Q 종료",
                " * aim : load - unload ? log P save R reset Q quit",
            )
        };
        [first.into(), second.into()]
    }

    pub(super) fn impact_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let shot = game.world.ranged_report()?;
        let tr = |ko, en| self.language.text(ko, en);
        let thrown = game
            .world
            .map()
            .catalog()
            .item_kind(&shot.projectile)
            .and_then(|kind| self.thrown_label(&game.world, kind));
        let is_salvo = shot.path.is_empty()
            && shot.explosion_radius == 0
            && shot.pellets > 0
            && matches!(
                thrown,
                Some(crt_core::ThrownTool::Firecracker | crt_core::ThrownTool::FirecrackerPack)
            );
        if is_salvo {
            if game.world.senses_enabled() && !game.world.can_see(shot.impact) {
                return Some(self.paint(
                    AMBER,
                    tr("  시야 밖에서 폭죽 소리", "  Firecrackers out of sight"),
                ));
            }
            let line = format!(
                "  {} ×{} ({},{})",
                tr("꽝!", "Bang!"),
                shot.pellets,
                shot.impact.x,
                shot.impact.y
            );
            return Some(self.paint(AMBER, fit_name(&line, usize::from(cols))));
        }
        // Its own smoke often hides a blast that the survivor watched.
        let watched = game
            .world
            .blast_sights()
            .iter()
            .any(|blast| blast.center == shot.impact);
        if game.world.senses_enabled() && !watched && !game.world.can_see(shot.impact) {
            return Some(if shot.pellets == 0 && shot.explosion_radius > 0 {
                self.paint(
                    DANGER,
                    tr("  시야 밖에서 폭발", "  Detonation out of sight"),
                )
            } else {
                self.paint(
                    AMBER,
                    tr("  착탄 지점이 보이지 않습니다.", "  Impact out of sight."),
                )
            });
        }
        if shot.pellets == 0 && shot.explosion_radius > 0 {
            let label = match thrown {
                Some(crt_core::ThrownTool::Incendiary) => tr("소이탄", "Incendiary").to_owned(),
                Some(crt_core::ThrownTool::Firecracker | crt_core::ThrownTool::FirecrackerPack) => {
                    tr("폭죽", "Firecracker").to_owned()
                }
                _ => game
                    .world
                    .map()
                    .catalog()
                    .item_kind(&shot.projectile)
                    .and_then(|kind| self.bomb_label(&game.world, kind))
                    .unwrap_or_else(|| tr("폭발", "Detonation").to_owned()),
            };
            let detonation = format!(
                "  {label} ({},{})   {} {}   {}",
                shot.impact.x,
                shot.impact.y,
                tr("반경", "Radius"),
                shot.explosion_radius,
                game.world
                    .map()
                    .catalog()
                    .item_kind(&shot.projectile)
                    .map_or(shot.projectile.as_str(), |kind| self.item(game, kind).1)
            );
            return Some(self.paint(DANGER, fit_name(&detonation, usize::from(cols))));
        }
        let mut result = format!(
            "  {} ({},{}) → {} ({},{})",
            tr("목표", "Target"),
            shot.target.x,
            shot.target.y,
            tr("착탄", "Impact"),
            shot.impact.x,
            shot.impact.y,
        );
        if let Some(burst) = &shot.burst {
            result.push_str(&format!(
                "  {} {}/{}  {} {}",
                tr("연사", "Burst"),
                burst.fired,
                burst.requested,
                tr("명중", "Hits"),
                burst.hits
            ));
        }
        if shot.explosion_radius > 0 {
            let radius_label = match thrown {
                Some(crt_core::ThrownTool::Molotov) => tr("불길 반경", "Fire radius"),
                Some(crt_core::ThrownTool::Acid) => tr("산 반경", "Acid radius"),
                _ => tr("폭발 반경", "Blast radius"),
            };
            result.push_str(&format!("   {radius_label} {}", shot.explosion_radius));
        } else if let Some(id) = shot.thrown {
            result.push_str(&format!("   #{id}"));
        } else {
            if shot.pellets > 1 {
                result.push_str(&format!("   ×{}", shot.pellets));
            }
            result.push_str(&format!("   {}", shot.projectile));
        }
        Some(self.paint(AMBER, fit_name(&result, usize::from(cols))))
    }

    /// A missing detachable magazine has no capacity. A bow with a ready
    /// pack instead draws its next arrow directly from inventory.
    pub(super) fn ammo_text(
        &self,
        world: &World,
        gun: &RangedWeaponState,
        compact: bool,
    ) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        if world.mech_weapon() == Some(world.item_id(gun.weapon)) {
            let charge = world.mech_charge().unwrap_or(0);
            return if compact {
                format!("⚡{charge}")
            } else {
                format!(
                    "{} {charge}   {} {}   {}",
                    tr("전력", "Power"),
                    tr("발사 가능", "Shots"),
                    gun.rounds,
                    world.mech_fire_mode()
                )
            };
        }
        let power = world.ups_gun_type(gun.weapon).map(|no_round| {
            let power = world.gun_power();
            (no_round, power)
        });
        if let Some((true, power)) = power {
            return if compact {
                format!("⚡{power}")
            } else {
                format!(
                    "{} {power}   {} {}",
                    tr("전력", "Power"),
                    tr("발사 가능", "Shots"),
                    gun.rounds
                )
            };
        }
        let power = power.map_or_else(String::new, |(_, n)| format!(" ⚡{n}"));
        if gun.capacity == 0 {
            return tr("탄창 없음", "No mag").into();
        }
        if let Some(ammo) = gun.ammo.filter(|_| gun.rounds == 0) {
            let available: u64 = world
                .instances()
                .filter(|it| it.position.is_none() && it.kind == ammo)
                .filter_map(|it| world.loose_rounds(it.id))
                .map(u64::from)
                .sum();
            return format!("{} {available}", tr("자동", "Auto"));
        }
        let count = format!("{}/{}", gun.rounds, gun.capacity);
        if compact {
            format!("{count}{power}")
        } else {
            format!("{} {count}{power}", tr("장전", "Ammo"))
        }
    }

    /// Keep the ammo count visible even when the lower line is showing
    /// an impact, a pickup or a counterattack.
    pub(super) fn held_gun(&self, game: &Mission) -> Option<String> {
        if !game.world.ranged_enabled() {
            return None;
        }
        let gun = game.world.wielded_ranged()?;
        let weapon = game.world.firing_weapon_id();
        let selected = weapon.and_then(|id| game.world.selected_auxiliary(id));
        // A selected underbarrel gun takes the place of the gun in this line.
        let (part, kind, ammo, dry) = match selected {
            Some(aux) => (
                Some(aux.mod_id),
                aux.kind,
                format!("{}/{}", aux.rounds, aux.capacity),
                aux.rounds == 0,
            ),
            None => (
                weapon,
                gun.weapon,
                self.ammo_text(&game.world, &gun, true),
                gun.ammo.is_none(),
            ),
        };
        let name = self
            .name_of(game, part, kind)
            .fit(usize::from(SIDEBAR_COLS).saturating_sub(1 + ammo.width()));
        Some(self.paint(if dry { AMBER } else { WATER }, format!("{name} {ammo}")))
    }

    /// What the shot broke or went through, if the survivor sees it.
    fn cover_message(&self, game: &Mission, thrown: bool) -> Option<String> {
        use crt_core::CoverEffect::*;
        let hit = game.world.ranged_report()?.cover.as_ref()?;
        if game.world.senses_enabled() && !game.world.can_see(hit.at) {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let name = match hit.id.as_str() {
            "t_window" | "t_window_domestic" => tr("창문", "window"),
            "t_door_c" => tr("문", "door"),
            "t_wall" => tr("벽", "wall"),
            "f_table" => tr("탁자", "table"),
            "f_bookcase" => tr("책장", "bookcase"),
            _ => game.world.cover_name(hit)?,
        };
        let (ko, en) = if thrown {
            ("던진 물건이", "The throw")
        } else {
            ("탄이", "The shot")
        };
        let (ko, en) = match hit.effect {
            Struck => (
                format!("{ko} {name}에 맞았습니다."),
                format!("{en} strikes the {name}."),
            ),
            Stopped => (
                format!("{ko} {name}에 막혔습니다."),
                format!("{en} is stopped by the {name}."),
            ),
            Pierced => (
                format!("{ko} {name} 뒤로 관통했습니다."),
                format!("{en} punches through the {name}."),
            ),
            Broken if thrown => (
                format!("던진 물건에 부서졌습니다: {name}"),
                format!("{en} breaks the {name}."),
            ),
            Broken => (
                format!("탄에 부서졌습니다: {name}"),
                format!("{en} breaks the {name}."),
            ),
        };
        Some(self.language.text(&ko, &en).to_owned())
    }

    pub(super) fn projectile_message(&self, game: &Mission, thrown: bool) -> Cow<'static, str> {
        self.fixed_message(game, thrown)
            .map_or_else(|text| text, Cow::Borrowed)
    }

    /// `Err` carries the news of cover, which has a name in it.
    fn fixed_message(
        &self,
        game: &Mission,
        thrown: bool,
    ) -> Result<&'static str, Cow<'static, str>> {
        let tr = |ko, en| self.language.text(ko, en);
        if let Some(event) = game.world.gun_event() {
            use crt_core::GunFailure::*;
            match event.failure {
                Some(SpentChamber) => {
                    return Ok(tr(
                        "탄피가 걸려 연사가 멈췄습니다.",
                        "Burst stopped. Spent casing.",
                    ))
                }
                Some(Fouled) => {
                    return Ok(
                        if game
                            .world
                            .gun_condition(event.weapon)
                            .is_some_and(|state| state.dirt > 7800)
                        {
                            tr("오염으로 불발. 재장전하세요.", "Fouled. Unload and reload.")
                        } else {
                            tr("오염으로 불발. 다시 발사하세요.", "Fouled. Try again.")
                        },
                    )
                }
                Some(Underwater) => {
                    return Ok(tr(
                        "수중 불발. 방수 장치가 필요합니다.",
                        "Wet misfire. Fit seals.",
                    ))
                }
                Some(Mechanical) => {
                    return Ok(tr(
                        "총기 작동 불량. 다시 발사하세요.",
                        "Malfunction. Try again.",
                    ))
                }
                Some(Recycled) => {
                    return Ok(tr(
                        "재생탄 불발. 다시 발사하세요.",
                        "Reloaded round misfired.",
                    ))
                }
                None if event.attachment.is_some_and(|part| part.destroyed) => {
                    return Ok(tr(
                        "발사 중 부착물이 파괴됐습니다.",
                        "Attachment destroyed while firing.",
                    ))
                }
                None if event.attachment.is_some() => {
                    return Ok(tr(
                        "발사 중 부착물이 손상됐습니다.",
                        "Attachment damaged while firing.",
                    ))
                }
                None if event.accuracy_lost && event.damage == 1 => {
                    return Ok(tr(
                        "정밀 조정이 풀렸습니다.",
                        "The fine adjustment is lost.",
                    ))
                }
                None if event.damage > 0 => {
                    return Ok(tr(
                        "발사 중 총기가 손상됐습니다.",
                        "Gun damaged while firing.",
                    ))
                }
                None if event.cycled => {
                    return Ok(tr("탄피를 빼고 발사했습니다.", "Cycled and fired."))
                }
                None => {}
            }
        }
        let attacks = game
            .world
            .combat_report()
            .into_iter()
            .flat_map(|log| &log.attacks);
        let attacks = shooters(attacks, game.world.faction_fights());
        let grazed = game.world.ranged_report().is_some_and(|r| r.grazed);
        let graded = game.world.grades_shots();
        let attacks: Vec<_> = attacks.collect();
        // The news of cover comes before a miss, not before a hit.
        let struck = attacks.iter().any(|a| {
            a.source == AttackSource::Projectile
                && (!graded || a.attacker == Combatant::Player && a.spell.is_none())
                && matches!(a.result, HitResult::Hit | HitResult::Critical)
        });
        if let Some(text) = self.cover_message(game, thrown).filter(|_| !struck) {
            return Err(Cow::Owned(text));
        }
        let impact = game.world.ranged_report().map(|r| r.impact);
        let (ko, en) = result_text_seen(attacks.into_iter(), graded, grazed, thrown, |a| {
            a.trajectory
                .as_ref()
                .map(|t| t.landing)
                .or(impact)
                .map_or(true, |p| game.world.can_see(p))
        });
        Ok(tr(ko, en))
    }

    pub(super) fn ranged_supplies(&self, game: &Mission, nearby: usize, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let mut line = format!(
            "  [,] {} {nearby}   [;] @ {}",
            tr("주변", "Nearby"),
            tr("투척", "throw")
        );
        if game.recipes().is_some() {
            line.push_str(if world.current_craft().is_some() {
                tr("  +> 계속", "  +> resume")
            } else {
                tr("  + 제작", "  + craft")
            });
        }
        if world.settlement_enabled() {
            line.push_str(tr("  | 거점", "  | site"));
        }
        if world.mobility_enabled() {
            line.push_str(tr("  _ 이동", "  _ move"));
        }
        if let Some(cost) = world.reload_cost() {
            let time = seconds(u64::from(world.elapsed_cost(cost)));
            line.push_str(&format!("   : {} {time}s", tr("재장전", "Reload")));
        }
        self.paint(WATER, fit_name(&line, usize::from(cols)))
    }

    /// As [`View::ranged_error`], but a UPS gun without power says so.
    pub(super) fn shot_error(&self, world: &World, outcome: Outcome) -> &'static str {
        if outcome == Outcome::NoAmmo && world.gun_power_short() {
            return self
                .language
                .text("UPS 전력이 부족합니다.", "Not enough UPS power.");
        }
        self.ranged_error(outcome)
    }

    pub(super) fn ranged_error(&self, outcome: Outcome) -> &'static str {
        let tr = |ko, en| self.language.text(ko, en);
        match outcome {
            Outcome::GunModBlocked(reason) => {
                use crt_core::GunModError::*;
                match reason {
                    ToolRequired => tr(
                        "수리 도구와 충전된 중형 전지가 필요합니다.",
                        "Need the repair kit and a charged medium cell.",
                    ),
                    Missing => tr("부착물을 선택하세요.", "Select a gun modification."),
                    Unsupported => tr(
                        "지원하지 않는 부착물입니다.",
                        "Unsupported gun modification.",
                    ),
                    Duplicate => tr("같은 부착물이 이미 있습니다.", "Already installed."),
                    NoMount => tr("장착할 자리가 없습니다.", "No matching mount."),
                    MountFull => tr("해당 장착 칸이 가득 찼습니다.", "Mount already occupied."),
                    Incompatible => tr(
                        "이 무기와 호환되지 않습니다.",
                        "Incompatible with this weapon.",
                    ),
                    UnloadFirst => tr(
                        "먼저 탄창과 탄약을 빼세요.",
                        "Remove the magazine and rounds first.",
                    ),
                    SkillRequired => tr(
                        "장착 기술이 부족합니다.",
                        "Insufficient installation skill.",
                    ),
                    Permanent => tr("영구 부착물은 분리할 수 없습니다.", "Permanently attached."),
                    MountInUse => tr(
                        "해당 칸의 부착물부터 분리하세요.",
                        "Remove the dependent part first.",
                    ),
                }
            }
            Outcome::NoStorage => tr("분리할 공간이 없습니다.", "No room to return the part."),
            Outcome::NoGun => tr("원거리 무기를 먼저 드세요.", "Wield a ranged weapon first."),
            Outcome::NoAmmo => tr("사용 가능한 탄약이 없습니다.", "No usable ammunition."),
            Outcome::NoMagazine => tr(
                "호환되는 탄창이 필요합니다.",
                "A compatible magazine is required.",
            ),
            Outcome::MagazineFull => tr("이미 가득 장전했습니다.", "Already fully loaded."),
            Outcome::TooTired => tr(
                "활시위를 당길 지구력이 부족합니다.",
                "Too tired to draw this weapon.",
            ),
            Outcome::TooWeak => tr(
                "이 무기를 쓸 힘이 부족합니다.",
                "Not enough strength for this weapon.",
            ),
            Outcome::OutOfRange => tr(
                "사거리 안의 다른 칸을 고르세요.",
                "Choose another square in range.",
            ),
            Outcome::CannotThrow => tr("이 물건은 던질 수 없습니다.", "Cannot throw this item."),
            Outcome::TooHeavy => tr("너무 무거워 던질 수 없습니다.", "Too heavy to throw."),
            Outcome::HandsBusy => tr(
                "이 무기는 양손으로 쏴야 합니다.",
                "Firing requires both hands.",
            ),
            _ => tr("이 행동을 할 수 없습니다.", "Cannot perform this action."),
        }
    }

    /// Place the ammunition count before variable-length names. A long
    /// translated magazine label must never obscure how many shots remain.
    pub(super) fn ranged_status(&self, game: &Mission, id: u64, cols: u16) -> Option<String> {
        let world = &game.world;
        if !world.ranged_enabled() {
            return None;
        }
        let gun = world.ranged_weapon(id)?;
        let tr = |ko, en| self.language.text(ko, en);
        let mut text = format!("  #{id}  {}", self.ammo_text(world, &gun, false));
        // BN shows the rounds of each underbarrel gun after those of the gun.
        let selected = world.selected_auxiliary(id).map(|aux| aux.mod_id);
        for aux in world.auxiliary_guns(id) {
            let mark = if selected == Some(aux.mod_id) {
                "▸"
            } else {
                "+"
            };
            text.push_str(&format!("  {mark}{}/{}", aux.rounds, aux.capacity));
        }
        if let Some(state) = world.gun_condition(id) {
            if state.spent {
                text.push_str(tr("  탄피 걸림", "  Spent casing"));
            }
            if state.dirt > 0 {
                text.push_str(&format!("  {} {}", tr("오염", "Dirt"), state.dirt));
            }
            if state.unlubricated {
                text.push_str(tr("  윤활 부족", "  Dry"));
            }
            if world
                .fitted_gun_stats(id)
                .is_some_and(|g| g.reliability.waterproof)
            {
                text.push_str(tr("  방수", "  Waterproof"));
            }
        }
        if world.dusty(id) {
            // After "Dry", so the rounds and faults that matter stay in view.
            let at = text
                .find(tr("  방수", "  Waterproof"))
                .unwrap_or(text.len());
            text.insert_str(at, self.dust_word(true));
        }
        if world.advanced_gun_mods_enabled()
            && world.bipod_fitted(id)
            && world.weapon_instance() == Some(id)
        {
            text.push_str(if world.gun_support_available() {
                tr("  양각대 거치", "  Bipod braced")
            } else {
                tr("  양각대 미거치", "  Bipod free")
            });
        }
        if gun.range > 0 {
            text.push_str(&format!("  {} {}", tr("사거리", "Range"), gun.range));
        }
        if let Some(mag) = gun.magazine_id {
            text.push_str(&format!("  {} #{mag}", tr("탄창", "Mag")));
        }
        if let Some(ammo) = gun
            .ammo
            .filter(|_| world.ups_gun_type(gun.weapon) != Some(true))
        {
            text.push_str(&format!("   {}", self.item(game, ammo).1));
        }
        Some(self.paint(
            if gun.ammo.is_none() { AMBER } else { WATER },
            fit_name(&text, usize::from(cols)),
        ))
    }

    pub(super) fn aim_sidebar(&self, game: &Mission, sight: &Sight) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let width = usize::from(SIDEBAR_COLS);
        let label = |text: &str| fit_name(text, width);
        let time = |raw| seconds(u64::from(world.elapsed_cost(raw)));
        let target = sight.target;
        let throw = sight.thrown.is_some();
        let mut rows = vec![
            self.paint(
                RUST,
                if sight.reach {
                    tr("공격 · 일시 정지", "REACH · PAUSED")
                } else if throw {
                    tr("투척 · 일시 정지", "THROW · PAUSED")
                } else {
                    tr("조준 · 일시 정지", "AIM · PAUSED")
                },
            ),
            format!(
                "X  ({},{})",
                match sight.offset {
                    Some(off) => i32::from(world.player().x) + i32::from(off[0]),
                    None => i32::from(target.x),
                },
                match sight.offset {
                    Some(off) => i32::from(world.player().y) + i32::from(off[1]),
                    None => i32::from(target.y),
                },
            ),
        ];
        if sight.reach {
            if let Some(kind) = world.weapon() {
                let name = self.name_of(game, world.weapon_instance(), kind);
                rows.push(self.paint(PALE, name.fit(width)));
            }
        } else if let Some(id) = sight.thrown {
            if let Some(it) = world.instance(id) {
                let name = self.instance_name(game, it);
                rows.push(self.paint(PALE, label(&format!("#{id} {name}"))));
                if world.unarmed_bomb(it.kind) {
                    let hint = tr("아직 켜지 않았습니다.", "It is not armed yet.");
                    rows.push(self.paint(AMBER, label(hint)));
                } else if let Some(hint) = self.thrown_hint(world, it.kind) {
                    rows.push(self.paint(AMBER, label(hint)));
                } else if let Some(blast) = world.charge_stats(it.id) {
                    if matches!(
                        self.thrown_label(world, it.kind),
                        Some(
                            crt_core::ThrownTool::Firecracker
                                | crt_core::ThrownTool::FirecrackerPack
                        )
                    ) {
                        rows.push(self.paint(
                            DANGER,
                            label(&format!("{} {}s", tr("폭죽", "Firecracker"), blast.fuse)),
                        ));
                    } else {
                        rows.push(self.paint(
                            DANGER,
                            label(&format!(
                                "{} {}s  {} {}",
                                tr("신관", "Fuse"),
                                blast.fuse,
                                tr("반경", "Radius"),
                                blast.radius
                            )),
                        ));
                    }
                    if let Some(pulse) = world.pulse_radii(it.kind) {
                        let hint = if pulse.emp.is_some() {
                            tr("로봇 피해 · 전력 손실", "Robot damage · drain")
                        } else {
                            tr("로봇 일시 우호", "Temporary robot ally")
                        };
                        rows.push(self.paint(AMBER, label(hint)));
                    }
                    for hint in self.payload_hints(world, it.kind, blast.radius) {
                        rows.push(self.paint(AMBER, label(&hint)));
                    }
                    if blast.fragment_range > 0 {
                        rows.push(self.paint(
                            DANGER,
                            label(&format!(
                                "{} {}",
                                tr("파편 사거리", "Fragment range"),
                                blast.fragment_range
                            )),
                        ));
                    }
                }
            }
        } else if let Some(turret) = &sight.turret {
            if turret.group {
                rows.push(label(&format!(
                    "{} {}",
                    tr("터렛", "Turrets"),
                    turret.turrets
                )));
            }
            if let Some(gun) = &turret.gun {
                rows.push(self.paint(PALE, label(&turret_name(self.language, game, gun.gun))));
                if let Some(ammo) = gun.ammo {
                    let name = turret_name(self.language, game, ammo);
                    rows.push(label(&format!("{name} {}", gun.rounds)));
                }
            }
        } else if let Some(gun) = world.wielded_ranged() {
            // Integrated weapons use id zero for their mode, but have no
            // physical instance with fitted parts or a condition to inspect.
            let firing_id = world.firing_weapon_id().filter(|&id| id != 0);
            let name = self.name_of(game, firing_id, gun.weapon);
            rows.push(self.paint(PALE, name.fit(width)));
            let mut ammo = self.ammo_text(world, &gun, false);
            if let Some(id) = firing_id {
                if let Some(aux) = world.selected_auxiliary(id) {
                    let aux_name = self.name_of(game, Some(aux.mod_id), aux.kind);
                    ammo = format!(
                        "{} {}/{}",
                        aux_name.fit(width.saturating_sub(8)),
                        aux.rounds,
                        aux.capacity
                    );
                } else if let Some(mode) = world.fire_mode(id) {
                    if let Some(stats) = world.fitted_gun_stats(id) {
                        if let Some(&count) = stats.modes.get(mode) {
                            if count > 1 || stats.modes.len() > 1 {
                                let label_mode =
                                    crate::view::snapshot::fire_mode_label(self.language, mode);
                                ammo.push_str(&format!("  {label_mode} ×{count}"));
                            }
                        }
                    }
                }
            } else if let Some(mode) = world.wielded_fire_mode() {
                if let Some(count) = world
                    .map()
                    .catalog()
                    .gun_stats(gun.weapon)
                    .and_then(|g| g.modes.get(mode))
                {
                    let label_mode = crate::view::snapshot::fire_mode_label(self.language, mode);
                    ammo.push_str(&format!("  {label_mode} ×{count}"));
                }
            }
            rows.push(label(&ammo));
            let mut recoil = format!("{} {}", tr("반동", "Recoil"), world.target_recoil(target));
            if let Some(state) = firing_id.and_then(|id| world.gun_condition(id)) {
                if state.spent {
                    recoil.push_str(tr("  탄피 +50", "  Cycle +50"));
                } else if state.dirt > 0 {
                    recoil.push_str(&format!("  {} {}", tr("오염", "Dirt"), state.dirt));
                }
            }
            rows.push(label(&recoil));
        }
        match &sight.preview {
            Ok(preview) => {
                rows.push(label(&format!(
                    "{} {}/{}",
                    tr("거리", "Range"),
                    preview.distance,
                    preview.range
                )));
                if !sight.reach {
                    rows.push(label(&format!(
                        "{} {}",
                        tr("분산", "Dispersion"),
                        preview.dispersion
                    )));
                }
                if !throw && !sight.reach && sight.turret.is_none() {
                    rows.push(if preview.aim_cost == 0 {
                        self.paint(MINT, tr("조준 완료", "Fully aimed"))
                    } else {
                        label(&format!(
                            "+ {} {}s",
                            tr("조준", "Aim"),
                            time(preview.aim_cost)
                        ))
                    });
                }
                let action = if sight.reach {
                    tr("공격", "Attack")
                } else if throw {
                    tr("던지기", "Throw")
                } else {
                    tr("발사", "Fire")
                };
                let count = if preview.shots > 1 {
                    format!(" ×{}", preview.shots)
                } else {
                    String::new()
                };
                rows.push(label(&format!(
                    ". {action}{count} {}s",
                    time(preview.move_cost)
                )));
                let at = |ko, en, point: Point| {
                    label(&format!("{} {},{}", tr(ko, en), point.x, point.y))
                };
                let cover = preview.cover_at.filter(|&point| {
                    preview.blocked_at.is_none()
                        && !matches!(sight.line.stop, Some(ShotStop::Corner { .. }))
                        && (!world.senses_enabled() || world.can_see(point))
                });
                rows.push(if let Some(meets) = sight.line.meets {
                    let row = if meets.resident {
                        at("! 사선에 주민", "! Resident", meets.at)
                    } else {
                        at("! 사선에 생물", "! In the way", meets.at)
                    };
                    self.paint(AMBER, row)
                } else if let Some(point) = cover {
                    self.paint(AMBER, at("엄폐물", "Cover", point))
                } else {
                    match sight.line.stop {
                        Some(ShotStop::Corner { behind, .. }) => {
                            self.paint(DANGER, at("× 차량 모서리", "× Car corner", behind))
                        }
                        Some(ShotStop::Obstacle(point)) => {
                            self.paint(DANGER, at("× 장애물", "× Blocked", point))
                        }
                        stop if stop == Some(ShotStop::Hidden)
                            || world.senses_enabled()
                                && sight.path.iter().any(|&p| !world.can_see(p)) =>
                        {
                            self.paint(AMBER, tr("사선 미확인", "Line uncertain"))
                        }
                        _ => self.paint(MINT, tr("사선 확보", "Clear line")),
                    }
                });
            }
            Err(reason) => {
                if let Some(gun) = sight.turret.as_ref().and_then(|t| t.gun.as_ref()) {
                    rows.push(label(&format!(
                        "{} {}",
                        tr("최대 거리", "Max range"),
                        gun.range
                    )));
                } else if *reason == Outcome::OutOfRange {
                    let range = match sight.thrown {
                        _ if sight.reach => Some(u16::from(world.reach())),
                        Some(id) => world.throw_range(id),
                        None => world.wielded_ranged().map(|gun| gun.range),
                    };
                    if let Some(range) = range {
                        rows.push(label(&format!("{} {range}", tr("최대 거리", "Max range"))));
                    }
                }
                if !throw && !sight.reach && sight.turret.is_none() {
                    if let Some(raw) = world.reload_cost() {
                        rows.push(label(&format!(
                            ": {} {}s",
                            tr("재장전", "Reload"),
                            time(raw)
                        )));
                    }
                }
            }
        }
        // Never reveal a creature behind an opaque tile through the sight.
        if let Some(off) = sight.offset {
            match world.reach_target_offset(off) {
                Some(crt_core::EdgeSubject::Monster { monster, .. }) => {
                    let (symbol, tint, name) = self.live_monster(game, monster);
                    rows.push(self.paint(tint, label(&format!("{symbol} {name}"))));
                    rows.push(format!("HP {}", monster.hp));
                }
                Some(crt_core::EdgeSubject::Resident(npc)) => {
                    let name = self.language.resident_name(world, &npc.name);
                    let (tint, name) = if npc.hostile {
                        (DANGER, name.to_owned())
                    } else {
                        (AMBER, format!("! {name}"))
                    };
                    rows.push(self.paint(tint, label(&name)));
                    rows.push(format!("HP {}", npc.hp));
                }
                None if world
                    .reach_neighbor_at(off)
                    .is_some_and(|(id, at)| !world.parked_square_seen(&id, at)) =>
                {
                    rows.push(self.paint(DIM, tr("보이지 않음", "Out of sight")));
                }
                None => {}
            }
        } else if let Some(monster) = world
            .monsters()
            .iter()
            .find(|monster| monster.position == target && world.can_see_monster(monster))
        {
            let (symbol, tint, name) = self.live_monster(game, monster);
            rows.push(self.paint(tint, label(&format!("{symbol} {name}"))));
            rows.push(format!("HP {}", monster.hp));
        } else if let Some(npc) = world.npc_at(target).filter(|_| world.can_see(target)) {
            let name = self.language.resident_name(world, &npc.name);
            let (tint, name) = if npc.hostile {
                (DANGER, name.to_owned())
            } else {
                (AMBER, format!("! {name}"))
            };
            rows.push(self.paint(tint, label(&name)));
            rows.push(format!("HP {}", npc.hp));
        } else if target == world.player() {
            rows.push(self.paint(AMBER, tr("@ 생존자", "@ You")));
        } else if !world.can_see(target) {
            rows.push(self.paint(DIM, tr("보이지 않음", "Out of sight")));
        }
        rows.push(self.health(game));
        if game.in_sector() || world.shows_exact_time() {
            let (clock, moves) = if game.encounter.is_some() || game.campaign.is_some() {
                (tr("경과", "Elapsed"), world.elapsed_moves())
            } else {
                (tr("남은 시간", "Time left"), game.remaining())
            };
            rows.push(label(&format!("{clock} {}s", seconds(moves))));
        }
        rows
    }

    pub(super) fn aim_hint(&self, world: &World, sight: &Sight) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        if let Some(turret) = &sight.turret {
            if let Some(fault) = turret.fault {
                let text = if turret.group && fault == TurretFault::OutOfRange {
                    tr(
                        "어느 포탑도 닿지 않음 · 조준 시간은 듦",
                        "No turret reaches · aiming takes time",
                    )
                    .to_owned()
                } else {
                    turret_fault(self.language, fault, false)
                };
                return self.paint(DANGER, format!("  {text}"));
            }
        }
        let lines = sight
            .turret
            .as_ref()
            .map(|turret| self.turret_lines(turret.lines));
        match (&sight.preview, lines) {
            (Err(outcome), _) => {
                self.paint(DANGER, format!("  {}", self.shot_error(world, *outcome)))
            }
            (Ok(_), Some(lines)) => self.paint(
                WATER,
                format!("{}   {lines}", tr("  X 조준점", "  X target")),
            ),
            (Ok(_), None) => self.paint(
                WATER,
                tr(
                    "  X 조준점   • 예상 경로   × 장애물",
                    "  X target   • flight path   × obstacle",
                ),
            ),
        }
    }

    /// The key over the turrets, in the words of BN.
    fn turret_lines(&self, shown: bool) -> &'static str {
        let (ko, en) = if shown {
            ("[t] 사격 경로 숨기기", "[t] Hide lines of fire")
        } else {
            ("[t] 사격 경로 보이기", "[t] Show lines of fire")
        };
        self.language.text(ko, en)
    }

    pub(super) fn aim_keys(&self, cursor: AimCursor, world: &World) -> [String; 2] {
        let tr = |ko, en| self.language.text(ko, en);
        let controls = if cursor.reach {
            tr(
                " WASD/방향키 이동   [ ] 적 선택   . / Enter 공격",
                " WASD/arrows cursor   [ ] target   . / Enter attack",
            )
        } else if cursor.thrown.is_some() {
            tr(
                " WASD/방향키 이동   [ ] 적 선택   . / Enter 투척",
                " WASD/arrows cursor   [ ] target   . / Enter throw",
            )
        } else {
            tr(
                " WASD/방향키 이동  [ ] 적 선택  + 조준  . / Enter 발사",
                " WASD/arrows cursor  [ ] target  + aim  . / Enter fire",
            )
        };
        let shortcuts = if !cursor.shoots() {
            tr(
                " * / Esc 취소   P 저장   R 재시작   Q 종료",
                " * / Esc cancel   P save   R restart   Q quit",
            )
        } else if world.can_cycle_fire_mode() {
            tr(
                " * 취소 M 사격 모드 : 장전 - 해제 P 저장 R 재시작 Q 종료",
                " * cancel M mode : load - unload P save R reset Q quit",
            )
        } else {
            tr(
                " * / Esc 취소  : 장전  - 해제  P 저장 R 재시작 Q 종료",
                " * / Esc cancel  : load  - unload  P save R reset Q quit",
            )
        };
        [controls.into(), shortcuts.into()]
    }
}

/// The attacks that the line for a shot looks at. Where monsters fight each
/// other, a gun or turret that hit another monster is not the survivor's shot.
fn shooters<'a>(
    attacks: impl Iterator<Item = &'a AttackReport>,
    fights: bool,
) -> impl Iterator<Item = &'a AttackReport> {
    attacks.filter(move |a| !fights || a.attacker == Combatant::Player)
}

/// The Korean and English line for what a shot or throw did. A graded
/// campaign looks only at the player's own attacks, because the log also holds
/// what the monsters did in answer.
#[cfg(test)]
fn result_text<'a>(
    attacks: impl Iterator<Item = &'a AttackReport>,
    graded: bool,
    grazed: bool,
    thrown: bool,
) -> (&'static str, &'static str) {
    result_text_seen(attacks, graded, grazed, thrown, |_| true)
}

fn result_text_seen<'a>(
    attacks: impl Iterator<Item = &'a AttackReport>,
    graded: bool,
    grazed: bool,
    thrown: bool,
    seen: impl Fn(&AttackReport) -> bool,
) -> (&'static str, &'static str) {
    let (mut hit, mut seen_hit, mut missed, mut dodged) = (false, false, false, false);
    for attack in attacks.filter(|a| {
        a.source == AttackSource::Projectile
            && (!graded || a.attacker == Combatant::Player && a.spell.is_none())
    }) {
        let struck = matches!(attack.result, HitResult::Hit | HitResult::Critical);
        let visible = seen(attack);
        if struck
            && attack.attacker == Combatant::Player
            && matches!(attack.defender, Combatant::Resident(_))
        {
            return ("주민이 맞았습니다.", "You hit a resident.");
        }
        if graded && visible && attack.result == HitResult::Critical {
            return if thrown {
                ("투척 치명타!", "Critical throw!")
            } else {
                ("사격 치명타!", "Critical shot!")
            };
        }
        if struck {
            hit = true;
            seen_hit |= visible;
        } else {
            missed = true;
            dodged |= matches!(attack.result, HitResult::Dodge);
        }
    }
    if hit {
        return match (thrown, seen_hit && graded && grazed) {
            (true, true) => ("투척이 스쳤습니다.", "Grazing throw."),
            (false, true) => ("사격이 스쳤습니다.", "Grazing shot."),
            (true, false) => ("투척 명중", "Throw hit."),
            (false, false) => ("사격 명중", "Shot hit."),
        };
    }
    if dodged {
        return ("적이 피했습니다.", "Target dodged.");
    }
    match (thrown, missed) {
        (true, true) => ("투척 빗나감", "Throw missed."),
        (false, true) => ("사격 빗나감", "Shot missed."),
        (true, false) => ("던졌습니다.", "Threw the item."),
        (false, false) => ("발사했습니다.", "Fired."),
    }
}

#[cfg(test)]
mod tests;
