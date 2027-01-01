//! The terminal list as data: for each console next to the survivor a header,
//! BN's warning, one row for each command and the screen of the last one.
use crt_core::{
    CommandDenial, CommandView, Direction, HackBlock, HackReport, HackView, MissingCommand,
    PageText, SampleError, TerminalDenial, TerminalReport, TerminalScreen, TerminalView,
    MOVES_PER_TURN,
};
use unicode_width::UnicodeWidthStr;

use super::{
    fit_name,
    marks::Tone,
    panels::{wrap, ListPanel, PanelRow},
    seconds, Language,
};
use crate::{
    controls::{
        console::{row, COMMANDS, HEADER, LOGIN, PAGE, PANEL, WARNING},
        PanelMenu, Session,
    },
    messages::Message,
};

/// The columns of a row at the narrowest screen, which the list does not know.
const ROW: usize = 50;

/// Korean names for frequent commands of BN. Another name stays in English.
const LABELS: &[(&str, &str)] = &[
    ("Contact Us", "연락처"),
    ("Activate Resonance Cascade", "대공명 활성화"),
    ("COMMAND: REACTIVATE ELEVATOR", "명령: 승강기 재가동"),
    ("Disable External Power", "외부 전원 비활성화"),
    ("Disarm Missile", "미사일 해제"),
    ("Emergency Message", "비상 메시지"),
    ("Funeral Toll", "장례식 종소리"),
    ("Gathering Toll", "집회 종소리"),
    ("Lock Door", "문 잠그기"),
    ("Open Vault", "금고 열기"),
    ("Unlock Door", "문 잠금 해제하기"),
    ("View Research Logs", "연구일지 열람"),
    ("Wedding Toll", "결혼식 종소리"),
];

/// Commands that BN asks about first. Their rows run with Y only.
const CONFIRM: &[(&str, &str, &str)] = &[
    (
        "cascade",
        "경고: 공명 폭포는 매우 위험합니다!",
        "WARNING: Resonance cascade carries severe risk!",
    ),
    (
        "extract_rad_source",
        "이 동작은 되돌릴 수 없습니다. 방사성 물질을 추출합니까?",
        "Operation irreversible.  Extract radioactive material?",
    ),
    ("miss_disarm", "미사일 비활성화", "Disarm missile."),
];

fn confirmation(action: &str) -> Option<(&'static str, &'static str)> {
    let found = CONFIRM.iter().find(|(name, ..)| *name == action);
    found.map(|&(_, ko, en)| (ko, en))
}

fn command_enabled(command: &CommandView) -> bool {
    command.denial.is_none() || command.hack.is_some_and(|hack| hack.block.is_none())
}

pub(crate) fn needs_confirmation(command: &CommandView) -> bool {
    command_enabled(command) && confirmation(command.action).is_some()
}

/// Keep examine on this terminal, even when only its header can be read.
pub(crate) fn first_row(direction: usize, view: &TerminalView) -> u64 {
    if view.login.is_some_and(|login| login.block.is_none()) {
        return row(direction, LOGIN);
    }
    let slot = view
        .commands
        .iter()
        .find(|c| u64::from(c.option) < COMMANDS && command_enabled(c))
        .map_or(HEADER, |c| u64::from(c.option));
    row(direction, slot)
}

fn label(language: Language, english: &str) -> String {
    let known = LABELS
        .iter()
        .find(|(en, _)| en.eq_ignore_ascii_case(english));
    known.map_or_else(
        || language.written(english),
        |&(_, ko)| language.text(ko, english).to_owned(),
    )
}

/// What the rows of one terminal need besides its view.
struct Around {
    /// Place of its direction in [`Direction::ALL`].
    direction: usize,
    now: u64,
    /// A homestead console that the old key `z` hacks.
    homestead: bool,
}

pub(crate) fn list(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let mut list = ListPanel::new(PANEL.id, tr("단말기", "Terminal"));
    for view in menu.terminal_views(game) {
        let direction = Direction::ALL
            .into_iter()
            .position(|d| world.player().neighbor(d) == Some(view.at));
        let Some(direction) = direction else {
            continue;
        };
        let around = Around {
            direction,
            now: world.elapsed_moves(),
            homestead: world.firebreak_console(view.at) || world.armory_console(view.at),
        };
        let page = view.page.map(|page| &page.text);
        list.rows.extend(block(language, &view, page, &around, |m| {
            world.elapsed_cost(m)
        }));
    }
    list.action('.', tr("실행", "Run"));
    list
}

fn block(
    language: Language,
    view: &TerminalView,
    page: Option<&PageText>,
    around: &Around,
    elapsed: impl Fn(u32) -> u32,
) -> Vec<PanelRow> {
    let tr = |ko, en| language.text(ko, en);
    let id = |slot| row(around.direction, slot);
    let mut rows = vec![header(language, view, id(HEADER))];
    if view.denial.is_some() {
        return rows;
    }
    let text_row = |slot: u64, text: String| {
        let mut entry = PanelRow::new(id(slot), [text]);
        entry.enabled = false;
        entry
    };
    if let Some(attempt) = view.login {
        rows.push(login_row(language, view, attempt, id(LOGIN), &elapsed));
    }
    if view.security > 0 {
        let warning = match view.access_denied {
            _ if view.blocked_until.is_some() => tr(
                "보안상 일시적으로 접근이 차단되었습니다.",
                "Access is temporarily blocked for security purposes.",
            )
            .to_owned(),
            Some(text) => language.written(text),
            None => tr("오류! 접근 거부됨!", "ERROR!  Access denied!").to_owned(),
        };
        let lines = wrapped(&warning)
            .into_iter()
            .take((PAGE - WARNING) as usize);
        rows.extend(
            (WARNING..)
                .zip(lines)
                .map(|(slot, line)| text_row(slot, line)),
        );
    }
    let commands = view.commands.iter();
    let commands = commands.filter(|c| u64::from(c.option) < COMMANDS);
    rows.extend(commands.map(|command| {
        let detail = detail(language, view, command, around, &elapsed);
        command_row(language, command, id(command.option.into()), detail)
    }));
    let lines = page.map_or_else(Vec::new, |page| screen(language, page));
    let lines = lines.into_iter().take((row(1, 0) - 1 - PAGE) as usize);
    rows.extend((PAGE..).zip(lines).map(|(slot, line)| text_row(slot, line)));
    rows
}

/// The name of the terminal and its security. The security is never cut off:
/// only the name gives way, and the detail has all of it.
fn header(language: Language, view: &TerminalView, id: u64) -> PanelRow {
    let tr = |ko, en| language.text(ko, en);
    let (cell, detail) = match view.denial {
        Some(denial) => {
            let (ko, en) = refusal(denial);
            (tr("단말기", "Terminal").to_owned(), tr(ko, en).to_owned())
        }
        None => {
            let bracket = if view.security > 0 {
                format!("  [{} {}]", tr("보안", "security"), view.security)
            } else {
                String::new()
            };
            let title = language.written(view.name);
            let name = fit_name(&title, ROW - bracket.width());
            (name + &bracket, title)
        }
    };
    let mut entry = PanelRow::new(id, [cell]);
    entry.detail = detail;
    entry.enabled = false;
    entry
}

/// The row that tries to get past the login. It says before Enter what BN
/// asks about: the time, and whether the attempt can pass at all.
fn login_row(
    language: Language,
    view: &TerminalView,
    attempt: HackView,
    id: u64,
    elapsed: &impl Fn(u32) -> u32,
) -> PanelRow {
    let time = seconds(elapsed(attempt.cost).into());
    let cell = language
        .text(
            &format!("보안 우회 ({time}초)"),
            &format!("Bypass security ({time} s)"),
        )
        .to_owned();
    let detail = match attempt.block {
        Some(block) => blocked(language, block),
        None => {
            let mut lines = hopeless(language, attempt);
            let all = view.commands.len();
            if attempt.idle > 0 {
                let some = all.saturating_sub(attempt.idle.into());
                let works = language
                    .text(
                        &format!("명령 {all}개 중 {some}개를 쓸 수 있습니다."),
                        &format!("{some} of {all} commands work."),
                    )
                    .to_owned();
                lines = if lines.is_empty() {
                    works
                } else {
                    format!("{lines} {works}")
                };
            }
            lines
        }
    };
    let mut entry = PanelRow::new(id, [cell]);
    entry.enabled = attempt.block.is_none();
    entry.detail = detail;
    entry
}

/// BN's warning before an attempt that cannot pass, or nothing.
fn hopeless(language: Language, attempt: HackView) -> String {
    let warning = language.text(
        "컴퓨터 기술과 지능이 너무 낮은 탓에 아무리 노력해도 이 보안을 우회할 수 없습니다.",
        "Your computer skill and intelligence are too low to ever bypass this security.",
    );
    if attempt.hopeless {
        warning.to_owned()
    } else {
        String::new()
    }
}

fn blocked(language: Language, block: HackBlock) -> String {
    let (ko, en) = match block {
        HackBlock::Failure => (
            "이 단말기의 보안 장치는 아직 다룰 수 없습니다.",
            "The defenses of this terminal are not supported yet.",
        ),
        HackBlock::Commands => (
            "이 단말기의 명령은 아직 하나도 쓸 수 없습니다.",
            "No command of this terminal works yet.",
        ),
        HackBlock::Job => (
            "의뢰용 단말기입니다. 의뢰 화면에서 조작하세요.",
            "This terminal belongs to a job. Use it from the job screen.",
        ),
    };
    language.text(ko, en).to_owned()
}

fn command_row(language: Language, command: &CommandView, id: u64, detail: String) -> PanelRow {
    let open = command.hack.filter(|hack| hack.block.is_none());
    // Dimming alone does not show without colour.
    let suffix = match (command.denial, open) {
        (None, _) => String::new(),
        (Some(_), Some(hack)) => {
            let security = hack.security;
            language
                .text(
                    &format!(" (해킹 {security})"),
                    &format!(" (hack {security})"),
                )
                .to_owned()
        }
        (Some(_), None) => language.text(" (불가)", " (no)").to_owned(),
    };
    let name = label(language, command.name);
    let cell = fit_name(&name, ROW - suffix.width());
    let cut = cell != name;
    let mut entry = PanelRow::new(id, [cell + &suffix]);
    entry.enabled = command_enabled(command);
    entry.danger = needs_confirmation(command);
    entry.detail = if cut {
        format!("{name}: {detail}")
    } else {
        detail
    };
    entry
}

fn detail(
    language: Language,
    view: &TerminalView,
    command: &CommandView,
    around: &Around,
    elapsed: &impl Fn(u32) -> u32,
) -> String {
    let tr = |ko, en| language.text(ko, en).to_owned();
    let security = view.security;
    match command.denial {
        None => {
            let time = format!(
                "{} {}{}",
                tr("시간", "time"),
                seconds(elapsed(command.cost).into()),
                tr("초", "s")
            );
            match confirmation(command.action) {
                Some((ko, en)) => format!("{} Y: {time}", tr(ko, en)),
                None => time,
            }
        }
        Some(CommandDenial::Login) if around.homestead => tr(
            "거점 메뉴의 Z로 이 단말기를 해킹할 수 있습니다.",
            "Hack this terminal with Z in the homestead menu.",
        ),
        Some(CommandDenial::Login) if view.login.is_some() => tr(
            "먼저 로그인 보안을 우회해야 합니다.",
            "Bypass the security of the login first.",
        ),
        Some(CommandDenial::Login) => language
            .text(
                &format!("보안 {security} 단말기입니다. 로그인하려면 해킹해야 하며, 해킹은 아직 할 수 없습니다."),
                &format!("Security {security}. You must hack the login, which is not possible yet."),
            )
            .to_owned(),
        Some(CommandDenial::Lockout) => {
            let left = view.blocked_until.unwrap_or(around.now).saturating_sub(around.now);
            let minutes = left.div_ceil(60 * u64::from(MOVES_PER_TURN));
            language
                .text(
                    &format!("보안 때문에 {minutes}분 동안 접속이 차단되었습니다."),
                    &format!("Access is blocked for {minutes} more minutes."),
                )
                .to_owned()
        }
        Some(CommandDenial::Password) => match command.hack {
            Some(HackView {
                block: Some(block), ..
            }) => blocked(language, block),
            Some(attempt) => {
                let time = seconds(elapsed(attempt.cost).into());
                let cost = language
                    .text(
                        &format!("암호가 필요합니다. 해킹 {time}초."),
                        &format!("Password required. Hacking takes {time} s."),
                    )
                    .to_owned();
                match hopeless(language, attempt) {
                    warning if warning.is_empty() => cost,
                    warning => format!("{cost} {warning}"),
                }
            }
            None => tr(
                "암호가 필요합니다. 해킹은 아직 할 수 없습니다.",
                "Password required. Hacking is not possible yet.",
            ),
        },
        Some(CommandDenial::Missing(why)) => match why {
            MissingCommand::Maps => tr(
                "지역 지도를 공개하는 기능이 아직 없습니다.",
                "Revealing the area map is not possible yet.",
            ),
            MissingCommand::Turrets => tr(
                "포탑을 끄는 기능이 아직 없습니다.",
                "Switching off the turrets is not possible yet.",
            ),
            MissingCommand::RefugeeCenter => tr(
                "이 게임에는 난민 센터를 둘 곳이 없습니다.",
                "This game has no place for the refugee center.",
            ),
            MissingCommand::Mission => tr(
                "의뢰용 명령입니다. 이 단말기에서는 쓸 수 없습니다.",
                "A mission command. It does not work from this list.",
            ),
            MissingCommand::Laboratory | MissingCommand::Unknown => tr(
                "아직 없는 명령입니다.",
                "This command does not exist here yet.",
            ),
        },
    }
}

pub(crate) fn refusal(denial: TerminalDenial) -> (&'static str, &'static str) {
    match denial {
        TerminalDenial::Riding => (
            "타고 있는 중에는 콘솔을 조작할 수 없습니다.",
            "You cannot use a console while mounted.",
        ),
        TerminalDenial::Illiterate => (
            "컴퓨터 화면을 읽을 수 없습니다!",
            "You can not read a computer screen!",
        ),
        TerminalDenial::Blind => (
            "컴퓨터 화면을 볼 수 없습니다!",
            "You can not see a computer screen!",
        ),
        TerminalDenial::Farsighted => (
            "화면을 보려면 원시용 안경을 착용해야 합니다.",
            "You'll need to put on reading glasses before you can see the screen.",
        ),
        TerminalDenial::Blank => (
            "콘솔에 제대로 된 내용이 표시되지 않습니다.",
            "The console doesn't display anything coherent.",
        ),
    }
}

/// Split at the line breaks of the text first: the painter drops them.
fn wrapped(text: &str) -> Vec<String> {
    text.split('\n').flat_map(|line| wrap(line, ROW)).collect()
}

/// The lines of a screen. The texts of the data come in English, BN's fixed
/// screens are written in both languages.
fn screen(language: Language, page: &PageText) -> Vec<String> {
    let tr = |ko, en| language.text(ko, en);
    match page {
        PageText::Note(Some(text)) => wrapped(&language.written(text)),
        PageText::Lines(lines) => lines
            .iter()
            // A text of the data is the same in both places.
            .flat_map(|(ko, en)| wrapped(&language.written(tr(ko, en))))
            .collect(),
        PageText::Note(None) => wrapped(tr("데이터를 찾을 수 없습니다.", "No data found.")),
        PageText::Recording { number, text } => {
            let heading = language
                .text(
                    &format!("기록 보관소에 접속합니다.  녹음 기록 {number}번을 재생합니다."),
                    &format!("Accessing archive.  Playing audio recording nr {number}."),
                )
                .to_owned();
            wrapped(&format!("{heading}\n{}", language.written(text)))
        }
        PageText::Fixed(TerminalScreen::Emergency) => wrapped(tr(
            "시민 여러분, 생물학 공격이 발생하여 비상사태가\n\
             선포되었습니다.  비상 요원이 곧 도우러 갈 것입니다.\n\
             안전을 위해 아래 지침을 따라 주십시오.\n\
             \n\
             1. 당황하지 마십시오.\n\
             2. 건물 안에 머무르십시오.\n\
             3. 지하실로 대피하십시오.\n\
             4. 지급된 방독면을 착용하십시오.\n\
             5. 다음 지시를 기다리십시오.",
            "GREETINGS CITIZEN.  A BIOLOGICAL ATTACK HAS TAKEN PLACE AND A STATE OF\n\
             EMERGENCY HAS BEEN DECLARED.  EMERGENCY PERSONNEL WILL BE AIDING YOU\n\
             SHORTLY.  TO ENSURE YOUR SAFETY PLEASE FOLLOW THE STEPS BELOW.\n\
             \n\
             1. DO NOT PANIC.\n\
             2. REMAIN INSIDE THE BUILDING.\n\
             3. SEEK SHELTER IN THE BASEMENT.\n\
             4. USE PROVIDED GAS MASKS.\n\
             5. AWAIT FURTHER INSTRUCTIONS.",
        )),
        PageText::Fixed(TerminalScreen::Disconnect) => wrapped(tr(
            "오류: 네트워크 연결 끊김\n\
             네트워크 라우터 또는 프록시에 연결할 수 없습니다.\n\
             이 문제는 시스템 관리자에게 문의하십시오.",
            "ERROR: NETWORK DISCONNECT\n\
             UNABLE TO REACH NETWORK ROUTER OR PROXY.  PLEASE CONTACT YOUR\n\
             SYSTEM ADMINISTRATOR TO RESOLVE THIS ISSUE.",
        )),
        PageText::Fixed(TerminalScreen::Tower) => wrapped(tr(
            "  경고: 무선 송신탑이 응답하지 않습니다.\n\
             \n\
             예비 전력이 송출 요건에 미치지 못합니다.\n\
             비상시에는 현지 주방위군 부대에 연락하여\n\
             발전기 배치 우선권을 받으십시오.",
            "  WARNING, RADIO TOWER IS UNRESPONSIVE.\n\
             \n\
             BACKUP POWER INSUFFICIENT TO MEET BROADCASTING REQUIREMENTS.\n\
             IN THE EVENT OF AN EMERGENCY, CONTACT LOCAL NATIONAL GUARD\n\
             UNITS TO RECEIVE PRIORITY WHEN GENERATORS ARE BEING DEPLOYED.",
        )),
    }
}

/// What the message log says after the command `action`, in BN's words where it
/// has them.
pub(crate) fn done(report: TerminalReport, action: &str) -> Message {
    let (tone, ko, en) = match report {
        TerminalReport::Doors { changed: 0 } => (
            Tone::Warn,
            "주변에 바뀐 문이 없습니다.",
            "No door nearby changed.",
        ),
        TerminalReport::Doors { .. } if action == "open" => {
            (Tone::Good, "문이 열렸습니다.", "Doors opened.")
        }
        TerminalReport::Doors { .. } if action == "lock" => {
            (Tone::Good, "문을 잠갔습니다.", "Lock enabled.")
        }
        TerminalReport::Doors { .. } => (Tone::Good, "문 잠금을 해제했습니다.", "Lock disabled."),
        TerminalReport::Tolled => (Tone::Warn, "뎅…  뎅…  뎅…", "Bohm…  Bohm…  Bohm…"),
        TerminalReport::Research { first_alert: true } => (
            Tone::Warn,
            "자료 접근 오류가 기록되었습니다.",
            "Local data-access error logged.",
        ),
        TerminalReport::Research { first_alert: false } => (
            Tone::Warn,
            "경고: 비정상적인 열람이 감지되었습니다.",
            "Warning: anomalous archive access detected.",
        ),
        TerminalReport::Recording { alerted: true } => (
            Tone::Warn,
            "경고: 접근 시도가 기록되었습니다.",
            "Warning: attempt logged.",
        ),
        TerminalReport::Ran if action == "miss_disarm" => (
            Tone::Good,
            "핵 미사일이 비활성화되었습니다!",
            "Nuclear missile disarmed!",
        ),
        TerminalReport::Ran if action == "srcf_seal" => (
            Tone::Warn,
            "폭탄 점화됨. 예비 발전기 기동 실패. 즉시 대피하십시오!",
            "Charges Detonated. Backup Generator Power Failing. Evacuate Immediately!",
        ),
        TerminalReport::Ran => (Tone::Good, "명령을 실행했습니다.", "Command executed."),
        TerminalReport::Recording { alerted: false } | TerminalReport::Screen => {
            (Tone::Good, "기록을 읽습니다.", "You read the record.")
        }
    };
    Message::new(tone, ko, en)
}

/// What the message log says after an attempt, in BN's words where it has
/// them. `action` is the command that a password was for.
pub(crate) fn hacked(report: HackReport, action: &str) -> Message {
    let robots = |count: u8| match count {
        0 => (
            "격납함이 열렸지만 아무것도 나오지 않습니다.".to_owned(),
            "Compartments open, but nothing comes out.".to_owned(),
        ),
        1 => (
            "천장의 격납함에서 맨핵 1대가 떨어집니다!".to_owned(),
            "A manhack drops from the ceiling!".to_owned(),
        ),
        n => (
            format!("천장의 격납함에서 맨핵 {n}대가 떨어집니다!"),
            format!("{n} manhacks drop from the ceiling!"),
        ),
    };
    let fixed = |ko: &str, en: &str| (ko.to_owned(), en.to_owned());
    let (tone, (ko, en)) = match report {
        HackReport::Passed(Some(report)) => return done(report, action),
        HackReport::Passed(None) => (Tone::Good, fixed("로그인했습니다.", "Login successful.")),
        HackReport::Refused => (
            Tone::Warn,
            fixed(
                "로그인 시도 횟수를 넘었습니다.",
                "Maximum login attempts exceeded.",
            ),
        ),
        HackReport::Locked => (
            Tone::Warn,
            fixed("접속이 차단되었습니다.", "Access is blocked."),
        ),
        HackReport::Shutdown => (
            Tone::Warn,
            fixed("콘솔이 꺼졌습니다.", "The console shuts down."),
        ),
        HackReport::Alarm => (Tone::Danger, fixed("경보가 울립니다!", "An alarm sounds!")),
        HackReport::Amigara => (
            Tone::Danger,
            fixed("동굴 전체가 흔들립니다!", "The entire cavern shakes!"),
        ),
        HackReport::Manhacks(count) => (Tone::Danger, robots(count)),
        HackReport::Secubots(0) => (Tone::Warn, robots(0)),
        HackReport::Secubots(_) => (
            Tone::Danger,
            fixed(
                "바닥의 격납함에서 보안 로봇이 나옵니다!",
                "A secubot emerges from the floor!",
            ),
        ),
        HackReport::Shock(loss) => (
            Tone::Danger,
            (
                format!("콘솔에 감전되었습니다! 모든 부위 -{loss}"),
                format!("The console shocks you! All parts -{loss}"),
            ),
        ),
        HackReport::Insulated => (
            Tone::Good,
            fixed(
                "감전을 막아 냈습니다.",
                "You're protected from electric shocks.",
            ),
        ),
        HackReport::Data(SampleError::Destroyed) => (
            Tone::Danger,
            fixed(
                "오류: 데이터 저장 장치가 파괴되었습니다.",
                "ERROR: Data bank destroyed.",
            ),
        ),
        HackReport::Data(_) => (
            Tone::Warn,
            fixed(
                "오류: 데이터에 접근하지 못했습니다.",
                "ERROR: ACCESSING DATA MALFUNCTION",
            ),
        ),
        HackReport::Blood(SampleError::Destroyed) => (
            Tone::Danger,
            fixed(
                "오류: 혈액 표본이 파괴되었습니다.",
                "ERROR: Blood sample destroyed.",
            ),
        ),
        HackReport::Blood(_) => (
            Tone::Warn,
            fixed("오류: 원심 분리 불량", "ERROR: Disruptive Spin"),
        ),
    };
    Message::new(tone, &ko, &en)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{panels::rows, screen::plain};
    use crt_core::Point;

    /// BN's longest terminal name, 60 columns.
    const BANK: &str = "High Security Consolidated Computerized Bank of the Treasury";
    const WARNING_TEXT: &str =
        "ERROR!  Access denied!  Unauthorized access will be met with lethal force!";

    /// The texts that a screen takes from the data: a research note of several
    /// lines, an archived broadcast and the message of a laboratory. Each must
    /// be Korean without translation files, and whole.
    #[test]
    fn the_texts_of_the_data_are_korean_on_a_screen() {
        let korean = crate::translate::Tongue::bundled_korean();
        let data = &crate::client::tests::checkout().0;
        let words = |text: &str| text.split_whitespace().collect::<String>();
        for text in data.terminal_texts() {
            let own = || text.to_owned();
            let whole = words(&korean.written(text));
            assert_ne!(whole, words(text));
            for page in [
                PageText::Note(Some(own())),
                PageText::Recording {
                    number: 7,
                    text: own(),
                },
                PageText::Lines(vec![(own(), own())]),
            ] {
                let shown = words(&screen(korean, &page).concat());
                assert!(shown.ends_with(&whole), "{shown}");
            }
        }
    }

    fn terminal(security: i32, access_denied: Option<&str>) -> TerminalView<'_> {
        TerminalView {
            at: Point { x: 1, y: 1 },
            denial: None,
            name: BANK,
            access_denied,
            security,
            alerts: 0,
            blocked_until: None,
            commands: vec![CommandView {
                option: 0,
                name: "Open Vault",
                action: "open",
                cost: 0,
                denial: Some(CommandDenial::Login),
                hack: None,
            }],
            page: None,
            login: None,
        }
    }

    /// The rows of one terminal as the painter shows them, with the cursor on
    /// `chosen`, in every language and size.
    fn frames(
        view: &TerminalView,
        page: Option<&PageText>,
        chosen: impl Fn(&[PanelRow]) -> usize,
        check: impl Fn(Language, &str),
    ) {
        for language in [Language::Ko, Language::En] {
            for (cols, height) in [(56, 21), (80, 24)] {
                let around = Around {
                    direction: 0,
                    now: 0,
                    homestead: false,
                };
                let mut list = ListPanel::new(PANEL.id, "Terminal");
                list.rows = block(language, view, page, &around, |moves| moves);
                let at = chosen(&list.rows);
                list.rows[at].selected = true;
                let text = rows(&list, cols, height)
                    .iter()
                    .map(|row| plain(&row.line))
                    .collect::<Vec<_>>()
                    .join("\n");
                for line in text.lines() {
                    assert!(line.width() <= usize::from(cols), "{line}");
                }
                check(language, &text);
            }
        }
    }

    /// The commands that BN asks about first are dangerous rows, so only Y
    /// runs them. Their question is whole in the detail at both sizes.
    #[test]
    fn a_command_that_cannot_be_undone_asks_first() {
        for &(action, ko, en) in CONFIRM {
            let mut view = terminal(0, None);
            view.commands[0] = CommandView {
                action,
                denial: None,
                ..view.commands[0]
            };
            frames(
                &view,
                None,
                |rows| {
                    let row = rows.len() - 1;
                    assert!(rows[row].danger && rows[row].detail.contains("Y:"));
                    row
                },
                |language, text| {
                    let packed: String = text.split_whitespace().collect();
                    let question: String = language.text(ko, en).split_whitespace().collect();
                    assert!(packed.contains(&question), "{text}");
                },
            );
        }
    }

    /// The security of the bank stays on screen although its name alone is
    /// wider than the row, and the whole name is in the detail.
    #[test]
    fn a_long_name_never_hides_the_security() {
        frames(
            &terminal(4, None),
            None,
            |_| 0,
            |language, text| {
                let bracket = language.text("[보안 4]", "[security 4]");
                assert!(text.contains(bracket), "{text}");
                assert!(text.contains("Treasury"), "{text}");
            },
        );
    }

    /// The bank warns in 74 columns: two rows, down to the last word. Without a
    /// warning of its own BN's default is shown, and during a lockout neither.
    #[test]
    fn the_warning_of_the_record_is_whole() {
        let bank = terminal(4, Some(WARNING_TEXT));
        frames(
            &bank,
            None,
            |_| 1,
            |_, text| {
                assert!(text.contains("force!"), "{text}");
            },
        );
        frames(
            &terminal(4, None),
            None,
            |_| 1,
            |language, text| {
                let default = language.text("접근 거부됨", "ERROR!  Access denied!");
                assert!(text.contains(default), "{text}");
            },
        );
        let mut locked = terminal(4, Some(WARNING_TEXT));
        locked.blocked_until = Some(12_001);
        locked.commands[0].denial = Some(CommandDenial::Lockout);
        frames(
            &locked,
            None,
            |rows| rows.len() - 1,
            |language, text| {
                assert!(!text.contains("lethal"), "{text}");
                let blocked = language.text("3분 동안", "3 more minutes");
                assert!(text.contains(blocked), "{text}");
            },
        );
    }

    /// A note as long as BN's longest one can be read to its last word, and a
    /// recording without a text shows its number.
    #[test]
    fn the_end_of_a_long_screen_can_be_reached() {
        let note = format!("{}the last words", "the lab notes go on ".repeat(47));
        assert!(note.len() >= 944);
        let note = PageText::Note(Some(note));
        let view = terminal(0, None);
        frames(
            &view,
            Some(&note),
            |rows| rows.len() - 1,
            |_, text| {
                assert!(text.contains("words"), "{text}");
            },
        );
        let recording = PageText::Recording {
            number: 4321,
            text: String::new(),
        };
        frames(
            &view,
            Some(&recording),
            |rows| rows.len() - 1,
            |_, text| {
                assert!(text.contains("4321"), "{text}");
            },
        );
    }

    fn attempt(security: u64, block: Option<HackBlock>, idle: u16) -> HackView {
        HackView {
            security,
            cost: 470,
            hopeless: security > 6,
            block,
            idle,
        }
    }

    /// Focus the selected terminal's login or first usable command. Spent,
    /// blocked and undisplayed options must never shift focus to another row.
    #[test]
    fn examine_focus_follows_the_terminal_rows() {
        let mut view = terminal(4, None);
        view.login = Some(attempt(4, None, 0));
        assert_eq!(first_row(3, &view), row(3, LOGIN));
        view.login = Some(attempt(4, Some(HackBlock::Failure), 0));
        assert_eq!(first_row(3, &view), row(3, HEADER));

        view.login = None;
        view.security = 0;
        view.commands[0].denial = Some(CommandDenial::Password);
        view.commands[0].hack = Some(attempt(2, Some(HackBlock::Job), 0));
        view.commands.push(CommandView {
            option: 7,
            hack: Some(attempt(2, None, 0)),
            ..view.commands[0]
        });
        assert_eq!(first_row(3, &view), row(3, 7));
        view.commands[1].option = COMMANDS as u16;
        assert_eq!(first_row(3, &view), row(3, HEADER));
    }

    /// The login row has the price; with the cursor on it the detail has BN's
    /// warning, or the reason why the attempt is refused. A refused row and a
    /// locked terminal cannot be chosen.
    #[test]
    fn the_login_row_warns_or_gives_the_reason() {
        for (block, ko, en) in [
            (None, "우회할 수 없습니다", "ever bypass this security."),
            (
                Some(HackBlock::Failure),
                "아직 다룰 수 없습니다",
                "not supported yet.",
            ),
            (
                Some(HackBlock::Commands),
                "하나도 쓸 수 없습니다",
                "works yet.",
            ),
            (
                Some(HackBlock::Job),
                "의뢰 화면에서 조작하세요",
                "job screen.",
            ),
        ] {
            let mut view = terminal(12, Some(WARNING_TEXT));
            view.login = Some(attempt(12, block, 0));
            frames(
                &view,
                None,
                |rows| {
                    assert_eq!(rows[1].id, row(0, LOGIN));
                    assert_eq!(rows[1].enabled, block.is_none());
                    1
                },
                |language, text| {
                    let price = language.text("보안 우회 (4.70초)", "Bypass security (4.70 s)");
                    assert!(text.contains(price), "{text}");
                    let reason = language.text(ko, en);
                    let packed = |t: &str| t.split_whitespace().collect::<String>();
                    assert!(packed(text).contains(&packed(reason)), "{reason}\n{text}");
                },
            );
        }
        let mut locked = terminal(4, None);
        locked.blocked_until = Some(12_000);
        locked.commands[0].denial = Some(CommandDenial::Lockout);
        frames(
            &locked,
            None,
            |rows| {
                assert!(rows.iter().all(|r| r.id != row(0, LOGIN)));
                0
            },
            |_, _| {},
        );
    }

    /// A command behind a password shows the security of the attempt and can be
    /// chosen; with a failure that CRT lacks it cannot.
    #[test]
    fn a_password_row_offers_the_hack() {
        for block in [None, Some(HackBlock::Failure)] {
            let mut view = terminal(0, None);
            view.commands[0].denial = Some(CommandDenial::Password);
            view.commands[0].hack = Some(attempt(12, block, 0));
            frames(
                &view,
                None,
                |rows| {
                    assert_eq!(rows[1].enabled, block.is_none());
                    1
                },
                |language, text| {
                    let suffix = match block {
                        None => language.text("(해킹 12)", "(hack 12)"),
                        Some(_) => language.text("(불가)", "(no)"),
                    };
                    assert!(text.contains(suffix), "{text}");
                },
            );
        }
    }

    /// Commands that shut down the terminal close the panel before its page
    /// text renders, so `done` must emit the specific outcome message instead
    /// of the generic "Command executed." fallback.
    #[test]
    fn shutdown_commands_log_their_specific_outcome() {
        let disarm = done(TerminalReport::Ran, "miss_disarm");
        assert_eq!(disarm.tone(), Tone::Good);
        assert_eq!(disarm.text(Language::Ko), "핵 미사일이 비활성화되었습니다!");
        assert_eq!(disarm.text(Language::En), "Nuclear missile disarmed!");

        let seal = done(TerminalReport::Ran, "srcf_seal");
        assert_eq!(seal.tone(), Tone::Warn);
        assert_eq!(
            seal.text(Language::Ko),
            "폭탄 점화됨. 예비 발전기 기동 실패. 즉시 대피하십시오!"
        );
        assert_eq!(
            seal.text(Language::En),
            "Charges Detonated. Backup Generator Power Failing. Evacuate Immediately!"
        );

        let generic = done(TerminalReport::Ran, "other");
        assert_eq!(generic.text(Language::En), "Command executed.");
    }
}
