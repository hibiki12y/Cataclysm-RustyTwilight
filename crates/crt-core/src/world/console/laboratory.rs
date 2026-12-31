//! The commands of the laboratories, bunkers and offices (BN
//! `computer_session::action_*`): what each does to the map and what the screen
//! says. All of them need [`gates::W_CONSOLE_ACTIONS`].

use anyhow::{Context, Result};

use super::{commands::Missing, PageText, TerminalReport};
use crate::{
    overmap::{OterMatch, TerrainTarget},
    world::{environment::RadiationProtection, gates, items::Spot, World},
    Cell, ExplosionStats, FieldKind, Point, TimedEventKind,
};

/// A command that works on the world.
#[derive(Clone, Copy)]
pub(super) enum Station {
    Sample,
    /// Alarm and containment glass within the radius.
    Release(u32),
    BloodAnal,
    DataAnal,
    Irradiator,
    Conveyor,
    Shutters,
    ExtractRadSource,
    /// The texts of these snippet categories, one after another.
    Messages(&'static [&'static str]),
    SrcfSeal,
    Maps,
    MapSewer,
    MapSubway,
    AmigaraLog,
    AmigaraStart,
    Cascade,
    MissDisarm,
    SrcfElevator,
    /// The way to the refugee center.
    Refuge,
}

impl Station {
    /// The reason in a game without the wave of these commands.
    pub(super) fn older_reason(self) -> Missing {
        match self {
            Self::Maps | Self::MapSewer | Self::MapSubway => Missing::Maps,
            Self::Refuge => Missing::RefugeeCenter,
            _ => Missing::Laboratory,
        }
    }

    /// BN moves, with the 30 of every command.
    pub(super) fn cost(self) -> u32 {
        match self {
            Self::Release(_) | Self::Messages(_) | Self::SrcfSeal | Self::AmigaraStart => 30,
            Self::Cascade | Self::MissDisarm | Self::SrcfElevator | Self::Refuge => 30,
            Self::Sample | Self::DataAnal | Self::Irradiator => 60,
            Self::Maps | Self::MapSewer | Self::MapSubway => 60,
            Self::BloodAnal => 100,
            Self::AmigaraLog => 150,
            Self::Conveyor | Self::Shutters | Self::ExtractRadSource => 330,
        }
    }
}

/// The lines of a screen in Korean and English.
type Lines = Vec<(String, String)>;

fn say(lines: &mut Lines, ko: &str, en: &str) {
    lines.push((ko.to_owned(), en.to_owned()));
}

/// BN looks at the loaded map, about five overmap squares to each side.
const BUBBLE: u16 = 66;
/// BN `points_in_radius` of the irradiator, conveyor and extraction.
const PLANT: u16 = 10;
/// The shortest delay of the horrors after the command.
const AMIGARA_DELAY: u32 = 10;

impl<'a> World<'a> {
    /// The squares up to `reach` from `center` in both directions, row by row.
    fn block(&self, center: Point, reach: u16) -> Vec<Point> {
        let mut squares = Vec::new();
        for y in center.y.saturating_sub(reach)..=center.y.saturating_add(reach) {
            for x in center.x.saturating_sub(reach)..=center.x.saturating_add(reach) {
                let p = Point { x, y };
                if self.map.at(p).is_some() {
                    squares.push(p);
                }
            }
        }
        squares
    }

    pub(super) fn ground_squares(&self, terrain: &str, center: Point, reach: u16) -> Vec<Point> {
        let mut found = self.block(center, reach);
        found.retain(|&p| self.map.at(p).is_some_and(|c| c.terrain.id == terrain));
        found
    }

    /// A new item on a square, the survivor's own included.
    fn drop_new(&mut self, p: Point, id: &str, count: u16) -> Result<()> {
        let kind = self.map.catalog().item_kind(id).context("missing item")?;
        self.place_ground_stack(p, kind, count)
    }

    fn ground_ids(&self, p: Point) -> Vec<u64> {
        self.instances()
            .filter(|item| item.position == Some(p))
            .map(|item| item.id)
            .collect()
    }

    /// Run a command and say what the screen shows.
    pub(super) fn run_station(
        &mut self,
        at: Point,
        record: u64,
        station: Station,
    ) -> Result<(TerminalReport, Option<PageText>)> {
        let mut lines = Lines::new();
        match station {
            Station::Sample => {
                self.take_sewage_samples()?;
                say(
                    &mut lines,
                    "하수 표본을 받았습니다.",
                    "Sewage samples taken.",
                );
            }
            Station::Release(radius) => {
                self.noise(self.player, 80, self.elapsed_moves);
                self.turn_doors("t_reinforced_glass", "t_thconc_floor", radius)?;
                say(
                    &mut lines,
                    "격리 차폐막이 열렸습니다.",
                    "Containment shields opened.",
                );
            }
            Station::BloodAnal => self.analyze_blood(&mut lines),
            Station::DataAnal => self.analyze_data(&mut lines)?,
            Station::Irradiator => {
                if self.irradiate_platforms(&mut lines)? {
                    self.spend_commands(at, record, None)?;
                    self.shut_down_consoles()?;
                }
            }
            Station::Conveyor => self.run_conveyor(&mut lines)?,
            Station::Shutters => {
                self.toggle_shutters()?;
                say(&mut lines, "셔터를 전환합니다.", "Toggling shutters.");
            }
            Station::ExtractRadSource => self.extract_source(at, record, &mut lines)?,
            Station::Messages(categories) => {
                for category in categories {
                    self.print_snippet(category, &mut lines);
                }
            }
            Station::SrcfSeal => {
                say(&mut lines, "폭탄 점화됨", "Charges Detonated");
                say(
                    &mut lines,
                    "예비 발전기 기동 실패",
                    "Backup Generator Power Failing",
                );
                say(&mut lines, "즉시 대피하십시오!", "Evacuate Immediately!");
                self.seal_sarcophagus()?;
                self.spend_commands(at, record, None)?;
                self.shut_down_consoles()?;
            }
            Station::Maps => {
                // Every terrain id has a letter, so this shows all of them.
                let all: Vec<_> = ('a'..='z')
                    .map(|c| target(&c.to_string(), OterMatch::Contains))
                    .collect();
                self.reveal_terrain(self.atlas_position(), 40, &all);
                say(
                    &mut lines,
                    "지상 지도를 내려받았습니다.  비정상 접근 오류가 기록되었습니다.",
                    "Surface map data downloaded.  Local anomalous-access error logged.",
                );
                self.spend_commands(at, record, Some(&["maps"]))?;
                self.raise_alert(at, record);
            }
            Station::MapSewer => {
                let sewers = [
                    target("sewer", OterMatch::Type),
                    target("sewage", OterMatch::Prefix),
                ];
                self.reveal_terrain_at(self.atlas_position(), self.elevation(), 60, &sewers);
                say(
                    &mut lines,
                    "하수도 지도를 내려받았습니다.",
                    "Sewage map data downloaded.",
                );
                self.spend_commands(at, record, Some(&["map_sewer"]))?;
            }
            Station::MapSubway => {
                let subways = [
                    target("subway", OterMatch::Type),
                    target("lab_train_depot", OterMatch::Contains),
                ];
                self.reveal_terrain_at(self.atlas_position(), self.elevation(), 60, &subways);
                say(
                    &mut lines,
                    "지하철 지도를 내려받았습니다.",
                    "Subway map data downloaded.",
                );
                self.spend_commands(at, record, Some(&["map_subway"]))?;
            }
            Station::Cascade => {
                self.resonance_cascade()?;
                say(
                    &mut lines,
                    "공명 폭포를 일으켰습니다.",
                    "Resonance cascade activated.",
                );
            }
            Station::MissDisarm => {
                say(
                    &mut lines,
                    "핵 미사일이 비활성화되었습니다!",
                    "Nuclear missile disarmed!",
                );
                self.spend_commands(at, record, None)?;
                self.shut_down_consoles()?;
            }
            Station::SrcfElevator => self.power_elevator(&mut lines)?,
            Station::Refuge => self.find_refugee_center(&mut lines)?,
            Station::AmigaraLog => self.read_amigara_log(&mut lines),
            Station::AmigaraStart => {
                self.schedule_event(TimedEventKind::Amigara, AMIGARA_DELAY)?;
                self.spend_commands(at, record, Some(&["amigara_start"]))?;
                say(&mut lines, "작업을 시작합니다.", "Operation started.");
            }
        }
        Ok((TerminalReport::Ran, Some(PageText::Lines(lines))))
    }

    /// BN `computer::remove_option`: the first command of each name. None is
    /// `options.clear()`.
    pub(super) fn spend_commands(
        &mut self,
        at: Point,
        record: u64,
        actions: Option<&[&str]>,
    ) -> Result<()> {
        let listed: Vec<String> = self
            .console_record(at)?
            .options
            .iter()
            .map(|option| option.action.clone())
            .collect();
        let state = self.changed(at, record);
        let mut wanted = actions.map(<[&str]>::to_vec);
        for (place, action) in listed.iter().enumerate() {
            let place = u16::try_from(place).context("too many commands")?;
            if state.spent.contains(&place) {
                continue;
            }
            if let Some(wanted) = &mut wanted {
                let Some(found) = wanted.iter().position(|name| name == action) else {
                    continue;
                };
                wanted.remove(found);
            }
            state.opened.remove(&place);
            state.spent.insert(place);
        }
        Ok(())
    }

    fn find_refugee_center(&mut self, lines: &mut Lines) -> Result<()> {
        use crate::{community::REFUGEE_MISSION, world::survey::offset_bearing, Direction::*};
        let Some((east, north)) = self.call_refugee_center()? else {
            say(
                lines,
                "주소가 어디인지 잘 모르겠습니다...",
                "You don't know where the address could be…",
            );
            return Ok(());
        };
        // Keep legacy region distances and bearings. On the overmap use
        // BN's actual octant and the world's circular-distance option.
        let (far, way) = if self.scenario_origin().is_some() {
            let offset = Point {
                x: u16::try_from(east.unsigned_abs())?,
                y: u16::try_from(north.unsigned_abs())?,
            };
            let far = self.distance_to(Point { x: 0, y: 0 }, offset);
            (u32::from(far), self.scenario_bearing(REFUGEE_MISSION))
        } else {
            let far = east.unsigned_abs().max(north.unsigned_abs());
            (
                far,
                offset_bearing(i64::from(east.signum()), -i64::from(north.signum())),
            )
        };
        let way = match way {
            Some(NorthEast) => ("북동", "NE"),
            Some(SouthEast) => ("남동", "SE"),
            Some(East) => ("동", "E"),
            Some(NorthWest) => ("북서", "NW"),
            Some(SouthWest) => ("남서", "SW"),
            Some(West) => ("서", "W"),
            Some(North) => ("북", "N"),
            Some(South) => ("남", "S"),
            None => ("여기", "here"),
        };
        lines.push((
            format!("피난민 센터를 찾았습니다!  위치: {far} {}", way.0),
            format!("REFUGEE CENTER FOUND!  LOCATION: {far} {}", way.1),
        ));
        say(
            lines,
            "문의 사항은 비상관리국 공보실로 연락하십시오.",
            "IF YOU HAVE ANY FEEDBACK CONCERNING YOUR VISIT PLEASE CONTACT THE \
             DEPARTMENT OF EMERGENCY MANAGEMENT PUBLIC AFFAIRS OFFICE.",
        );
        say(
            lines,
            "지역 사무소: 오전 9시 - 오후 4시, 555-0164",
            "THE LOCAL OFFICE CAN BE REACHED BETWEEN THE HOURS OF 9AM AND 4PM AT 555-0164.",
        );
        Ok(())
    }

    fn print_snippet(&mut self, category: &str, lines: &mut Lines) {
        let texts = self.map.catalog().terminal_texts.get(category);
        if texts.is_empty() {
            return;
        }
        let seed = self.elapsed_moves ^ lines.len() as u64;
        let text = &texts[crate::random::Random(seed).below(texts.len() as u64) as usize];
        lines.push((text.clone(), text.clone()));
    }

    fn read_amigara_log(&mut self, lines: &mut Lines) {
        let (x, y) = (self.player.x / 12, self.player.y / 12);
        lines.push((
            format!("NEPower 광산({x}:{y}) 기록"),
            format!("NEPower Mine({x}:{y}) Log"),
        ));
        for category in ["amigara1", "amigara2", "amigara3"] {
            self.print_snippet(category, lines);
        }
        say(lines, "AMIGARA 계획", "AMIGARA PROJECT");
        self.print_snippet("amigara4", lines);
        say(lines, "파일이 손상되었습니다.", "FILE CORRUPTED");
    }

    /// Sewage from every pump into a vessel on each counter next to it, or
    /// onto the counter.
    fn take_sewage_samples(&mut self) -> Result<()> {
        let Some(sewage) = self.map.catalog().item_kind("sewage") else {
            return Ok(());
        };
        for pump in self.ground_squares("t_sewage_pump", self.player, BUBBLE) {
            for counter in self.block(pump, 1) {
                let is_counter = self
                    .map
                    .at(counter)
                    .and_then(|c| c.furniture)
                    .is_some_and(|f| f.id == "f_counter");
                if !is_counter {
                    continue;
                }
                // BN takes no open vessel here.
                let seals = |id| {
                    self.instance(id)
                        .and_then(|it| self.item_definition(it.kind)?.container)
                        .is_some_and(|slot| slot.seals)
                };
                let vessel = self
                    .ground_ids(counter)
                    .into_iter()
                    .find(|&id| seals(id) && self.remaining_charges(id, sewage) > 0);
                match vessel {
                    Some(id) if self.contents(id).is_some() => self.top_up_vessel(id, 1),
                    Some(id) => {
                        self.fill_empty_vessel(id, sewage, 1)?;
                    }
                    None => self.place_item(counter, sewage, 1)?,
                }
            }
        }
        Ok(())
    }

    fn analyze_blood(&mut self, lines: &mut Lines) {
        for p in self.block(self.player, 2) {
            let centrifuge = self
                .map
                .at(p)
                .and_then(|c| c.furniture)
                .is_some_and(|f| f.id == "f_centrifuge");
            if !centrifuge {
                continue;
            }
            let ids = self.ground_ids(p);
            let bodies = self.corpses().filter(|body| body.position == p).count();
            if ids.is_empty() && bodies == 0 {
                say(
                    lines,
                    "오류: 원심분리기에 표본을 넣으십시오.",
                    "ERROR: Please place sample in centrifuge.",
                );
                continue;
            }
            if ids.len() + bodies > 1 {
                say(
                    lines,
                    "오류: 원심분리기에는 표본 하나만 두십시오.",
                    "ERROR: Please remove all but one sample from centrifuge.",
                );
                continue;
            }
            let Some(liquid) = ids.first().and_then(|&id| self.contents(id)) else {
                say(
                    lines,
                    "오류: 혈액 표본이 든 용기만 사용하십시오.",
                    "ERROR: Please only use container with blood sample.",
                );
                continue;
            };
            let name = self.item_id(liquid.kind);
            let def = self.map.catalog().item_definition(name);
            if !def.is_some_and(|def| def.flags.contains("IS_BLOOD")) {
                say(
                    lines,
                    "오류: 혈액 표본만 사용하십시오.",
                    "ERROR: Please only use blood samples.",
                );
            } else if name == "blood_tainted" {
                say(
                    lines,
                    "결과: 알 수 없는 병원체를 발견했습니다.  병원체가 적혈구와 백혈구에 결합해 있습니다.",
                    "Result: Unknown pathogen found.  Pathogen bonded to erythrocytes and leukocytes.",
                );
                say(
                    lines,
                    "자료 내려받기는 아직 지원하지 않습니다.",
                    "Downloading the data is not supported yet.",
                );
            } else if name == "blood" {
                say(
                    lines,
                    "결과: 사람의 혈액입니다.  병원체가 없습니다.",
                    "Result: Human blood, no pathogens found.",
                );
            } else {
                say(
                    lines,
                    "결과: 알 수 없는 혈액형입니다.  판정할 수 없습니다.",
                    "Result: Unknown blood type.  Test non-conclusive.",
                );
            }
        }
    }

    fn analyze_data(&mut self, lines: &mut Lines) -> Result<()> {
        for p in self.ground_squares("t_floor_blue", self.player, 2) {
            say(lines, "자료 처리 중", "PROCESSING DATA");
            let ids = self.ground_ids(p);
            let bodies = self.corpses().filter(|body| body.position == p).count();
            if ids.is_empty() && bodies == 0 {
                say(
                    lines,
                    "오류: 스캔 구역에 메모리 뱅크를 두십시오.",
                    "ERROR: Please place memory bank in scan area.",
                );
                continue;
            }
            if ids.len() + bodies > 1 {
                say(
                    lines,
                    "오류: 한 번에 하나만 스캔하십시오.",
                    "ERROR: Please only scan one item at a time.",
                );
                continue;
            }
            let id = ids.first().copied();
            let name = id
                .and_then(|id| self.instance(id))
                .map_or("", |item| self.item_id(item.kind));
            match name {
                "black_box" => {
                    say(
                        lines,
                        "메모리 뱅크: 군용 헥스론 암호화.  녹취록을 인쇄합니다.",
                        "Memory Bank: Military Hexron Encryption.  Printing Transcript",
                    );
                    self.drop_new(self.player, "black_box_transcript", 1)?;
                }
                "usb_drive" if id.is_some_and(|id| !self.has_recording(id)) => say(
                    lines,
                    "오류: 메모리 뱅크가 비어 있습니다.",
                    "ERROR: Memory bank is empty.",
                ),
                "usb_drive" => say(
                    lines,
                    "메모리 뱅크: 암호화되지 않음.  특별한 내용이 없습니다.",
                    "Memory Bank: Unencrypted.  Nothing of interest.",
                ),
                _ => say(
                    lines,
                    "오류: 메모리 뱅크가 파손되었거나 없습니다.",
                    "ERROR: Memory bank destroyed or not present.",
                ),
            }
        }
        Ok(())
    }

    /// Returns whether the electronics of a bomb on a platform blew up.
    fn irradiate_platforms(&mut self, lines: &mut Lines) -> Result<bool> {
        let platforms = self.ground_squares("t_rad_platform", self.player, PLANT);
        if platforms.is_empty() {
            say(
                lines,
                "치명적 오류: 방사선 조사대가 응답하지 않습니다.",
                "CRITICAL ERROR:  RADIATION PLATFORM UNRESPONSIVE.",
            );
        }
        let slot = self.player.x as usize;
        let mut rolls = self.lifecycle_rolls(slot, self.elapsed_moves, b"console_irradiator");
        for platform in platforms {
            let ids = self.ground_ids(platform);
            if ids.is_empty() {
                say(
                    lines,
                    "오류: 조사대가 비어 있습니다.",
                    "ERROR: Processing platform empty.",
                );
                continue;
            }
            self.work(self.elapsed_cost(300))?;
            for id in ids {
                let Some(item) = self.instance(id) else {
                    continue;
                };
                let name = self.item_id(item.kind).to_owned();
                if matches!(name.as_str(), "mininuke" | "mininuke_act" | "c4") {
                    self.irradiator_meltdown(platform, id, &mut rolls, lines)?;
                    return Ok(true);
                }
                let irradiated = self.map.catalog().item_kind(&format!("irradiated_{name}"));
                if let Some(to) = irradiated {
                    self.retype(id, to);
                }
                self.spread_radiation(platform, &mut rolls, (20, 50));
                if self.map.sees(self.player, platform) {
                    let dose = 5 + rolls.below(21) as u16;
                    self.dose_survivor(dose / self.player_distance(platform));
                }
            }
            say(
                lines,
                "처리 중…  주기가 끝났습니다.",
                "PROCESSING…  CYCLE COMPLETE.",
            );
            if let Some(level) = self.radiation_at(platform) {
                lines.push((
                    format!("조사대의 가이거 계수: {level} mSv/h."),
                    format!("GEIGER COUNTER @ PLATFORM: {level} mSv/h."),
                ));
            }
        }
        Ok(false)
    }

    fn player_distance(&self, p: Point) -> u16 {
        self.player
            .x
            .abs_diff(p.x)
            .max(self.player.y.abs_diff(p.y))
            .max(1)
    }

    fn dose_survivor(&mut self, dose: u16) {
        let dose = match self.radiation_protection() {
            RadiationProtection::Immune => 0,
            RadiationProtection::Resistant => dose / 4,
            _ => dose,
        };
        self.expose_to_radiation(dose);
    }

    /// The source on the square and, thinned by distance, around it.
    fn spread_radiation(
        &mut self,
        source: Point,
        rolls: &mut crate::random::Random,
        (low, high): (u32, u32),
    ) {
        let span = u64::from(high - low + 1);
        let amount = low + rolls.below(span) as u32;
        self.contaminate(source, amount);
        for p in self.block(source, 5) {
            let far = source.x.abs_diff(p.x).max(source.y.abs_diff(p.y)).max(1);
            let amount = low + rolls.below(span) as u32;
            self.contaminate(p, amount / u32::from(far));
        }
    }

    fn irradiator_meltdown(
        &mut self,
        platform: Point,
        charge: u64,
        rolls: &mut crate::random::Random,
        lines: &mut Lines,
    ) -> Result<()> {
        for (ko, en) in [
            (
                "경고 [409]: 주 감지기 정지!",
                "WARNING [409]: Primary sensors offline!",
            ),
            ("  >> 방사선 급증을 감지!", "  >> Radiation spike detected!"),
            (
                "경고 [912]: 치명적 고장!  오염 감지!",
                "WARNING [912]: Catastrophic malfunction!  Contamination detected!",
            ),
            (
                "비상 절차 [1]: 대피.  대피.  대피.",
                "EMERGENCY PROCEDURE [1]:  Evacuate.  Evacuate.  Evacuate.",
            ),
        ] {
            say(lines, ko, en);
        }
        self.dismiss_item(charge);
        // BN `explosion( dest, 40 )`.
        self.blast_at(platform, ExplosionStats::pressure(5, 1), self.elapsed_moves);
        self.noise(self.player, 90, self.elapsed_moves);
        self.make_rubble(platform)?;
        // 100 of gas in clouds of the thickest level.
        let mut cloud = self.block(platform, 3);
        cloud.retain(|&p| self.map.standing_cost(p).is_some());
        cloud.sort_by_key(|p| {
            (
                platform.x.abs_diff(p.x).max(platform.y.abs_diff(p.y)),
                p.y,
                p.x,
            )
        });
        for p in cloud.into_iter().take(33) {
            self.add_field(p, FieldKind::NuclearGas, 3)?;
        }
        self.turn_around(platform, "t_water_pool", "t_sewage", 8)?;
        let burst = 50 + rolls.below(451) as u32;
        self.contaminate(platform, burst);
        self.spread_radiation(platform, rolls, (50, 500));
        let (low, high) = if self.map.sees(self.player, platform) {
            (50u16, 250u16)
        } else {
            (20, 100)
        };
        let dose = low + rolls.below(u64::from(high - low) + 1) as u16;
        self.dose_survivor(dose / self.player_distance(platform));
        Ok(())
    }

    /// BN `map::translate_radius` within the overmap square of `center`.
    pub(in crate::world) fn turn_around(
        &mut self,
        center: Point,
        from: &str,
        to: &str,
        radius: u32,
    ) -> Result<()> {
        let squares: Vec<_> = self
            .ground_squares(from, center, radius as u16)
            .into_iter()
            .filter(|&p| super::commands::within(center, p, radius))
            .collect();
        for p in squares {
            self.replace_terrain(p, to)?;
        }
        Ok(())
    }

    fn replace_terrain(&mut self, p: Point, to: &str) -> Result<()> {
        let terrain = self.map.catalog().terrain(to).context("missing terrain")?;
        let cell = self.map.at(p).context("outside the map")?;
        self.edit_site(p, Cell { terrain, ..cell });
        Ok(())
    }

    /// BN `make_rubble`: dirt with rock rubble on it.
    fn make_rubble(&mut self, p: Point) -> Result<()> {
        let data = self.map.catalog();
        let terrain = data.terrain("t_dirt").context("missing dirt")?;
        let furniture = data.furniture("f_rubble_rock");
        self.edit_site(p, Cell { terrain, furniture });
        Ok(())
    }

    fn run_conveyor(&mut self, lines: &mut Lines) -> Result<()> {
        let bay = |w: &Self, id| w.ground_squares(id, w.player, PLANT).pop();
        let (Some(platform), Some(loading), Some(unloading)) = (
            bay(self, "t_rad_platform"),
            bay(self, "t_floor_red"),
            bay(self, "t_floor_green"),
        ) else {
            say(
                lines,
                "컨베이어 벨트 고장.  정비 팀에 문의하십시오.",
                "Conveyor belt malfunction.  Consult maintenance team.",
            );
            return Ok(());
        };
        let leaving = self.ground_ids(platform);
        let coming = self.ground_ids(loading);
        if leaving.is_empty() {
            say(
                lines,
                "조사대에 물건이 없습니다.",
                "No items detected at: PLATFORM.",
            );
        } else {
            say(
                lines,
                "물건 이동: 조사대 --> 하역장.",
                "Moving items: PLATFORM --> UNLOADING BAY.",
            );
        }
        for id in leaving {
            self.relocate(id, Spot::Ground(platform), unloading)?;
        }
        if coming.is_empty() {
            say(
                lines,
                "적재장에 물건이 없습니다.",
                "No items detected at: LOADING BAY.",
            );
        } else {
            say(
                lines,
                "물건 이동: 적재장 --> 조사대.",
                "Moving items: LOADING BAY --> PLATFORM.",
            );
        }
        for id in coming {
            self.relocate(id, Spot::Ground(loading), platform)?;
        }
        say(
            lines,
            "컨베이어 벨트 주기가 끝났습니다.",
            "Conveyor belt cycle complete.",
        );
        Ok(())
    }

    /// BN `translate_radius` with `toggle_between`.
    fn toggle_shutters(&mut self) -> Result<()> {
        const OPEN: &str = "t_reinforced_glass_shutter_open";
        const SHUT: &str = "t_reinforced_glass_shutter";
        let center = self.player;
        let found: Vec<_> = self
            .block(center, 8)
            .into_iter()
            .filter(|&p| super::commands::within(center, p, 8))
            .filter_map(|p| match self.map.at(p)?.terrain.id.as_str() {
                OPEN => Some((p, SHUT)),
                SHUT => Some((p, OPEN)),
                _ => None,
            })
            .collect();
        for (p, to) in found {
            self.replace_terrain(p, to)?;
        }
        Ok(())
    }

    fn extract_source(&mut self, at: Point, record: u64, lines: &mut Lines) -> Result<()> {
        let platform = self.ground_squares("t_rad_platform", self.player, PLANT);
        let Some(&platform) = platform.last() else {
            say(
                lines,
                "오류!  방사선 조사대가 응답하지 않습니다.",
                "ERROR!  Radiation platform unresponsive.",
            );
            return Ok(());
        };
        let slot = self.player.x as usize;
        let mut rolls = self.lifecycle_rolls(slot, self.elapsed_moves, b"console_extract");
        let count = 8 + rolls.below(8) as u16;
        self.drop_new(platform, "cobalt_60", count)?;
        self.turn_doors("t_rad_platform", "t_concrete", 8)?;
        self.spend_commands(at, record, Some(&["irradiator", "extract_rad_source"]))?;
        say(
            lines,
            "추출 절차가 끝났습니다.",
            "Extraction sequence complete.",
        );
        Ok(())
    }

    /// BN `action_srcf_seal`: rubble over the elevators, vats, glass and sewage
    /// works, and blasts at the elevators, vats and pumps.
    fn seal_sarcophagus(&mut self) -> Result<()> {
        for p in self.block(self.player, BUBBLE) {
            let Some(cell) = self.map.at(p) else {
                continue;
            };
            let terrain = cell.terrain.id.as_str();
            let vat = cell.furniture.is_some_and(|f| f.id == "f_cloning_vat");
            let blast = match terrain {
                "t_sewage_pump" => Some(6),
                "t_elevator" => Some(5),
                _ => vat.then_some(5),
            };
            let buried = matches!(
                terrain,
                "t_wall_glass" | "t_sewage_pipe" | "t_sewage" | "t_grate"
            );
            if blast.is_none() && !buried {
                continue;
            }
            self.make_rubble(p)?;
            if let Some(damage) = blast {
                if self.hp > 0 {
                    let stats = ExplosionStats::pressure(damage, 1);
                    self.blast_at(p, stats, self.elapsed_moves);
                }
            }
        }
        Ok(())
    }

    /// Whether this world has the commands of this module.
    pub(super) fn has_console_stations(&self) -> bool {
        self.in_wave(gates::W_CONSOLE_ACTIONS)
    }
}

fn target(name: &str, matching: OterMatch) -> TerrainTarget {
    TerrainTarget {
        name: name.to_owned(),
        matching,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{catalog::checkout::data, overmap::RegionCoord, Calendar, MapSpec, Survivor, Wave};
    use serde_json::json;

    /// Refugee center directions use +y as south, so a survivor south of the
    /// center sees N/NE and a survivor north sees S/SE in Korean and English.
    #[test]
    fn refugee_center_direction_uses_north_for_positive_y_and_south_for_negative_y() {
        let data = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["...", "...", "..."],
            "fill_ter": "t_floor",
            "terrain": {}
        }))
        .unwrap();
        let floor = || World::new(spec.build(data).unwrap(), Point { x: 1, y: 1 }).unwrap();
        let mut world = floor();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.set_survivor(Survivor::new(data)).unwrap();
        world.seed_combat(42);
        world.enable_settlement(Calendar::default()).unwrap();
        world
            .enable_community(data.community_catalog().unwrap())
            .unwrap();
        world.offer_refuge(1);
        for (x, y, ko, en) in [
            (0, 2, "2 북동", "2 NE"),
            (1, 2, "2 북", "2 N"),
            (0, -2, "2 남동", "2 SE"),
            (1, -2, "2 남", "2 S"),
        ] {
            let zone = RegionCoord::new(x, y).zone_id();
            world.enter_zone(&zone, Some(floor())).unwrap();
            let mut lines = Vec::new();
            world.find_refugee_center(&mut lines).unwrap();
            assert_eq!(lines[0].0, format!("피난민 센터를 찾았습니다!  위치: {ko}"));
            assert_eq!(lines[0].1, format!("REFUGEE CENTER FOUND!  LOCATION: {en}"));
        }
    }

    /// What: the sewage console fills a jar on the counter and no bucket.
    /// Why: BN `computer_session::action_get_sewage` asks for a vessel with a
    /// lid, unlike almost every other place that hands out a liquid.
    /// How: put a bucket and then a jar on a counter beside the pump.
    #[test]
    fn a_sewage_sample_goes_into_a_jar_and_not_into_a_bucket() {
        let data = data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["...", ".PC", "..."],
            "fill_ter": "t_floor",
            "terrain": {"P": "t_sewage_pump"},
            "furniture": {"C": "f_counter"}
        }))
        .unwrap();
        let mut w = World::new(spec.build(data).unwrap(), Point { x: 0, y: 1 }).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        let counter = Point { x: 2, y: 1 };
        let bucket = w.place_single_by_id(counter, "bucket").unwrap();
        let jar = w.place_single_by_id(counter, "jar_glass").unwrap();
        w.take_sewage_samples().unwrap();
        assert!(w.contents(bucket).is_none());
        assert_eq!(w.contents(jar).unwrap().charges, 1);
    }
}
