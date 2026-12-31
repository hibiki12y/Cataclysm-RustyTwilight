//! Use the same posture and remaining oxygen on the map and movement panel.

mod armor;
mod bags;
mod companions;
mod feed;
mod play;
mod stash;
mod training;

use super::{
    fit_name,
    marks::Tone,
    notices::{told, Told},
    valley::arrow,
    Language, View, AMBER, DANGER, DIM, MINT, RUST, WATER,
};
use crate::controls::{riding, step_key, Session};
use crt_core::{LeashAction, Posture, World};
use unicode_width::UnicodeWidthChar;

impl Language {
    pub(super) fn pet_commands(self, session: &Session) -> Vec<(char, &'static str)> {
        let world = &session.mission.world;
        let menu = &session.mobility;
        let meal = menu
            .feed_choices(world)
            .map(|_| ('w', self.text("먹이 선택", "Choose food")));
        let Some(pet) = menu.pet_target(world) else {
            return meal.into_iter().collect();
        };
        let mut actions = vec![('n', self.text("이름 바꾸기", "Rename"))];
        if menu.can_push(world) {
            actions.push(('>', self.text("밀치기", "Push away")));
        }
        if menu.direction.is_some_and(|dir| world.can_order_pet(dir)) {
            actions.push((
                'o',
                if pet.is_docile() {
                    self.text("전투 재개", "Engage enemies")
                } else {
                    self.text("전투 중단", "Ignore enemies")
                },
            ));
        }
        if world.native_pet_bags_enabled() && world.pet_leash(pet).is_some() {
            actions.push(('a', self.text("가방", "Bag")));
        }
        if world.native_pet_armor_enabled() && world.pet_armor(pet).is_some() {
            actions.push(('i', self.text("보호구", "Armor")));
        }
        actions.extend(meal);
        if let Some(play) = menu.play_preview(world) {
            actions.push(('y', self.play_verb(play.remaining_moves.is_some())));
        }
        if let Some(training) = menu.training_preview(world) {
            actions.push(('+', self.training_verb(training.remaining_moves.is_some())));
        }
        actions
    }

    pub(super) fn leash_action(self, action: LeashAction) -> &'static str {
        match action {
            LeashAction::Attach(_) => self.text("목줄 달기", "Attach leash"),
            LeashAction::Remove => self.text("목줄 벗기기", "Remove leash"),
            LeashAction::Tie => self.text("묶기", "Tie"),
            LeashAction::Untie => self.text("풀기", "Untie"),
            LeashAction::Lead => self.text("이끌기", "Lead"),
            LeashAction::StopLeading => self.text("이끌기 중단", "Stop leading"),
        }
    }

    pub(super) fn leash_feedback(self, action: LeashAction) -> &'static str {
        match action {
            LeashAction::Attach(_) => self.text(" 목줄을 달았습니다.", " Leash attached."),
            LeashAction::Remove => self.text(" 목줄을 벗겼습니다.", " Leash removed."),
            LeashAction::Tie => self.text(" 동물을 묶었습니다.", " Pet tied."),
            LeashAction::Untie => self.text(" 동물을 풀어줬습니다.", " Pet untied."),
            LeashAction::Lead => self.text(" 동물을 이끕니다.", " Leading your pet."),
            LeashAction::StopLeading => {
                self.text(" 동물 이끌기를 중단했습니다.", " Stopped leading your pet.")
            }
        }
    }
}

impl View {
    pub(super) fn movement_status(&self, world: &World) -> Option<String> {
        let tr = |ko, en| self.language.text(ko, en);
        if let Some(charge) = world.mech_charge() {
            return Some(format!("{} {charge}", tr("로봇 전력", "Mech power")));
        }
        if let Some(mount) = world.ridden_animal() {
            let label =
                if world.native_mount_fear_enabled() && mount.has_monster_flag("COMBAT_MOUNT") {
                    tr("탑승 중 · 전투 훈련", "Riding · Combat trained")
                } else {
                    tr("기승", "Riding")
                };
            return Some(label.into());
        }
        if let Some(air) = world.oxygen() {
            return Some(format!("O₂ {air}s"));
        }
        if world.swimming() {
            return Some(tr("수영", "Swimming").into());
        }
        self.posture(world).map(Into::into)
    }

    /// The name of BN's movement mode while the survivor is low.
    fn posture(&self, world: &World) -> Option<&'static str> {
        match world.posture() {
            Posture::Standing => None,
            Posture::Crouching => Some(self.language.text("앉기", "Crouching")),
            Posture::Prone => Some(self.language.text("엎드리기", "Prone")),
        }
    }

    /// The words of the status line that the web sidebar already shows in its
    /// own rows: safe mode, and how the survivor moves.
    pub(super) fn status_words(&self, session: &Session) -> Vec<&'static str> {
        let world = &session.mission.world;
        (session.safe_mode.enabled)
            .then(|| self.language.text("안전", "SAFE"))
            .into_iter()
            .chain(self.posture(world))
            .chain([self.pace(world)])
            .collect()
    }

    pub(super) fn mobility_panel(&self, session: &Session, cols: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &session.mission.world;
        let menu = &session.mobility;
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        if menu.companion.is_some() {
            return self.companion_panel(session, width);
        }
        if menu.stash_activity {
            return self.stash_activity_panel(session, width);
        }
        if menu.train {
            return self.training_panel(session, width);
        }
        if menu.play {
            return self.play_panel(session, width);
        }
        if menu.feed.is_some() {
            return self.feed_panel(session, width);
        }
        if menu.armor.is_some() {
            return self.armor_panel(session, width);
        }
        if menu.stash.is_some() {
            return self.stash_panel(session, width);
        }
        if menu.bag.is_some() {
            return self.bag_panel(session, width);
        }
        let target = menu.pet_target(world).or_else(|| menu.food_target(world));
        if let (Some(pet), Some(name)) = (target, &menu.pet_name) {
            let old = self.live_monster(&session.mission, pet).2;
            let used = name
                .chars()
                .filter_map(UnicodeWidthChar::width)
                .sum::<usize>();
            return vec![
                self.paint(RUST, line(tr("이름 바꾸기", "RENAME"))),
                line(&format!("{}   {old}", tr("현재 이름", "Current name"))),
                rule.clone(),
                self.paint(
                    MINT,
                    line(&format!("{}   {name}▏", tr("새 이름", "New name"))),
                ),
                line(&format!("{used}/20   {}", tr("표시 칸", "display cells"))),
                rule,
                line(tr(
                    "Enter / . 확정   Backspace 지우기",
                    "Enter / . confirm   Backspace erase",
                )),
                line(tr(
                    "Esc 취소   빈칸으로 확정하면 이름 유지",
                    "Esc cancel   Leave blank to keep the name",
                )),
                line(tr("Esc 후 Q 종료", "Esc then Q quit")),
            ];
        }
        let status = self
            .movement_status(world)
            .unwrap_or_else(|| tr("서 있음", "Standing").into());
        let tile = menu
            .direction
            .and_then(|dir| {
                let p = world.player().neighbor(dir)?;
                let cell = world.map().at(p)?;
                let target = if world.can_see(p) {
                    self.ground_name(cell.furniture.unwrap_or(cell.terrain))
                } else {
                    tr("보이지 않음", "Out of sight")
                };
                Some(format!("{}   {},{}   {target}", arrow(dir), p.x, p.y))
            })
            .unwrap_or_else(|| tr("1–9 인접한 칸 선택", "1–9 choose a neighboring tile").into());
        let leash = menu.leash_choices(world);
        let mounted = world.ridden_animal();
        let selected = menu.direction.and_then(|dir| {
            let p = world.player().neighbor(dir)?;
            world.animal_at(p).filter(|_| world.can_see(p))
        });
        if let Some(mech) = mounted.or(selected).and_then(|m| world.mech_status(m)) {
            return self.mech_panel(session, width, &mech, &tile);
        }
        let mut lines = vec![self.paint(
            RUST,
            line(&format!(
                "{}   {}   {status}",
                tr("이동과 자세", "MOVEMENT"),
                tr("일시 정지", "PAUSED")
            )),
        )];
        let penalty = world.mounted_dodge_penalty();
        let next = world.next_mounted_dodge_penalty();
        if let Some(m) = mounted {
            let mut stats = format!("{} {}   HP {}", tr("속도", "Speed"), world.speed(), m.hp);
            if penalty > 0 && penalty == next {
                stats.push_str(&format!(
                    "   {} −{penalty}",
                    tr("기승 회피", "Mounted dodge")
                ));
            }
            lines.push(self.paint(WATER, line(&stats)));
            lines.push(line(tr(
                "1–9 내릴 방향 선택   D 내리기",
                "1–9 choose an exit   D dismount",
            )));
            if world.native_mount_fear_enabled() {
                let risk = riding::max_spook_chance(world);
                lines.push(self.paint(
                    if risk > 0.0 { AMBER } else { MINT },
                    line(&format!(
                        "{} {risk:.2}%",
                        tr("적 한 명당 최대 낙마 위험", "Highest spook risk per enemy")
                    )),
                ));
                let refused = riding::refused_directions(world);
                if !refused.is_empty() {
                    let keys = refused
                        .into_iter()
                        .map(|d| format!("{}{}", step_key(d), arrow(d)))
                        .collect::<Vec<_>>()
                        .join(" ");
                    lines.push(self.paint(
                        DANGER,
                        line(&format!(
                            "{}   {keys}",
                            tr("적 접근 거부", "Will not approach")
                        )),
                    ));
                }
            }
            if world.native_mount_stairs_enabled() {
                if let Some(hint) = self.stair_hint(&session.mission) {
                    lines.push(self.paint(AMBER, line(hint)));
                }
            }
            if world.mount_webbed() > 0 {
                lines.push(self.paint(
                    DANGER,
                    line(&format!(
                        "{} ×{}   {}",
                        tr("탈것 거미줄", "Mount web"),
                        world.mount_webbed(),
                        if session.mission.scenario_world() {
                            tr("이동 또는 . 으로 탈출 시도", "Move or press . to escape")
                        } else {
                            tr(". / 이동 / @G 탈출", ". / step / @G to escape")
                        }
                    )),
                ));
            }
        } else {
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{} {}   {} {}",
                    tr("속도", "Speed"),
                    world.speed(),
                    tr("수영 비용", "Swim cost"),
                    world.swim_cost().unwrap_or_default()
                )),
            ));
            lines.push(line(tr(
                "U 일어서기   C 앉기   L 엎드리기",
                "U stand   C crouch   L lie prone",
            )));
            lines.push(line(
                if world.animal_mounts_enabled()
                    && ((leash.is_none() && target.is_none()) || selected.is_some())
                {
                    tr("S 수면으로   M 동물 타기", "S surface   M mount animal")
                } else {
                    tr("S 수면으로 올라가기", "S surface in deep water")
                },
            ));
        }
        // Preserve the panel height when mounting or dismounting in under a turn.
        let divider = if penalty == next {
            rule.clone()
        } else {
            let when = if penalty == 0 {
                tr("다음 턴", "next turn")
            } else {
                tr("이번 턴", "this turn")
            };
            self.paint(
                AMBER,
                line(&format!(
                    "{} −{} ({when})",
                    tr("기승 회피", "Mounted dodge"),
                    penalty.max(next)
                )),
            )
        };
        lines.extend([divider, self.paint(MINT, line(&tile))]);
        if leash.is_some() || target.is_some() {
            // Leave room for both tack and leash controls on a small terminal.
            lines.push(line("7 ↖  8 ↑  9 ↗    4 ←  6 →    1 ↙  2 ↓  3 ↘"));
        } else {
            lines.extend([
                line("7 ↖   8 ↑   9 ↗"),
                line("4 ←    @    6 →"),
                line("1 ↙   2 ↓   3 ↘"),
            ]);
        }
        if let Some(m) = mounted.or(selected) {
            let skill = if m.saddled() { 1 } else { 4 };
            let saddle = if !m.is_animal_mount() {
                tr("야생", "Wild")
            } else if world.native_mount_fear_enabled() {
                match (m.has_monster_flag("COMBAT_MOUNT"), m.saddled()) {
                    (true, true) => tr("전투 훈련 · 안장", "Combat trained · Saddled"),
                    (true, false) => tr("전투 훈련 · 맨등", "Combat trained · Bareback"),
                    (false, true) => tr("길들임 · 안장", "Tame · Saddled"),
                    (false, false) => tr("길들임 · 맨등", "Tame · Bareback"),
                }
            } else if m.saddled() {
                tr("안장", "Saddled")
            } else {
                tr("맨등", "Bareback")
            };
            let animal = world
                .pet_display_name(m)
                .unwrap_or_else(|| self.enemy(&session.mission, m.kind).2);
            let ready = mounted.is_some() || menu.direction.is_some_and(|d| world.can_mount(d));
            lines.push(self.paint(
                if ready { MINT } else { DANGER },
                line(&format!(
                    "{saddle}  {} {}/{}  {animal}",
                    tr("생존술", "Survival"),
                    world.skill("survival"),
                    skill
                )),
            ));
            if let Some(care) = world.animal_care(m) {
                let note = if care.too_small {
                    tr("너무 작음", "Too small")
                } else if care.weight_mg > care.capacity_mg.saturating_mul(4) {
                    tr("탑승 불가", "Too heavy")
                } else if care.weight_mg > care.capacity_mg {
                    tr("과적", "Slower")
                } else {
                    ""
                };
                let mut weight = format!(
                    "{} {:.1}/{:.1} kg  {note}",
                    tr("총중량", "Load"),
                    care.weight_mg as f64 / 1_000_000.0,
                    care.capacity_mg as f64 / 1_000_000.0
                );
                if care.well_fed_seconds > 0 {
                    weight.push_str(&format!(
                        "  {} {}m",
                        tr("포만", "Fed"),
                        care.well_fed_seconds.div_ceil(60)
                    ));
                }
                lines.push(line(&weight));
                if mounted.is_none() {
                    let food = match care.food_id {
                        None => tr("맞는 먹이 없음", "No suitable food").to_owned(),
                        Some(_) if !care.can_feed => {
                            tr("특성·기술 부족", "Trait/skill needed").to_owned()
                        }
                        Some(id) => {
                            let item = world.instance(id).expect("carried animal feed");
                            let name = self.language.item_name_of(world, item.kind);
                            format!(
                                "{} #{id} {}",
                                if care.tame {
                                    tr("먹이", "Feed")
                                } else {
                                    tr("길들이기", "Tame")
                                },
                                self.own_name(world, id, name).fit(18)
                            )
                        }
                    };
                    let tack = if !care.tame {
                        tr("먼저 길들이기", "Tame first").to_owned()
                    } else if care.removable {
                        tr("안장 벗기기", "Remove tack").to_owned()
                    } else if m.saddled() {
                        tr("안장 실물 없음", "No physical tack").to_owned()
                    } else if world.skill("survival") < 1 {
                        tr("생존 1 필요", "Survival 1 needed").to_owned()
                    } else if let Some(id) = care.tack_id {
                        format!("{} #{id}", tr("안장 얹기", "Saddle"))
                    } else {
                        tr("안장 없음", "No tack").to_owned()
                    };
                    lines.push(line(&format!("T {food}")));
                    lines.push(line(&format!("H {tack}")));
                }
            }
        } else if leash.is_none() {
            if let Some(pet) = target {
                lines.push(self.paint(WATER, line(self.live_monster(&session.mission, pet).2)));
            } else {
                lines.push(line(tr(
                    "먼저 1–9로 방향을 선택하세요.",
                    "Choose a direction with 1–9 first.",
                )));
            }
        }
        if let Some(pet) = leash {
            let state = pet.state;
            let label = if state.tied && state.leading {
                tr("묶임 · 이끄는 중", "Tied · Leading")
            } else if state.tied {
                tr("묶임", "Tied")
            } else if state.leading {
                tr("이끌어감", "Leading")
            } else if state.leashed {
                tr("목줄 착용", "Leashed")
            } else {
                tr("목줄 없음", "No leash")
            };
            let source = if let Some(id) = state.rope {
                format!(" #{id}")
            } else if state.native_rope {
                tr(" · 원래 목줄", " · Original leash").to_owned()
            } else {
                String::new()
            };
            let pet_name = pet
                .custom_name
                .unwrap_or_else(|| self.enemy(&session.mission, pet.kind).2);
            lines.push(self.paint(WATER, line(&format!("{label}{source}   {pet_name}"))));
            let mut hints = pet
                .actions
                .iter()
                .map(|(key, action)| {
                    format!(
                        "{} {}",
                        key.to_ascii_uppercase(),
                        self.language.leash_action(*action)
                    )
                })
                .collect::<Vec<_>>();
            if let Some(&id) = pet.ropes.get(pet.index) {
                if pet.ropes.len() > 1 {
                    hints.push(tr("[ ] 줄 선택", "[ ] rope").to_owned());
                }
                if let Some(rope) = world.instance(id) {
                    hints.push(format!(
                        "#{id} {}",
                        self.instance_name(&session.mission, rope)
                    ));
                }
            }
            if hints.is_empty() {
                hints.push(
                    if state.leashed || state.tied {
                        tr("동물에게 닿지 않습니다.", "Pet out of reach.")
                    } else {
                        tr("목줄로 쓸 줄이 없습니다.", "No suitable rope.")
                    }
                    .to_owned(),
                );
            }
            lines.push(self.paint(AMBER, line(&hints.join("   "))));
        }
        let mut commands = self.language.livestock_commands(session);
        commands.extend(self.language.pet_commands(session));
        commands.extend(self.language.shutdown_command(session));
        if !commands.is_empty() {
            let commands = commands
                .into_iter()
                .map(|(key, label)| format!("{} {label}", key.to_ascii_uppercase()))
                .collect::<Vec<_>>();
            for row in commands.chunks(4) {
                lines.push(self.paint(AMBER, line(&row.join("   "))));
            }
        }
        if mounted.is_none()
            && lines.len() + usize::from(menu.blocked) + 3 > usize::from(super::MIN_ROWS) - 3
        {
            lines.push(line(tr(
                "G 타고 넘기   V 뛰어넘기   F 밀기   B 당기기",
                "G climb over   V vault   F push   B pull",
            )));
        } else if mounted.is_none() {
            lines.push(self.paint(
                AMBER,
                line(tr("G 타고 넘기   V 뛰어넘기", "G climb over   V vault")),
            ));
            lines.push(line(tr(
                "F 가구 밀기   B 가구 당기기",
                "F push furniture   B pull furniture",
            )));
        }
        // A horse can have food, tack, a leash and a name at once.
        // Reserve the last rows for a blocked action and the exit keys.
        if lines.len() + usize::from(menu.blocked) + 2 <= usize::from(super::MIN_ROWS) - 3 {
            lines.push(rule);
        }
        if menu.blocked {
            lines.push(self.paint(
                DANGER,
                line(tr(
                    "현재 위치와 자세로는 할 수 없습니다.",
                    "Cannot do that from here in this posture.",
                )),
            ));
        }
        lines.push(line(tr(
            "_ / Esc 닫기   P 저장   R 재시작   Q 종료",
            "_ / Esc back   P save   R restart   Q quit",
        )));
        lines
    }
}
