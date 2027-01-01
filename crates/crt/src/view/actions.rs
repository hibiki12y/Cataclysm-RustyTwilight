//! The terminal chooser and graphical sidebar send the same keys as replay.
use super::{panels, Language, Mode, Session};
use crate::{
    client::Command,
    controls::{Answer, GearChoice},
    translate::format_printf,
};
use crt_core::{overmap::Vertical, PickupGear, Scan, ShotAim};
use serde::Serialize;

/// A button. `key` is the shortcut to print on it, and `pick` is what to
/// send. An action that opens a list by its id has no key.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ActionItem {
    pub key: Option<char>,
    pub label: String,
    pub pick: Command,
}

/// An answer to the question of a pickup that does not fit.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct PickupAnswer {
    pub key: char,
    pub label: String,
    /// What it costs to put the weapon away.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moves: Option<String>,
    pub enabled: bool,
}

/// The keys that go down and up a stair.
pub(crate) const STAIR_KEYS: [char; 2] = ['[', ']'];

/// Whether the same letter in the other case does something else here, as g
/// and G do when BN pours a liquid.
pub(crate) fn has_twin(key: char, all: &[ActionItem]) -> bool {
    all.iter()
        .filter_map(|item| item.key)
        .any(|other| other != key && other.eq_ignore_ascii_case(&key))
}

/// The letter that the player reads. Capitals, except beside such a twin.
pub(crate) fn key_name(key: char, all: &[ActionItem]) -> char {
    match has_twin(key, all) {
        true => key,
        false => key.to_ascii_uppercase(),
    }
}

impl Language {
    pub(crate) fn direction_commands(self) -> [(crt_core::Direction, &'static str); 8] {
        use crt_core::Direction::*;
        let tr = |ko, en| self.text(ko, en);
        [
            (NorthWest, tr("북서쪽", "Northwest")),
            (North, tr("북쪽", "North")),
            (NorthEast, tr("북동쪽", "Northeast")),
            (West, tr("서쪽", "West")),
            (East, tr("동쪽", "East")),
            (SouthWest, tr("남서쪽", "Southwest")),
            (South, tr("남쪽", "South")),
            (SouthEast, tr("남동쪽", "Southeast")),
        ]
    }

    pub(super) fn field_action(self, mission: &crate::mission::Mission<'_>) -> &'static str {
        match mission.cat_action() {
            Some((_, _, true)) => self.text("고양이 방생", "Release cat"),
            Some((_, _, false)) => self.text("고양이 포획", "Cage cat"),
            None => self.text("현장 행동", "Field action"),
        }
    }

    /// Every answer to the open question of a pickup, also the impossible
    /// ones, which BN shows in grey.
    pub(crate) fn pickup_answers(self, game: &Session) -> Vec<PickupAnswer> {
        let question = game.menu.pickup.as_ref().and_then(|p| p.overflow);
        let Some((choice, id)) = question.zip(game.menu.id) else {
            return Vec::new();
        };
        let world = &game.mission.world;
        let view = super::View {
            language: self,
            color: false,
        };
        let name = |id| {
            let it = world.instance(id).or_else(|| world.cargo_item(id));
            let it = it.expect("checked pickup item");
            view.listed_name(&game.mission, it).to_string()
        };
        let printf = |ko, en, names: &[&str]| format_printf(self.text(ko, en), names);
        let target = choice.target_name(name(id));
        let held = choice.held.map(name).unwrap_or_default();
        let spills = choice.held.is_some_and(|id| world.stow_spills(id));
        let label = |answer| match answer {
            Answer::Gear(PickupGear::Wear) => printf("%s 착용", "Wear %s", &[&target]),
            Answer::Dispose => printf(
                "%1$s 처리 후 %2$s 손에 들기",
                "Dispose of %1$s and wield %2$s",
                &[&held, &target],
            ),
            Answer::Gear(PickupGear::Wield | PickupGear::Hold) => {
                printf("%s 손에 들기", "Wield %s", &[&target])
            }
            Answer::Gear(PickupGear::Use) => printf("%s 사용", "Use %s", &[&target]),
            Answer::Alone => printf(
                "%s(을)를 줍는다. 내용물은 빼고.",
                "Pick up just %s, without contents",
                &[&target],
            ),
            Answer::Gear(PickupGear::Spill) => {
                let inside = world.first_content(id).expect("filled bucket");
                let data = world.map().catalog();
                let inside = self.item_name_by_id(data, world.item_id(inside));
                printf(
                    "%1$s(을)를 버리고, %2$s(을)를 줍는다.",
                    "Spill %1$s, then pick up %2$s",
                    &[inside, &target],
                )
            }
            Answer::Gear(PickupGear::StowAndWield) if spills => printf(
                "내용물을 비우고 소지품에 넣기",
                "Spill contents and store in inventory",
                &[],
            ),
            Answer::Gear(PickupGear::StowAndWield) => {
                printf("소지품에 넣기", "Store in inventory", &[])
            }
            Answer::Gear(PickupGear::DropAndWield) => printf("물건 버리기", "Drop item", &[]),
            Answer::Gear(PickupGear::WearAndWield) if spills => printf(
                "내용물을 비우고 장비하기",
                "Spill contents and wear item",
                &[],
            ),
            Answer::Gear(PickupGear::WearAndWield) => printf("착용하기", "Wear item", &[]),
            Answer::Gear(PickupGear::HolsterAndWield(id)) => {
                printf("%s에 넣기", "Store in %s", &[&name(id)])
            }
        };
        let moves = |row: &GearChoice| {
            let Answer::Gear(gear) = row.answer else {
                return None;
            };
            if !(choice.disposing && row.enabled) {
                return None;
            }
            let moves = world.disposal_moves(gear)?;
            let time = super::seconds(world.elapsed_cost(moves).into());
            Some(format!("{time}{} ({moves})", self.text("초", "s")))
        };
        let rows = choice.choices(world, id).into_iter();
        rows.map(|row| PickupAnswer {
            key: row.key,
            label: label(row.answer),
            moves: moves(&row),
            enabled: row.enabled,
        })
        .collect()
    }

    /// Everything that F1 and the sidebar offer now: the actions of the open
    /// screen, or the ways into every screen and every list and the restart.
    pub(crate) fn choices(self, game: &Session) -> Vec<ActionItem> {
        if game.text_field().is_none() && game.map_cursor().is_none() && game.mode == Mode::Panel {
            let panel = panels::current(game, self);
            return self.choices_with(game, panel.as_ref());
        }
        self.choices_with(game, None)
    }

    /// Variant that reuses an already-prepared open list from `Snapshot::new`.
    pub(crate) fn choices_with(
        self,
        game: &Session,
        panel: Option<&panels::ListPanel>,
    ) -> Vec<ActionItem> {
        let item = |key, label: &str, pick| ActionItem {
            key,
            label: label.to_owned(),
            pick,
        };
        let confirm = |key, label| vec![item(None, label, Command::Key { key })];
        if game.text_field().is_some() || game.community.trade_query().is_some() {
            return confirm('\n', self.text("입력 완료", "Finish text"));
        }
        if game.choosing_adjacent() {
            let mut choices: Vec<_> = self
                .direction_commands()
                .into_iter()
                .map(|(dir, label)| {
                    let key = crate::controls::step_key(dir);
                    item(Some(key), label, Command::Key { key })
                })
                .collect();
            if game
                .panel()
                .is_some_and(|m| !matches!(m.id.as_str(), "peek" | "jump"))
            {
                choices.insert(
                    4,
                    item(
                        Some('5'),
                        self.text("현재 칸", "Here"),
                        Command::Key { key: '5' },
                    ),
                );
            }
            return choices;
        }
        if game.map_cursor().is_some() {
            return confirm('.', self.text("이 칸 선택", "Choose this square"));
        }
        if game.mode == Mode::Panel {
            return panel.map_or(Vec::new(), |list| list.actions.clone());
        }
        if let Some(choice) = game.menu.pickup.as_ref().and_then(|p| p.overflow) {
            let id = game.menu.id.expect("capacity question");
            let rows = self.pickup_answers(game).into_iter();
            return rows
                .filter(|row| row.enabled)
                .map(|row| {
                    let id = format!("pickup/{}", choice.command(id, row.key));
                    item(Some(row.key), &row.label, Command::Action { id })
                })
                .collect();
        }
        let (current, keys) = self.actions(game);
        // A seated survivor has the driving actions in place of the main list.
        // Only that list of an open screen offers the vehicle (`$`), and the
        // lists, which include the devices of the vehicle, stay in reach.
        // These two answer the warning of the safe mode first.
        let warned = game.safe_mode_warns();
        let free = |key| !(warned && matches!(key, '!' | '\''));
        let seated = current && keys.iter().any(|&(key, _)| key == '$');
        let keys = keys.into_iter().map(|(key, label)| {
            let pick = if game.menu.detail_cursor().is_some() && matches!(key, 'r' | 'R') {
                Command::Press {
                    key: crate::client::Input::Char(key),
                }
            } else if current {
                Command::Key { key }
            } else {
                Command::Open { key }
            };
            // BN shows the two directions of stairs. Keep the native
            // command in the button so it also works on a blocked landing.
            let key = match key {
                'z' if current && game.mode == Mode::Aim => 'a',
                '!' if current && game.homestead.browsing() => 'r',
                '[' if (!current || seated) && game.mission.scenario_world() => '>',
                ']' if (!current || seated) && game.mission.scenario_world() => '<',
                _ => key,
            };
            item(Some(key).filter(|&key| current || free(key)), label, pick)
        });
        let lists = game.lists().filter(|_| !current || seated).map(|def| {
            let (ko, en) = def.label;
            let id = def.id.into();
            let key = if def.id == "chat" { Some('C') } else { def.key };
            let key = key.filter(|&key| free(key));
            item(key, self.text(ko, en), Command::Panel { id })
        });
        // The key means this in every screen. The button is on the main list.
        let restart = (!current).then(|| {
            let label = self.text("다시 시작", "Restart");
            item(Some('r'), label, Command::Restart {})
        });
        keys.chain(lists).chain(restart).collect()
    }

    pub(crate) fn actions(self, game: &Session) -> (bool, Vec<(char, &'static str)>) {
        let tr = |ko, en| self.text(ko, en);
        let mission = &game.mission;
        let world = &mission.world;
        #[cfg(feature = "lua")]
        if let Some(menu) = world.lua_start_menu() {
            let mut actions: Vec<_> = menu
                .options
                .keys()
                .filter_map(|&n| {
                    char::from_digit(u32::try_from(n).ok()?, 10)
                        .map(|key| (key, tr("선택", "Choose")))
                })
                .collect();
            actions.push(('0', tr("취소", "Cancel")));
            return (true, actions);
        }
        if game.mobility.companion.is_some() {
            return (true, self.companion_commands(game));
        }
        if game.mode == Mode::Move && world.animal_work().is_some() {
            return (
                true,
                vec![
                    ('_', tr("동물 작업 계속", "Animal work")),
                    ('m', tr("지도", "Map")),
                ],
            );
        }
        if game.mobility.stash_activity {
            return (
                true,
                vec![
                    ('.', tr("끝까지 넣기", "Finish transfer")),
                    ('x', tr("한 턴 진행", "One turn")),
                    ('n', tr("작업 취소", "Cancel transfer")),
                    ('_', tr("뒤로", "Back")),
                ],
            );
        }
        if game.mode == Mode::Move && world.pet_stash_activity().is_some() {
            return (
                true,
                vec![
                    ('_', tr("가방 보관 작업", "Pet transfer")),
                    ('m', tr("지도", "Map")),
                ],
            );
        }
        if game.stair_push.is_some() {
            return (
                true,
                vec![
                    ('y', tr("밀고 지나가기", "Push past")),
                    ('n', tr("취소", "Cancel")),
                ],
            );
        }
        if let Some((dir, _)) = game.stair_one_way {
            let yes = if dir == crt_core::overmap::Vertical::Up {
                tr("계속 올라가기", "Continue up")
            } else {
                tr("뛰어내리기", "Jump")
            };
            return (true, vec![('y', yes), ('n', tr("취소", "Cancel"))]);
        }
        if game.theft.is_some() {
            return (
                true,
                vec![
                    ('y', tr("예", "Yes")),
                    ('n', tr("아니오", "No")),
                    ('a', tr("항상", "Always")),
                    ('v', tr("안함", "Never")),
                ],
            );
        }
        if game.conversation_prompt() {
            return (
                true,
                vec![('y', tr("예", "Yes")), ('n', tr("아니오", "No"))],
            );
        }
        let mut items = vec![
            ('i', tr("소지품", "Inventory")),
            (';', tr("장비", "Gear")),
            (',', tr("주변", "Nearby")),
        ];
        if mission.character().is_some() {
            items.push(('%', tr("캐릭터", "Character")));
        }
        if mission.recipes().is_some() {
            items.push(('+', tr("제작", "Craft")));
        }
        if mission.campaign.is_some() {
            items.push(('~', tr("휴식", "Rest")));
        }
        let scenario = mission.scenario_world();
        let mapped = if scenario {
            !mission.phase.finished()
        } else {
            mission.valley.is_some()
        };
        if mapped {
            items.push(('m', tr("지역 지도", "Overmap")));
            if scenario && world.community_enabled() {
                items.push(('M', tr("임무", "Missions")));
            }
        }
        if world.combat_enabled() {
            items.push(('?', tr("전투 기록", "Combat")));
        }
        if world.ranged_enabled() {
            items.push(('*', tr("조준", "Aim")));
        }
        if mapped && !scenario {
            items.push(('g', tr("경로", "Route")));
        }
        if !scenario && mission.pickup_window() && !mission.phase.finished() {
            items.push(('g', tr("줍기", "Pick up")));
        }
        if mapped && !scenario && game.guide_exit.is_some() && !mission.phase.finished() {
            items.push(('>', tr("출구로 이동", "Walk to exit")));
        }
        if world.weather().is_some() {
            items.push(('#', tr("날씨", "Weather")));
        }
        if world.settlement_enabled() && mission.recipes().is_some() && !mission.phase.finished() {
            items.push(('|', tr("거점", "Homestead")));
        }
        if world.injuries().is_some() && !mission.phase.finished() {
            items.push(('f', tr("치료", "Treat")));
        }

        if !mission.phase.finished() {
            if !scenario && world.community_enabled() {
                items.push(('"', tr("이웃", "Community")));
            }
            if world.mobility_enabled() {
                items.push(('_', tr("이동 방식", "Mobility")));
            }
            if world.vehicles_enabled() {
                items.push(('$', tr("차량", "Vehicle")));
            }
            if world.monster_tactics_enabled() {
                items.push(('@', tr("전술", "Tactics")));
            }
            if world.mutations_enabled() && world.bionics_enabled() {
                items.push(('0', tr("능력", "Powers")));
            }
        }

        for (key, dir) in STAIR_KEYS.into_iter().zip([Vertical::Down, Vertical::Up]) {
            if mission.stair_push_plan(dir).is_some() {
                items.push((key, tr("적을 밀고 통과할지 확인", "Check blocked landing")));
            }
        }
        let down = mission.can_travel_vertical(Vertical::Down);
        let up = mission.can_travel_vertical(Vertical::Up);
        if down || up {
            let animals = world.native_stair_animals_staying().is_some_and(|n| n > 0);
            let leading = animals && super::campaign::led_stair_pet(mission);
            let riding = world.native_mount_stairs_enabled() && world.is_riding();
            if down {
                let label = if world.native_stair_bypass(Vertical::Down).is_some() {
                    if riding {
                        tr("적 옆으로 하강", "Ride down past enemy")
                    } else {
                        tr("적 옆으로 하강", "Pass enemy down")
                    }
                } else if leading {
                    tr("아래층 · 목줄로 동행 가능", "Descend · led pets may follow")
                } else if animals {
                    tr("아래층 · 동물은 남음", "Descend · animals stay")
                } else if riding {
                    tr("기승 하강", "Ride down")
                } else {
                    tr("아래층", "Descend")
                };
                items.push(('[', label));
            }
            if up {
                let label = if world.native_stair_bypass(Vertical::Up).is_some() {
                    if riding {
                        tr("적 옆으로 상승", "Ride up past enemy")
                    } else {
                        tr("적 옆으로 상승", "Pass enemy up")
                    }
                } else if leading {
                    tr("위층 · 목줄로 동행 가능", "Ascend · led pets may follow")
                } else if animals {
                    tr("위층 · 동물은 남음", "Ascend · animals stay")
                } else if riding {
                    tr("기승 상승", "Ride up")
                } else {
                    tr("위층", "Ascend")
                };
                items.push((']', label));
            }
        }

        if !mission.phase.finished() {
            items.extend([
                ('o', tr("문 열기", "Open door")),
                ('c', tr("문 닫기", "Close door")),
                ('.', tr("한 턴 대기", "Pause")),
            ]);
            if mission.survival {
                items.extend([
                    ('!', tr("달리기", "Run / walk")),
                    ('/', tr("긴 무기 공격", "Reach")),
                ]);
            }
            if mission.campaign.is_some() && world.senses_enabled() {
                items.extend([
                    ('^', tr("손전등", "Flashlight")),
                    ('&', tr("외치기", "Shout")),
                ]);
            }
        }
        let directions = || {
            self.direction_commands()
                .into_iter()
                .map(|(dir, label)| (crate::controls::step_key(dir), label))
                .collect::<Vec<_>>()
        };
        let digits = || {
            ('0'..='9')
                .map(|ch| (ch, tr("수량", "Amount")))
                .chain([
                    ('\u{8}', tr("지우기", "Erase")),
                    ('.', tr("확인", "Confirm")),
                ])
                .collect::<Vec<_>>()
        };
        let context = match game.mode {
            _ if game.homestead.browsing() && game.homestead.editing
                || game.crafting.browsing() && game.crafting.editing =>
            {
                vec![
                    ('\n', tr("입력 완료", "Finish")),
                    ('\u{8}', tr("지우기", "Erase")),
                ]
            }
            _ if game.editing() => vec![
                ('.', tr("입력 완료", "Finish")),
                ('\u{8}', tr("지우기", "Erase")),
            ],
            Mode::Open | Mode::Close if mission.scenario_world() => {
                let mut keys = directions();
                keys.insert(4, ('5', tr("현재 칸", "Here")));
                keys
            }
            Mode::Open | Mode::Close | Mode::Reach => directions(),
            Mode::Aim => {
                let mut actions = vec![
                    ('[', tr("이전 대상", "Prev target")),
                    (']', tr("다음 대상", "Next target")),
                ];
                if mission.scenario_world() {
                    actions.push(('0', tr("자신에게 조준점 이동", "Center on character")));
                }
                if game.aim.is_some_and(|aim| aim.reach) {
                    actions.push(('.', tr("공격", "Attack")));
                } else if game.aim.is_some_and(|aim| aim.thrown.is_some()) {
                    actions.push(('.', tr("던지기", "Throw")));
                } else {
                    if world.can_cycle_fire_mode() {
                        actions.push(('m', tr("사격 모드", "Fire mode")));
                    }
                    actions.extend([
                        ('+', tr("정밀 조준", "Aim")),
                        ('.', tr("발사", "Fire")),
                        (':', tr("장전", "Reload")),
                        ('-', tr("탄약 빼기", "Unload")),
                    ]);
                    if mission.scenario_world() {
                        actions.extend(world.shot_aims().into_iter().map(|aim| match aim {
                            ShotAim::Regular => ('z', tr("조준 사격", "Aimed shot")),
                            ShotAim::Careful => ('c', tr("신중한 조준 사격", "Careful shot")),
                            ShotAim::Precise => ('p', tr("정밀 조준 사격", "Precise shot")),
                        }));
                        if world.can_switch_aim_ammo() {
                            actions.push(('o', tr("탄약 전환", "Switch ammo")));
                        }
                    }
                }
                actions
            }
            Mode::Inventory => vec![
                (';', tr("소지품 상세", "Item list")),
                (',', tr("주변 물품", "Nearby")),
                ('i', tr("닫기", "Close")),
            ],
            Mode::Carried | Mode::Nearby if game.menu.maintenance.is_some() => vec![
                ('w', tr("이전 정비", "Previous method")),
                ('s', tr("다음 정비", "Next method")),
                ('a', tr("이전 조건", "Prev need")),
                ('d', tr("다음 조건", "Next need")),
                ('.', tr("정비", "Maintain")),
                ('l', tr("목록으로", "Back")),
            ],
            Mode::Carried | Mode::Nearby if game.menu.letter.is_some() => {
                vec![('.', tr("취소", "Cancel"))]
            }
            Mode::Carried if game.menu.gun_mods => vec![
                ('w', tr("이전 부착물", "Previous mod")),
                ('s', tr("다음 부착물", "Next mod")),
                ('g', tr("분리", "Remove mod")),
            ],
            Mode::Carried | Mode::Nearby if game.menu.deploying => directions(),
            Mode::Carried | Mode::Nearby if game.menu.confirm_meal => vec![
                ('.', tr("먹기", "Eat it")),
                ('l', tr("그만두기", "Leave it")),
            ],
            Mode::Carried if game.menu.aiming => directions(),
            Mode::Carried if game.item_action().is_some() => game.selector_commands(self),
            Mode::Carried if game.menu.editing_selector() => {
                vec![('\n', tr("검색", "Filter"))]
            }
            Mode::Carried if game.menu.power.is_some() => digits(),
            Mode::Carried | Mode::Nearby if game.menu.pour_from.is_some() => vec![
                ('.', tr("따르기", "Pour")),
                ('t', tr("정렬", "Sort")),
                ('/', tr("검색", "Search")),
            ],
            Mode::Nearby if game.menu.pickup.is_some() => {
                if game.editing() {
                    vec![('\n', tr("검색", "Filter"))]
                } else if game
                    .menu
                    .pickup
                    .as_ref()
                    .and_then(|p| p.choose_cargo())
                    .is_some()
                {
                    vec![('1', tr("짐칸", "Cargo")), ('2', tr("바닥", "Ground"))]
                } else {
                    vec![
                        ('l', tr("선택", "Select")),
                        ('h', tr("해제", "Deselect")),
                        (',', tr("전체 선택·해제", "Select all / none")),
                        ('.', tr("줍기", "Pick up")),
                        ('/', tr("검색", "Filter")),
                        ('w', tr("손에 들기", "Wield")),
                        ('W', tr("착용", "Wear")),
                    ]
                }
            }
            Mode::Carried | Mode::Nearby => {
                let carried = game.mode == Mode::Carried;
                let rows = game.menu.rows(world, game.mode);
                let selected = game.menu.index(&rows).map(|index| rows[index]);
                let mut actions = if carried {
                    vec![
                        ('e', tr("착용·해제", "Equip")),
                        ('.', tr("내려놓기", "Drop")),
                        ('d', tr("옆 칸에 놓기", "Drop nearby")),
                    ]
                } else {
                    vec![('.', tr("줍기", "Pick up"))]
                };
                if world.needs().is_some()
                    && selected.is_some_and(|r| {
                        world.consume_cost(r.id).is_some()
                            || world.carried_remedy_use(r.id).is_some()
                    })
                {
                    actions.push(('!', tr("먹기·마시기", "Consume")));
                }
                if mission.survival && selected.is_some_and(|r| world.contents(r.id).is_some()) {
                    actions.push(('f', tr("따르기", "Pour")));
                }
                actions.extend([('t', tr("정렬", "Sort")), ('/', tr("검색", "Search"))]);
                if carried
                    && world.in_wave(crt_core::gates::UI_PICKUP_RULES)
                    && !mission.phase.finished()
                    && selected.is_some()
                {
                    actions.push(('o', tr("즐겨찾기", "Favorite")));
                }
                if world.item_letters_enabled() {
                    if carried && !mission.phase.finished() {
                        actions.push(('=', tr("글자 지정", "Set letter")));
                    }
                    actions.push(('\'', tr("글자로 이동", "Go to letter")));
                }
                if carried && world.ranged_enabled() {
                    actions.push(('@', tr("던지기", "Throw")));
                }
                if !mission.phase.finished()
                    && selected.is_some_and(|it| world.robot_deployment(it.id).is_some())
                {
                    actions.insert(0, ('a', tr("로봇 배치", "Deploy robot")));
                }
                if carried && !mission.phase.finished() {
                    if selected.is_some_and(|it| world.can_prepare_gas_mask(it.id)) {
                        actions.push(('a', tr("필터 준비", "Prepare filter")));
                    } else if selected.is_some_and(|it| world.can_blow_dog_whistle(it.id)) {
                        actions.push(('a', tr("개 호루라기 불기", "Blow dog whistle")));
                    }
                    if let Some(it) = selected.filter(|_| world.gun_mods_enabled()) {
                        if world.gun_mods(it.id).next().is_some()
                            && world.weapon_instance() == Some(it.id)
                        {
                            actions.push(('g', tr("부착물 목록", "Gun mods")));
                        } else if world.map().catalog().gun_mod_stats(it.kind).is_some() {
                            actions.push(('g', tr("부착물 장착", "Install mod")));
                            if world.advanced_gun_mods_enabled()
                                && world
                                    .map()
                                    .catalog()
                                    .gun_mod_stats(it.kind)
                                    .is_some_and(|p| {
                                        p.needs_installation_roll(world.burst_fire_enabled())
                                    })
                            {
                                actions.push(('h', tr("화기 수리 도구 100", "Firearm kit 100")));
                                actions.push(('n', tr("총포 수리 도구 25", "Gunsmith kit 25")));
                            }
                        }
                    }
                }
                if world.gun_maintenance_enabled()
                    && !mission.phase.finished()
                    && selected.is_some_and(|it| {
                        !world.gun_maintenance_options(it.id).is_empty()
                            || world.gun_to_clean(it.id).is_some()
                    })
                {
                    actions.push(('l', tr("총기 정비", "Gun maintenance")));
                }
                if mission.recipes().is_some()
                    && !selected.is_some_and(|it| world.holds_animal(it.id))
                {
                    actions.extend([
                        ('b', tr("읽기", "Read")),
                        (
                            'm',
                            if world.gun_upkeep() && selected.is_some_and(|it| world.firearm(it.id))
                            {
                                tr("총 수리", "Fix gun")
                            } else {
                                tr("수선", "Mend")
                            },
                        ),
                        ('z', tr("분해", "Salvage")),
                    ]);
                }
                if carried {
                    actions.extend([
                        ('+', tr("수량 증가", "More")),
                        ('-', tr("수량 감소", "Less")),
                    ]);
                    if game.battery_controls_enabled() {
                        actions
                            .extend([('c', tr("충전", "Charge")), ('u', tr("방전", "Discharge"))]);
                    }
                }
                actions
            }
            Mode::Crafting if game.crafting.inspecting_result() => {
                vec![('e', tr("제작 목록", "Back to recipes"))]
            }
            Mode::Crafting if game.crafting.browsing() => vec![
                (
                    'b',
                    if game.crafting.choosing_batch() {
                        tr("제작 목록", "Back to recipes")
                    } else {
                        tr("묶음 제작", "Batch")
                    },
                ),
                ('e', tr("제작 결과", "Show result")),
                ('=', tr("검색 초기화", "Reset filter")),
                ('*', tr("즐겨찾기 전환", "Toggle favorite")),
                ('!', tr("숨김 전환", "Hide/show recipe")),
                ('v', tr("읽음/읽지 않음", "Read/unread")),
                ('V', tr("전부 읽은 것으로 표시", "Mark all as read")),
                (
                    'U',
                    if game.crafting.sorts_unread() {
                        tr("원래 순서로 표시", "Show in the usual order")
                    } else {
                        tr("읽지 않은 제작법 우선 표시", "Show unread recipes first")
                    },
                ),
                (
                    'u',
                    if game.crafting.shows_unavailable() {
                        tr("이용 불가 숨기기", "Hide unavailable")
                    } else {
                        tr("이용 불가 보기", "Show unavailable")
                    },
                ),
                ('a', tr("조건 위로", "Scroll info up")),
                ('d', tr("조건 아래로", "Scroll info down")),
            ],
            Mode::Crafting if world.current_craft().is_some() => vec![
                ('>', tr("계속 제작", "Resume")),
                ('x', tr("포기", "Abandon")),
                ('a', tr("이전 조건", "Prev need")),
                ('d', tr("다음 조건", "Next need")),
            ],
            Mode::Crafting => vec![
                ('/', tr("검색", "Search")),
                ('.', tr("제작 시작", "Craft")),
                ('[', tr("수량 감소", "Batch −")),
                (']', tr("수량 증가", "Batch +")),
                ('a', tr("이전 조건", "Prev need")),
                ('d', tr("다음 조건", "Next need")),
            ],
            Mode::Move if world.rider() && !mission.phase.finished() => vec![
                ('.', tr("대기", "Wait")),
                ('o', tr("열기", "Open")),
                ('c', tr("닫기", "Close")),
                ('$', tr("차량", "Vehicle")),
                ('m', tr("지역 지도", "Overmap")),
                ('i', tr("소지품", "Inventory")),
                ('#', tr("날씨", "Weather")),
            ],
            Mode::Move if world.passenger_only() && !mission.phase.finished() => vec![
                ('$', tr("차량", "Vehicle")),
                ('m', tr("지역 지도", "Overmap")),
                ('i', tr("소지품", "Inventory")),
                ('#', tr("날씨", "Weather")),
            ],
            Mode::Move if world.boarded_vehicle().is_some() && !mission.phase.finished() => {
                let cruise = world
                    .boarded_vehicle()
                    .and_then(|v| world.cruise_pedal_target(v.id))
                    .is_some();
                let mut keys = vec![
                    (
                        'w',
                        if cruise {
                            tr("목표 속도 올리기", "Raise target speed")
                        } else {
                            tr("가속", "Accelerate")
                        },
                    ),
                    (
                        's',
                        if cruise {
                            tr("목표 속도 내리기", "Lower target speed")
                        } else {
                            tr("감속·후진", "Reverse")
                        },
                    ),
                    ('a', tr("좌회전", "Turn left")),
                    ('d', tr("우회전", "Turn right")),
                    ('5', tr("제동", "Brake")),
                    (
                        '.',
                        if cruise {
                            tr("한 턴 주행", "Drive one turn")
                        } else {
                            tr("관성 주행", "Coast")
                        },
                    ),
                    ('$', tr("차량", "Vehicle")),
                    ('m', tr("지역 지도", "Overmap")),
                    ('i', tr("소지품", "Inventory")),
                    ('#', tr("날씨", "Weather")),
                ];
                let craft = world
                    .boarded_vehicle()
                    .and_then(|v| world.flight_report(v.id));
                if craft.is_some() && world.flight_enabled() {
                    keys.splice(
                        5..5,
                        [(']', tr("상승", "Ascend")), ('[', tr("하강", "Descend"))],
                    );
                }
                keys
            }
            Mode::Homestead if game.homestead.placing() => {
                let rows = game.homestead.projects(game);
                let chosen = rows.get(game.homestead.index);
                self.direction_commands()
                    .into_iter()
                    .filter(|&(dir, _)| chosen.is_some_and(|p| p.at(mission, dir).is_some()))
                    .map(|(dir, label)| (crate::controls::step_key(dir), label))
                    .collect()
            }
            Mode::Homestead if game.homestead.browsing() => {
                let mut actions = vec![
                    ('*', tr("즐겨찾기", "Toggle favorite")),
                    (';', tr("불가 항목 표시 전환", "Toggle unavailable")),
                    ('!', tr("검색 초기화", "Reset filter")),
                    ('[', tr("이전 분류", "Previous tab")),
                    (']', tr("다음 분류", "Next tab")),
                    ('a', tr("이전 단계", "Previous stage")),
                    ('d', tr("다음 단계", "Next stage")),
                ];
                if world.current_build().is_some() {
                    actions.push(('>', tr("이어서 건설", "Resume construction")));
                    actions.push(('-', tr("건설 포기", "Abandon construction")));
                }
                actions
            }
            Mode::Homestead => {
                let mut actions = vec![
                    ('i', tr("살펴보기", "Inspect")),
                    ('b', tr("건설", "Build")),
                    ('t', tr("경작", "Till")),
                    ('s', tr("파종", "Sow")),
                    ('h', tr("수확", "Harvest")),
                    ('v', tr("전원 전환", "Switch")),
                    ('m', tr("이동", "Move")),
                    ('x', tr("강타", "Bash")),
                    ('l', tr("점화", "Ignite")),
                    ('e', tr("소화", "Douse")),
                    ('f', tr("물 긷기", "Fill")),
                ];
                if world.traps_enabled() {
                    actions.push(('y', tr("함정 해체", "Disarm trap")));
                }
                if world.trap_deployment_enabled() {
                    actions.push(('o', tr("함정 설치", "Set trap")));
                }
                actions
            }
            Mode::Rest if game.alarm_menu => self.alarm_actions(game),
            Mode::Rest => {
                let sleep = if game.sleeping {
                    tr("대기로 전환", "Wait instead")
                } else {
                    tr("수면 전환", "Sleep")
                };
                self.waits()
                    .into_iter()
                    .filter(|&(key, _)| game.wait_moves(key).is_some())
                    .chain(world.needs().map(|_| ('z', sleep)))
                    .chain(self.alarm_entry(world))
                    .collect()
            }
            Mode::Treat => {
                let mut actions: Vec<_> = crate::controls::treatment_choices()
                    .map(|(key, part)| (key, self.body_part(part)))
                    .collect();
                if world.disinfectant_count() > 0 {
                    let label = if game.treat_disinfect {
                        tr("붕대로 전환", "Bandages")
                    } else {
                        tr("소독품 전환", "Disinfect")
                    };
                    actions.push(('d', label));
                }
                actions
            }
            Mode::Weather => [
                (Scan::Ground, 'g', tr("지면 측정", "Scan ground")),
                (Scan::Body, 's', tr("몸 측정", "Scan body")),
                (Scan::Implant, 'b', tr("체내 선량계", "Dosimeter")),
            ]
            .into_iter()
            .filter(|&(scan, ..)| world.scan_cost(scan).is_some())
            .map(|(_, key, label)| (key, label))
            .collect(),

            #[cfg(feature = "lua")]
            Mode::Character if game.lua_skill_selection().is_some() => vec![
                ('y', tr("기술 향상", "Buy level")),
                ('j', tr("다음 기술", "Next skill")),
                ('k', tr("이전 기술", "Prev skill")),
            ],
            Mode::Character if game.can_upgrade_stat_slot() => vec![
                ('1', tr("근력 강화", "Upgrade STR")),
                ('2', tr("민첩 강화", "Upgrade DEX")),
                ('3', tr("지능 강화", "Upgrade INT")),
                ('4', tr("지각 강화", "Upgrade PER")),
            ],
            Mode::Powers => {
                let mut tabs = vec![
                    ('v', tr("변이", "Traits")),
                    ('d', tr("투약", "Doses")),
                    ('b', tr("이식 장치", "Implants")),
                    ('i', tr("설치", "Install")),
                    ('f', tr("충전", "Fuel")),
                ];
                #[cfg(feature = "lua")]
                if game.powers.page == crate::controls::PowersPage::Mutations
                    && world.has_lua_haircut()
                {
                    tabs.push(('h', tr("이발 도구", "Haircut")));
                }
                #[cfg(feature = "lua")]
                if game.powers.page == crate::controls::PowersPage::Mutations
                    && world.has_lua_devices()
                {
                    tabs.push(('u', tr("Lua 장치", "Lua devices")));
                }
                if world.mutation_powers_enabled() || world.split_powers().next().is_some() {
                    tabs.push(('a', tr("능동 변이", "Abilities")));
                }
                if world.smart_purification_enabled() {
                    tabs.push(('y', tr("선택 정화", "Purify")));
                }
                if world.surgery_enabled() {
                    tabs.extend([('x', tr("제거", "Remove")), ('g', tr("전력망", "Grid"))]);
                }
                if world.magic_enabled() {
                    tabs.extend([('s', tr("주문", "Spells")), ('m', tr("마법서", "Books"))]);
                    if game.powers.practice_duration(world).is_some() {
                        tabs.extend([
                            (',', tr("이전 연습 시간", "Prev duration")),
                            (';', tr("다음 연습 시간", "Next duration")),
                        ]);
                    } else if game.powers.page == crate::controls::PowersPage::Spells {
                        tabs.extend([
                            (',', tr("이전 대상", "Prev target")),
                            (';', tr("다음 대상", "Next target")),
                        ]);
                    }
                    if game.powers.page == crate::controls::PowersPage::Books
                        && world.pending_spell_study().is_some()
                    {
                        tabs.push(('e', tr("이어 읽기 선택", "Select active study")));
                    }
                    if game.powers.page == crate::controls::PowersPage::Spells
                        && world.spell_progression()
                    {
                        tabs.extend([
                            ('u', tr("북쪽 조준", "Aim north")),
                            ('n', tr("남쪽 조준", "Aim south")),
                            ('h', tr("서쪽 조준", "Aim west")),
                            ('l', tr("동쪽 조준", "Aim east")),
                        ]);
                    }
                }
                tabs
            }
            Mode::Tactics => {
                let mut actions = vec![
                    ('v', tr("위협", "Threats")),
                    ('c', tr("시체", "Corpses")),
                    ('s', tr("무술", "Styles")),
                    ('t', tr("기술", "Techniques")),
                    ('m', tr("교재", "Manuals")),
                    ('g', tr("탈출", "Break free")),
                    ('x', tr("시체 파괴", "Pulp")),
                    ('b', tr("도축", "Butcher")),
                ];
                if game.tactics.page == crate::controls::TacticsPage::Styles {
                    actions.push(('h', tr("맨손 유지", "Keep hands free")));
                    actions.push((
                        'i',
                        if game.tactics.style_info {
                            tr("정보 닫기", "Close information")
                        } else {
                            tr("무술 정보", "Style details")
                        },
                    ));
                }
                if game.tactics.blocked && game.asks_about_remains() {
                    actions.push(('y', tr("훼손 확인", "Desecrate")));
                }
                if world.weapon_attacks_enabled() {
                    actions.push(('w', tr("무기 공격", "Weapons")));
                }
                if world
                    .native_modifiers()
                    .any(|e| !super::effects::is_hidden(e.id))
                {
                    actions.push(('e', tr("상태 효과", "Effects")));
                }
                actions
            }
            Mode::Community if game.community.journal.is_some() => return (true, Vec::new()),
            Mode::Community if game.community.confirm => {
                vec![('y', tr("배우기", "Learn")), ('n', tr("취소", "Cancel"))]
            }
            Mode::Community if game.community.field => {
                let mut actions = vec![('.', self.field_action(mission))];
                if mission.choosing_cat_direction() {
                    actions.extend(
                        directions()
                            .into_iter()
                            .filter(|(key, _)| mission.cat_direction_for_key(*key).is_some()),
                    );
                    if game.community.cat_direction.is_some() {
                        actions.push(('e', tr("기본 칸", "Default square")));
                    }
                }
                actions
            }
            Mode::Community
                if game.community.selected(world).is_none() && mission.cat_action().is_some() =>
            {
                vec![('e', self.field_action(mission))]
            }
            Mode::Community
                if game.community.input == crate::controls::CommunityInput::ClaimVictory =>
            {
                vec![
                    ('m', tr("취소하고 의뢰로", "Cancel and return")),
                    ('.', tr("허위 보고 확정", "Confirm the lie")),
                    ('j', tr("다음 줄", "Next line")),
                    ('k', tr("이전 줄", "Previous line")),
                ]
            }
            Mode::Community
                if game.community.input == crate::controls::CommunityInput::AskTraining =>
            {
                let blocked = game
                    .community
                    .selected(world)
                    .and_then(|n| game.community.private_offer(world, n))
                    .is_some_and(|o| o.blocked.is_some());
                vec![
                    (
                        '.',
                        if blocked {
                            tr("닫기", "Close")
                        } else {
                            tr("설득 시도", "Persuade")
                        },
                    ),
                    ('i', tr("대화", "Talk")),
                    ('y', tr("기술 목록", "Skill list")),
                ]
            }
            Mode::Community if game.community.trade_info.is_some() => vec![
                ('k', tr("이전 물품", "Previous item")),
                ('j', tr("다음 물품", "Next item")),
                ('.', tr("정보 닫기", "Close information")),
            ],
            Mode::Community if game.community.drafting(world) => {
                let mut actions = vec![
                    ('i', tr("대화", "Talk")),
                    ('m', tr("의뢰", "Mission")),
                    ('b', tr("구매", "Buy")),
                    ('s', tr("판매", "Sell")),
                    ('d', tr("기부", "Donate")),
                    ('j', tr("다음 줄", "Next line")),
                    ('k', tr("이전 줄", "Previous line")),
                    ('.', tr("확정", "Confirm")),
                ];
                if mission.scenario_world() {
                    if !game.community.trade_category {
                        actions.push(('e', tr("물품 정보", "Examine item")));
                    }
                    actions.extend([
                        ('=', tr("자동 정산", "Autobalance")),
                        (
                            ';',
                            if game.community.trade_category {
                                tr("분류 선택 [켜짐]", "Category select [ON]")
                            } else {
                                tr("분류 선택 [꺼짐]", "Category select [OFF]")
                            },
                        ),
                        (
                            'l',
                            if game.community.trade_category {
                                tr("분류 전체 선택", "Select category")
                            } else {
                                tr("수량 적용 또는 전부 선택", "Apply count or select all")
                            },
                        ),
                        ('h', tr("선택 해제", "Deselect")),
                    ]);
                } else {
                    actions.extend([('l', tr("전부", "All")), ('h', tr("없음", "None"))]);
                }
                actions
            }
            Mode::Community if game.community.input.lists_lessons() => {
                let training = game.community.input == crate::controls::CommunityInput::Train;
                let actor = game.community.selected(world);
                let continuing =
                    training && actor.is_some_and(|n| world.pending_lesson(n.id).is_some());
                let mut actions = vec![('i', tr("대화", "Talk")), ('m', tr("의뢰", "Mission"))];
                if !continuing {
                    actions.insert(0, ('j', tr("다음 기술", "Next skill")));
                    actions.insert(1, ('k', tr("이전 기술", "Previous skill")));
                }
                if game.community.input == crate::controls::CommunityInput::PrivateLesson {
                    actions.push(('y', tr("기술 목록", "Skill list")));
                    actions.push(('s', tr("판매", "Sell")));
                    actions.push(('.', tr("수강 신청", "Enroll")));
                } else if training {
                    actions.push(('y', tr("기술 목록", "Skill list")));
                    actions.push((
                        '.',
                        if continuing {
                            tr("수업 계속", "Resume lesson")
                        } else {
                            tr("보고하고 배우기", "Report and train")
                        },
                    ));
                } else {
                    if actor.is_some_and(|n| game.community.can_train(world, n)) {
                        actions.push(('z', tr("보상 교습", "Reward lesson")));
                    }
                    if actor
                        .and_then(|n| game.community.private_offer(world, n))
                        .is_some()
                    {
                        actions.push(('w', tr("개인 수업", "Private lesson")));
                    }
                    actions.push(('.', tr("닫기", "Close")));
                }
                actions
            }
            Mode::Community if game.community.reading() => {
                let mut options = vec![
                    ('m', tr("의뢰", "Mission")),
                    ('j', tr("다음 줄", "Next line")),
                    ('k', tr("이전 줄", "Previous line")),
                    ('.', tr("닫기", "Close")),
                ];
                if game
                    .community
                    .selected(world)
                    .is_some_and(|npc| game.community.can_cycle_claim_reply(mission, npc))
                {
                    options.insert(1, ('n', tr("다음 의뢰", "Next mission")));
                }
                options
            }
            Mode::Community
                if game
                    .community
                    .selected(world)
                    .is_some_and(|npc| !world.npc_in_reach(npc)) =>
            {
                let mut options =
                    vec![('.', tr("의뢰 메시지 전달", "Deliver the mission message"))];
                if world.field_target().is_some() {
                    options.push(('e', self.field_action(mission)));
                }
                options
            }
            Mode::Community => {
                let mut options = vec![
                    ('i', tr("대화", "Talk")),
                    ('m', tr("의뢰", "Mission")),
                    ('f', tr("동행", "Follow")),
                    ('g', tr("경비", "Guard")),
                    ('t', tr("정착", "Settle")),
                    ('v', tr("채집", "Forage")),
                    ('a', tr("수락", "Accept")),
                    ('c', tr("완료", "Complete")),
                    ('x', tr("포기", "Abandon")),
                    ('b', tr("구매", "Buy")),
                    ('s', tr("판매", "Sell")),
                    ('d', tr("기부", "Donate")),
                ];
                let talks = |n| game.community.can_converse(mission, n);
                if game.community.selected(world).is_some_and(talks) {
                    options.insert(0, ('.', tr("대화하기", "Start talking")));
                }
                if game
                    .community
                    .selected(world)
                    .is_some_and(|n| world.can_decline_payment(n.id, game.community.quest_index))
                {
                    options.insert(8, ('u', tr("무보수 완료", "Decline payment")));
                }
                if game
                    .community
                    .selected(world)
                    .is_some_and(|n| n.quests().count() > 1)
                {
                    options.insert(2, ('n', tr("다음 의뢰", "Next mission")));
                }
                if game
                    .community
                    .selected(world)
                    .and_then(|n| world.negotiation(n.id))
                    .is_some()
                {
                    options.insert(1, ('+', tr("설득", "Persuade")));
                    options.insert(2, ('h', tr("위협", "Intimidate")));
                }
                if let Some(npc) = game.community.selected(world) {
                    use crt_core::community::LaborKind;
                    for (key, kind, ko, en) in [
                        ('5', LaborKind::Sort, "정리 맡기기", "Sort items"),
                        ('6', LaborKind::Till, "밭 갈기", "Till plots"),
                        ('7', LaborKind::ChopTrees, "벌목 맡기기", "Chop trees"),
                        ('#', LaborKind::ChopPlanks, "판자 켜기", "Chop planks"),
                        ('8', LaborKind::Fish, "낚시 맡기기", "Go fishing"),
                        ('$', LaborKind::Mine, "채광 맡기기", "Mine"),
                        ('%', LaborKind::Butcher, "도축 맡기기", "Butcher"),
                        ('&', LaborKind::Dissect, "해부 맡기기", "Dissect"),
                        ('^', LaborKind::Build, "건설 맡기기", "Build"),
                    ] {
                        if world.labor_ready(npc.id, kind) {
                            options.push((key, tr(ko, en)));
                        }
                    }
                    if world.resident_labor(npc.id).is_some() {
                        options.push(('9', tr("작업 중지", "Stop work")));
                    }
                    if game.community.read_only_mission(world, npc) {
                        options.retain(|(key, _)| !matches!(key, 'a' | 'c' | 'u' | 'x'));
                    }
                    if !world.can_order_follow(npc.id) {
                        options.retain(|(key, _)| *key != 'f');
                    }
                    if !world.can_trade(npc.id) {
                        options.retain(|(key, _)| !matches!(key, 'b' | 's'));
                    }
                    if game.community.claim_chance(mission, npc).is_some() {
                        options.insert(2, ('!', tr("허위 보고 검토", "Review false report")));
                    }
                    if game.community.can_browse_skills(world, npc) {
                        options.push(('y', tr("배울 수 있는 기술", "Teachable skills")));
                    }
                    if game.community.can_train(world, npc) {
                        options.push((
                            'z',
                            if world.pending_lesson(npc.id).is_some() {
                                tr("수업 계속", "Resume lesson")
                            } else {
                                tr("보상 교습", "Reward lesson")
                            },
                        ));
                    }
                    if game.community.private_offer(world, npc).is_some() {
                        options.push(('w', tr("개인 수업", "Private lesson")));
                    }
                    if game.community.can_decline(mission, npc) {
                        options.push(('o', tr("제안 거절", "Decline offer")));
                    }
                    if game.community.can_read_reply(mission, npc) {
                        options.push(('l', tr("직전 응답", "Last reply")));
                    }
                }
                if !game.community.input.trade() {
                    if let Some(scene) = game
                        .community
                        .selected(world)
                        .and_then(|n| world.dave_dialogue(n.id))
                    {
                        options.splice(
                            0..0,
                            scene.replies.into_iter().map(|(choice, _)| {
                                (
                                    crate::controls::CommunityInput::Dave(choice).key(),
                                    self.dave_reply(choice),
                                )
                            }),
                        );
                    }
                }
                if game
                    .community
                    .selected(world)
                    .is_some_and(|n| world.left_body() == Some(n.id))
                {
                    options.retain(|(key, _)| matches!(key, 'i' | 'm' | 'l'));
                }
                if world.field_target().is_some() {
                    options.insert(0, ('e', self.field_action(mission)));
                }
                options
            }
            Mode::Vehicle if game.empty_vehicle_transfer() => {
                vec![('g', tr("차량 메뉴", "Vehicle menu"))]
            }
            Mode::Vehicle if game.vehicle.amount.is_some() => digits(),
            Mode::Vehicle if game.vehicle.input.targeted() => {
                let mut buttons = vec![
                    ('w', tr("북쪽", "North")),
                    ('s', tr("남쪽", "South")),
                    ('a', tr("서쪽", "West")),
                    ('d', tr("동쪽", "East")),
                    ('k', tr("이전", "Previous")),
                    ('j', tr("다음", "Next")),
                    ('.', tr("실행", "Confirm")),
                    ('g', tr("운전", "Drive")),
                ];
                if game.vehicle.input == crate::controls::VehicleInput::Extend {
                    if world.vehicle_decks_enabled() {
                        buttons.push(('^', tr("위층", "Deck above")));
                    }
                    buttons.extend([
                        ('>', tr("다음 부품", "Next part")),
                        ('/', tr("부품 ID", "Part ID")),
                    ]);
                }
                buttons
            }
            Mode::Vehicle if game.vehicle.input != crate::controls::VehicleInput::Drive => {
                let mut actions = vec![
                    ('.', tr("실행", "Confirm")),
                    ('g', tr("운전 메뉴", "Controls")),
                ];
                if game.vehicle.input == crate::controls::VehicleInput::Install {
                    actions.extend([
                        ('<', tr("이전 부품", "Prev part")),
                        ('>', tr("다음 부품", "Next part")),
                        ('/', tr("부품 ID", "Part ID")),
                    ]);
                }
                if game.vehicle.input.transfer() {
                    actions.push(('*', tr("수량 선택", "Amount")));
                }
                actions
            }
            Mode::Vehicle => {
                let mut tabs = vec![
                    ('g', tr("운전", "Drive")),
                    (
                        'b',
                        if world.boarded_vehicle().is_some() {
                            tr("하차", "Exit")
                        } else {
                            tr("승하차", "Board")
                        },
                    ),
                    ('e', tr("엔진", "Engine")),
                    ('l', tr("조명", "Lights")),
                    ('o', tr("싣기", "Store")),
                    ('t', tr("꺼내기", "Take")),
                    ('f', tr("주유", "Refuel")),
                    ('c', tr("충전", "Charge")),
                    ('u', tr("방전", "Discharge")),
                    ('m', tr("수리", "Repair")),
                    ('i', tr("설치", "Install")),
                    ('x', tr("분리", "Remove")),
                ];
                if world.compartment_cooling_enabled()
                    && crate::controls::VehicleMenu::nearby(world)
                        .get(game.vehicle.vehicle)
                        .is_some_and(|v| {
                            crate::controls::VehicleMenu::coolers(world, v.id)
                                .next()
                                .is_some()
                        })
                {
                    tabs.insert(4, ('j', tr("냉장·냉동", "Coolers")));
                }
                if world.tank_liquids_enabled() {
                    tabs.push(('-', tr("액체 탱크", "Liquid tanks")));
                }
                if world.vehicle_cables_enabled() {
                    tabs.push(('=', tr("전력 케이블", "Power cables")));
                }
                if world.passenger_only() {
                    tabs.retain(|(key, _)| !matches!(key, 'g' | 'e' | 'm' | 'i' | 'x'));
                    tabs[0] = if world.rider() && world.can_take_wheel() {
                        ('b', tr("운전대 잡기", "Take the wheel"))
                    } else {
                        ('b', tr("하차", "Exit"))
                    };
                } else if world.walks_aboard() && world.boarded_vehicle().is_some() {
                    tabs.push(('0', tr("운전대 놓기", "Let go")));
                }
                if world.vehicle_assembly_enabled() && world.boarded_vehicle().is_none() {
                    if crate::controls::VehicleMenu::nearby(world).is_empty() {
                        return (
                            true,
                            vec![
                                ('n', tr("새 차체", "New frame")),
                                ('v', tr("펼치기", "Unfold")),
                            ],
                        );
                    }
                    tabs.extend([
                        ('n', tr("새 차체", "New frame")),
                        ('h', tr("연장", "Extend")),
                        ('z', tr("접기", "Fold")),
                        ('v', tr("펼치기", "Unfold")),
                    ]);
                }
                tabs
            }
            Mode::Mobility if game.mobility.play => self.play_commands(game),
            Mode::Mobility if game.mobility.train => self.training_commands(game),
            Mode::Mobility if game.mobility.feed.is_some() => self.feed_commands(game),
            Mode::Mobility if game.mobility.armor.is_some() => self.armor_commands(game),
            Mode::Mobility if game.mobility.stash.is_some() => self.stash_commands(game),
            Mode::Mobility if game.mobility.bag.is_some() => self.bag_commands(game),
            Mode::Mobility if world.piloting_mech() => [
                ('d', tr("로봇에서 내리기", "Dismount mech")),
                ('u', tr("일어서기", "Stand")),
                ('c', tr("앉기", "Crouch")),
            ]
            .into_iter()
            .chain(self.card_command(game))
            .collect(),
            Mode::Mobility if game.mobility.selected_mech(world).is_some() => vec![
                (
                    '-',
                    if game
                        .mobility
                        .direction
                        .and_then(|dir| world.robot_shutdown(dir))
                        .is_some()
                    {
                        tr("배터리·끄기", "Battery, off")
                    } else {
                        tr("배터리", "Battery")
                    },
                ),
                ('m', tr("로봇 탑승", "Pilot mech")),
            ],
            Mode::Mobility if world.is_riding() => std::iter::once(('d', tr("내리기", "Dismount")))
                .chain(self.card_command(game))
                .collect(),
            Mode::Mobility => {
                let mut choices = vec![
                    ('u', tr("서기", "Stand")),
                    ('c', tr("앉기", "Crouch")),
                    ('l', tr("엎드리기", "Prone")),
                    ('s', tr("수면 위로", "Surface")),
                    ('g', tr("오르기", "Climb")),
                    ('v', tr("넘기", "Vault")),
                    ('f', tr("밀기", "Push")),
                    ('b', tr("당기기", "Pull")),
                ];
                let pet = game.mobility.leash_choices(world);
                let show_mount = (pet.is_none()
                    && game.mobility.pet_target(world).is_none()
                    && game.mobility.food_target(world).is_none())
                    || game
                        .mobility
                        .direction
                        .and_then(|dir| world.player().neighbor(dir))
                        .and_then(|p| world.animal_at(p))
                        .is_some();
                if show_mount && world.animal_mounts_enabled() {
                    choices.push(('m', tr("동물 타기", "Mount")));
                }
                if let Some(pet) = pet {
                    choices.extend(
                        pet.actions
                            .into_iter()
                            .map(|(key, a)| (key, self.leash_action(a))),
                    );
                    if pet.ropes.len() > 1 {
                        choices.push(('[', tr("이전 줄", "Previous rope")));
                        choices.push((']', tr("다음 줄", "Next rope")));
                    }
                }
                choices.extend(self.livestock_commands(game));
                choices.extend(self.pet_commands(game));
                choices.extend(self.shutdown_command(game));
                if show_mount && world.animal_care_enabled() {
                    choices.push(('t', tr("먹이 주기", "Feed")));
                    choices.push(('h', tr("안장", "Tack")));
                }
                choices
            }

            _ => Vec::new(),
        };
        let contextual = !context.is_empty();
        if contextual {
            items = context;
        }
        (contextual, items)
    }

    /// Buttons for paging, the free cursor, the filter and the confirmation
    /// of the open screen. The map has none.
    pub(super) fn navigation(self, game: &Session) -> Vec<ActionItem> {
        use super::screen::{map_mode, scrollable};
        use crate::controls::{CommunityInput, VehicleInput};
        let tr = |ko, en| self.text(ko, en);
        if map_mode(game)
            || game.homestead.placing()
            || game.community.trade_query().is_some()
            || game.confirming_npc_action()
        {
            return Vec::new();
        }
        let mut commands = Vec::new();
        if game.mode == Mode::Overmap
            && game.mission.scenario_world()
            && game.mission.world.community_enabled()
            && !game.mission.phase.finished()
        {
            commands.push(('M', tr("임무", "Missions")));
        }
        let empty_transfer = game.empty_vehicle_transfer();
        let confirming_claim =
            game.mode == Mode::Community && game.community.input == CommunityInput::ClaimVictory;
        if !game.editing() && !game.conversation_prompt() {
            if confirming_claim {
                commands.push(('m', tr("취소", "Cancel")));
            } else if game.mode == Mode::Crafting && game.crafting.inspecting_result() {
                return Vec::new();
            } else if game.mode == Mode::Crafting && game.crafting.browsing() {
                commands.extend([
                    ('[', tr("이전 분류", "Prev category")),
                    (']', tr("다음 분류", "Next category")),
                ]);
                if !game.crafting.choosing_batch() && game.crafting.filter.is_empty() {
                    commands.extend([
                        ('h', tr("이전 하위 분류", "Prev subcategory")),
                        ('l', tr("다음 하위 분류", "Next subcategory")),
                    ]);
                }
            } else if game.mode == Mode::Crafting && scrollable(game) {
                commands.extend([('[', tr("수량−", "Batch −")), (']', tr("수량+", "Batch +"))]);
            } else if game.trade_window() {
                let other = if game.community.input == CommunityInput::Buy {
                    tr("판매 목록", "Your goods")
                } else {
                    tr("구매 목록", "Their goods")
                };
                if game.community.trade_info.is_none() {
                    commands.extend([
                        (']', other),
                        ('/', tr("검색", "Filter")),
                        ('!', tr("검색 초기화", "Reset filter")),
                    ]);
                }
                commands.extend([
                    ('<', tr("이전 쪽", "Previous page")),
                    ('>', tr("다음 쪽", "Next page")),
                ]);
            } else if game.mode == Mode::Powers || game.community.journal.is_some() {
                commands.extend([
                    ('[', tr("탭 이전", "Prev tab")),
                    (']', tr("탭 다음", "Next tab")),
                ]);
            } else if matches!(
                game.mode,
                Mode::Combat | Mode::Character | Mode::Community | Mode::Tactics | Mode::Vehicle
            ) {
                commands.extend([('[', tr("이전", "Prev")), (']', tr("다음", "Next"))]);
            }
            if scrollable(game) && !empty_transfer {
                commands.extend([('k', tr("위", "Up")), ('j', tr("아래", "Down"))]);
            }
            // An empty list keeps its filter button, or a filter without a
            // match could not be changed.
            if game.mode == Mode::Panel
                || scrollable(game)
                    && (game.mode.item_list() && game.menu.detail_cursor().is_none()
                        || matches!(game.mode, Mode::Crafting | Mode::Homestead))
            {
                commands.push(('/', tr("검색", "Filter")));
            }
        }
        if game.mode.item_list()
            || !game.conversation_prompt()
                && matches!(
                    game.mode,
                    Mode::Crafting
                        | Mode::Homestead
                        | Mode::Community
                        | Mode::Vehicle
                        | Mode::Powers
                        | Mode::Tactics
                )
        {
            if game.mode == Mode::Crafting && game.mission.world.current_craft().is_some() {
                commands.push(('>', tr("계속", "Resume")));
            } else {
                let label = match game.mode {
                    Mode::Carried if game.menu.selector_title(self).is_some() => game
                        .menu
                        .selector_confirm(self)
                        .expect("open item selector"),
                    Mode::Carried
                        if !game.editing()
                            && game.menu.power.is_none()
                            && game.menu.pour_from.is_none() =>
                    {
                        tr("내려놓기", "Drop")
                    }
                    Mode::Nearby if !game.editing() && game.menu.pour_from.is_none() => {
                        tr("줍기", "Pick up")
                    }
                    Mode::Crafting if !game.editing() => tr("제작", "Craft"),
                    Mode::Community if game.community.trade_info.is_some() => {
                        tr("정보 닫기", "Close information")
                    }
                    Mode::Community if confirming_claim => tr("허위 보고", "Tell lie"),
                    Mode::Vehicle if game.vehicle.input == VehicleInput::Drive => {
                        tr("관성 주행", "Coast")
                    }
                    _ => tr("확인", "Confirm"),
                };
                let cannot_coast = game.mode == Mode::Vehicle
                    && game.vehicle.input == VehicleInput::Drive
                    && (game.mission.world.boarded_vehicle().is_none()
                        || game.mission.world.passenger_only());
                if !game.menu.aiming
                    && !game.menu.deploying
                    && !game.menu.confirm_meal
                    && !cannot_coast
                    && !empty_transfer
                {
                    let key = if game.menu.editing_selector()
                        || game.homestead.browsing() && game.homestead.editing
                        || game.crafting.browsing() && game.crafting.editing
                    {
                        '\n'
                    } else {
                        '.'
                    };
                    commands.push((key, label));
                }
            }
        }
        commands
            .into_iter()
            .map(|(key, label)| ActionItem {
                key: Some(key),
                label: String::from(label),
                pick: Command::Key { key },
            })
            .collect()
    }
}
