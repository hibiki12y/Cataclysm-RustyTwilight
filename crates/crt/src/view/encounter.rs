//! Populated BN maps can be explored alone or entered from the timed valley.
use crt_core::{
    community::{Npc, ResidentMood},
    Item, Monster, MonsterAttitude, Point, World, ZombieKind,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{
    fit_name, flames::on_fire, grams, seconds, valley::offset, Guide, View, AMBER, DANGER, DIM,
    MINT, PALE, RUST, SIDEBAR_COLS, WATER,
};
use crate::controls::Session;
use crate::mission::{Mission, Phase};

/// The nearest monster or hostile resident in view, for the sidebar.
struct Threat {
    at: Point,
    tint: u8,
    glyph: char,
    name: String,
    state: String,
}

impl Threat {
    /// The sign and the name. The tail stays when the name is cut.
    fn title(&self, tail: &str) -> String {
        let room = usize::from(SIDEBAR_COLS).saturating_sub(2 + tail.width());
        format!("{} {}{tail}", self.glyph, fit_name(&self.name, room))
    }
}

impl View {
    /// A target's definition outlives its map occupant, including on the killing blow.
    pub(super) fn enemy<'a>(&self, game: &'a Mission, kind: ZombieKind) -> (char, u8, &'a str) {
        match kind {
            ZombieKind::Basic => (
                'Z',
                DANGER,
                self.language
                    .lookup_inline("zombie", None, Some(1))
                    .unwrap_or_else(|| self.language.text("좀비", "Zombie")),
            ),
            ZombieKind::Decayed => (
                'z',
                RUST,
                self.language
                    .lookup_inline("decayed zombie", None, Some(1))
                    .unwrap_or_else(|| self.language.text("부패한 좀비", "Decayed zombie")),
            ),
            ZombieKind::Tough => (
                'B',
                197,
                self.language
                    .lookup_inline("tough zombie", None, Some(1))
                    .unwrap_or_else(|| self.language.text("강인한 좀비", "Tough zombie")),
            ),
            ZombieKind::Dynamic(_) => {
                let def = game
                    .world
                    .monster_definition(kind)
                    .expect("spawned monster");
                let name = self.language.monster_name(def);
                // Reserve @ for the survivor, including on monochrome terminals.
                let glyph = def
                    .symbol
                    .chars()
                    .find(|&c| c.width() == Some(1) && !c.is_whitespace() && c != '@')
                    .unwrap_or('M');
                (glyph, DANGER, name)
            }
        }
    }

    pub(super) fn reaction(&self, mood: MonsterAttitude) -> (u8, &'static str) {
        let tr = |ko, en| self.language.text(ko, en);
        match mood {
            MonsterAttitude::Attack => (DANGER, tr("공격", "Attack")),
            MonsterAttitude::Follow => (AMBER, tr("추적", "Follow")),
            MonsterAttitude::Flee => (WATER, tr("도주", "Flee")),
            MonsterAttitude::Ignore => (PALE, tr("무시", "Ignore")),
            MonsterAttitude::Friend => (MINT, tr("우호", "Friend")),
        }
    }

    pub(super) fn live_monster<'a>(
        &self,
        game: &'a Mission,
        monster: &'a Monster,
    ) -> (char, u8, &'a str) {
        let (symbol, tint, name) = self.enemy(game, monster.kind);
        let color = if monster.definition.is_some() {
            self.reaction(monster.attitude(game.world.player())).0
        } else {
            tint
        };
        (
            symbol,
            color,
            game.world.pet_display_name(monster).unwrap_or(name),
        )
    }

    pub(super) fn encounter_gear(&self, game: &Mission, cols: u16) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let hand = world
            .weapon()
            .map(|kind| self.name_of(game, world.weapon_instance(), kind));
        let keys = tr(
            "  [,] 줍기   [;] 장착·내려놓기   ",
            "  [,] Take   [;] Equip / drop   ",
        );
        let room = usize::from(cols).saturating_sub(keys.width());
        let weapon = hand.map_or_else(
            || fit_name(tr("비무장", "Unarmed"), room),
            |name| name.fit(room),
        );
        format!("{}{}", self.paint(PALE, keys), self.paint(WATER, weapon))
    }

    fn monster_threat(&self, game: &Mission, monster: &Monster) -> Threat {
        let (glyph, _, name) = self.live_monster(game, monster);
        let (tint, mood) = self.reaction(monster.attitude(game.world.player()));
        let mood = if monster.is_docile() {
            self.language.text("온순", "Docile")
        } else {
            mood
        };
        let state = if on_fire(&game.world, monster) {
            let fire = self.language.text("불붙음", "On fire");
            fit_name(
                &format!("{mood}  HP {}  {fire}", monster.hp),
                usize::from(SIDEBAR_COLS),
            )
        } else {
            format!("{mood}   HP {}", monster.hp)
        };
        Threat {
            at: monster.position,
            tint,
            glyph,
            name: name.to_owned(),
            state,
        }
    }

    /// A resident who attacks the survivor, with the sign of the map.
    fn resident_threat(&self, world: &World, npc: &Npc) -> Threat {
        let state = match world.resident_mood(npc.id) {
            Some(ResidentMood::Fleeing(_)) => self.language.text("도망침", "Fleeing"),
            _ => self.language.text("적대적", "Hostile"),
        };
        Threat {
            at: npc.position,
            tint: DANGER,
            glyph: 'X',
            name: npc.name.clone(),
            state: format!("{state}   HP {}", npc.hp),
        }
    }

    pub(super) fn encounter_sidebar(
        &self,
        session: &Session,
        (monsters, foes): (&[&Monster], &[&Npc]),
        guide: Option<&Guide>,
        exits: &[super::campaign::Exit],
    ) -> Vec<String> {
        let game = &session.mission;
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let here = world.player();
        let mut labels = if game.campaign.is_some() {
            self.campaign_sidebar(session, exits, guide)
        } else if game.in_sector() {
            let gate = game.sector_gate().expect("active sector");
            let mut labels = self.clock(
                game,
                &format!("< {}  ({},{})", tr("귀환점", "Exit"), gate.x, gate.y),
            );
            let battery = if let Some(p) = game.sector_battery {
                format!("{} ({},{})", tr("전지", "Cell"), p.x, p.y)
            } else {
                format!(
                    "{} ×{}",
                    tr("배터리", "Battery"),
                    world.count(Item::Battery)
                )
            };
            labels.push(format!("@ {},{}  * {battery}", here.x, here.y));
            if !game.phase.finished() {
                labels.push(
                    if game
                        .sector_battery
                        .is_some_and(|p| world.can_access_items(p))
                    {
                        self.paint(AMBER, tr("[,] 배터리 줍기", "[,] Pick up battery"))
                    } else if here == gate && game.sector_battery.is_none() {
                        self.paint(MINT, tr("< 대피소로 귀환", "< Return to shelter"))
                    } else if let Some(plan) = guide {
                        self.paint(MINT, plan.hint(game, self.language))
                    } else if game.sector_battery.is_some() {
                        tr("G  배터리 경로", "G  Route to battery").into()
                    } else {
                        tr("G  귀환 경로", "G  Route to exit").into()
                    },
                );
            }
            labels
        } else {
            let elapsed = seconds(world.elapsed_moves());
            vec![
                self.paint(RUST, format!("{}  {elapsed} s", tr("경과", "Elapsed"))),
                format!("@ {}  ({}, {})", tr("생존자", "You"), here.x, here.y),
            ]
        };
        labels.extend([
            self.health(game),
            self.stamina(game, world.survivor().expect("encounter survivor")),
            self.paint(WATER, self.combat_stats(game)),
            self.held_gun(game).unwrap_or_else(|| {
                let (cost, reach) = (world.stamina_cost(), world.reach());
                let range = tr("거리", "Reach");
                let strike = format!("{} -{cost}  / {range} {reach}", tr("공격당", "Per hit"));
                // Something as heavy as an engine can be in the hands.
                match strike.width() > usize::from(SIDEBAR_COLS) {
                    true => format!("-{cost}/{} / {range} {reach}", tr("타", "hit")),
                    false => strike,
                }
            }),
            if crate::controls::CommunityMenu::neighbors(world)
                .next()
                .is_some()
            {
                self.paint(MINT, tr("N  \" 대화", "N  \" talk"))
            } else {
                format!(
                    "{} × {}   {}",
                    tr("! 붕대", "! Bandages"),
                    world.count(Item::Bandage),
                    tr("& 묶음", "& Pile")
                )
            },
        ]);
        if let Some(part) = world.last_hit_part() {
            let part = self.language.body_part(part);
            let blocked = world.last_hit_blocked();
            labels.push(self.paint(
                if blocked > 0 { WATER } else { DANGER },
                format!(
                    "{} {part}  {} {blocked}",
                    tr("피격", "Last"),
                    tr("막기", "Block")
                ),
            ));
        } else if game.encounter.is_some() {
            labels.push(String::new());
        }
        if game.phase == Phase::TimedOut {
            labels.push(self.paint(DANGER, tr("시간 초과  R 재시작", "Time up  R restart")));
        } else if game.phase.finished() {
            labels.push(self.paint(DANGER, tr("사망  R 재시작", "Dead  R restart")));
        } else {
            let far = |p: Point| here.x.abs_diff(p.x).max(here.y.abs_diff(p.y));
            let monster = monsters.iter().min_by_key(|m| far(m.position));
            let resident = foes.iter().min_by_key(|n| far(n.position));
            let mut threats: Vec<_> = monster
                .map(|m| self.monster_threat(game, m))
                .into_iter()
                .chain(resident.map(|n| self.resident_threat(world, n)))
                .collect();
            threats.sort_by_key(|t| far(t.at));
            if let [threat] = &threats[..] {
                if game.encounter.is_some() {
                    labels.push(self.paint(DIM, tr("가까운 몬스터", "Nearest in view")));
                }
                let direction = offset(self.language, here, threat.at);
                labels.extend([
                    self.paint(threat.tint, threat.title("")),
                    self.paint(threat.tint, &threat.state),
                    format!("{direction}  ({},{})", threat.at.x, threat.at.y),
                ]);
            }
            // A low terminal cuts this column. Name both before the details.
            if let [_, _] = &threats[..] {
                labels.extend(threats.iter().map(|threat| {
                    let direction = offset(self.language, here, threat.at);
                    self.paint(threat.tint, threat.title(&format!("  {direction}")))
                }));
                labels.extend(threats.iter().map(|threat| {
                    let text = format!("{} {}", threat.glyph, threat.state);
                    self.paint(threat.tint, fit_name(&text, usize::from(SIDEBAR_COLS)))
                }));
            }
            if threats.is_empty() {
                labels.push(self.paint(DIM, tr("보이는 몬스터 없음", "No monsters in view")));
            }
        }
        let unplaced = world.unplaced_monsters();
        // On the ground of a region, BN drops what a map extra crowds out without a word.
        let region =
            game.region_kind() != crt_core::overmap::RegionKind::Valley && world.elevation() == 0;
        if unplaced > 0 && !region {
            labels.push(self.paint(AMBER, format!("{} {unplaced}", tr("미배치", "Unplaced"))));
        }
        labels
    }

    /// List actual carried copies in placement order. A separate paged menu lets
    /// the player inspect all physical ids even when a pile exceeds this screen.
    pub(super) fn encounter_inventory(&self, game: &Mission, cols: u16, rows: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let profile = world.survivor().expect("encounter survivor");
        let pos = world.player();
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width)));
        let load = world.load();
        let header = if !game.in_sector() && !world.shows_exact_time() {
            format!(
                "{}   @ ({},{})   {}",
                tr("소지품", "INVENTORY"),
                pos.x,
                pos.y,
                tr("일시 정지", "PAUSED")
            )
        } else {
            format!(
                "{}   @ ({},{})   {} {}s   {}",
                tr("소지품", "INVENTORY"),
                pos.x,
                pos.y,
                if game.in_sector() {
                    tr("남은 시간", "Time left")
                } else {
                    tr("경과", "Elapsed")
                },
                seconds(if game.in_sector() {
                    game.remaining()
                } else {
                    world.elapsed_moves()
                }),
                tr("일시 정지", "PAUSED")
            )
        };
        let mut lines = vec![
            self.paint(RUST, line(&header)),
            format!("  {}    {}", self.health(game), self.combat_stats(game)),
            format!(
                "  {}   {} {}   {} {}   {} {}",
                self.stamina(game, profile),
                tr("힘", "STR"),
                profile.strength,
                tr("민첩", "DEX"),
                profile.dexterity,
                tr("근접전투", "Melee"),
                profile.melee
            ),
            self.paint(
                WATER,
                line(&if load.storage_ml == 0 {
                    format!(
                        "{} / {} g    {} {} ml ({})    {} {}",
                        grams(load.weight_mg),
                        load.capacity_mg / 1000,
                        tr("부피", "Vol"),
                        load.volume_ml,
                        tr("수납 의류 없음", "no storage worn"),
                        tr("속도", "Speed"),
                        world.speed()
                    )
                } else {
                    format!(
                        "{} / {} g    {} / {} ml    {} {}",
                        grams(load.weight_mg),
                        load.capacity_mg / 1000,
                        load.volume_ml,
                        load.storage_ml,
                        tr("속도", "Speed"),
                        world.speed()
                    )
                }),
            ),
            rule.clone(),
        ];
        if world.injuries().is_some() {
            lines.push(self.injury_summary(game, cols));
            if !game.phase.finished() {
                lines.push(line(tr("F  부위별 치료", "F  Treat wounds")));
            }
        }
        if let Some(needs) = world.needs() {
            lines.extend(self.needs_inventory(needs, world, width));
        }
        let mut carried_vec: Vec<_> = world
            .instances()
            .filter(|it| it.position.is_none())
            .collect();
        if let Some(wielded) = world.weapon_instance() {
            if let Some(pos) = carried_vec.iter().position(|it| it.id == wielded) {
                let gun = carried_vec.remove(pos);
                carried_vec.insert(0, gun);
            }
        }
        let mut carried = carried_vec.into_iter().peekable();
        if carried.peek().is_none() {
            lines.push(line(tr("소지품이 없습니다.", "Nothing carried.")));
        }
        let room = usize::from(rows).saturating_sub(3 + lines.len() + 3);
        for it in carried.by_ref().take(room) {
            let glyph = self.item(game, it.kind).0;
            let name = self.instance_name(game, it);
            let prefix = format!("#{:<3}  {glyph} ", it.id);
            let quantity = self.item_quantity(game, it);
            let worn = if it.equipped {
                tr("  장착 중", "  Equipped")
            } else {
                ""
            };
            let tail = format!("  {quantity}{worn}");
            let label = name.fit(width.saturating_sub(prefix.width() + tail.width()));
            lines.push(self.paint(
                if it.equipped { MINT } else { PALE },
                line(&format!("{prefix}{label}{tail}")),
            ));
        }
        lines.push(rule);
        let more = if carried.peek().is_some() {
            tr(
                "…  [;] 전체 목록과 상세 정보",
                "…  [;] Full list and details",
            )
        } else {
            tr("[;] 상세 정보·장착·내려놓기", "[;] Details, equip or drop")
        };
        lines.push(self.paint(AMBER, line(more)));
        lines.push(line(tr(
            "I/Esc 닫기  , 주변  P 저장  R 재시작  Q 종료",
            "I/Esc back  , nearby  P save  R restart  Q quit",
        )));
        lines
    }
}
