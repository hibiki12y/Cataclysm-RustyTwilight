//! Tell in the language of the session what an import from BN left out.
//! The core and the JSON report keep the English sentences.

use crt_core::BnSave;

use crate::view::Language;

/// Print the notes before the client takes over the terminal. Standard output
/// stays free for the replay report.
pub(crate) fn print(save: &BnSave, language: Language) {
    let source = language.text("BN 가져오기", "BN import");
    for note in save.warnings() {
        eprintln!("{source}: {}", translate(note, language));
    }
}

/// A sentence without a translation stays in English.
fn translate(note: &str, language: Language) -> String {
    let korean = || {
        KOREAN.iter().find_map(|&(en, ko)| {
            let values = values(en, note)?;
            let reasons = values.iter().map(|&value| {
                let found = REASONS.iter().find(|row| row.0 == value);
                found.map_or(value, |row| row.1)
            });
            Some(reasons.fold(ko.to_owned(), |text, value| text.replacen("{}", value, 1)))
        })
    };
    match language {
        Language::En => None,
        Language::Ko => korean(),
    }
    .unwrap_or_else(|| note.to_owned())
}

/// The parts of the note that stand at the {} of the pattern.
fn values<'a>(pattern: &str, note: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = pattern.split("{}");
    let mut rest = note.strip_prefix(parts.next()?)?;
    let mut found = Vec::new();
    for part in parts {
        let (value, tail) = rest.split_once(part)?;
        found.push(value);
        rest = tail;
    }
    rest.is_empty().then_some(found)
}

/// Why a mission is only a record.
const REASONS: [(&str, &str); 6] = [
    (
        "giver outside imported area",
        "의뢰인이 가져온 구역 밖에 있음",
    ),
    (
        "world target or scripted progress",
        "먼 목표나 스크립트 진행",
    ),
    ("unsupported objective", "지원하지 않는 목표"),
    ("expired deadline", "지난 기한"),
    ("inconsistent deadline", "맞지 않는 기한"),
    ("changed objective or reward", "바뀐 목표나 보상"),
];

#[rustfmt::skip]
const KOREAN: &[(&str, &str)] = &[
    (
        "Only the survivor is transferred. Map, NPCs, quests and world history start fresh.",
        "생존자만 옮겼습니다. 지도, NPC, 의뢰와 세계 기록은 새로 시작합니다.",
    ),
    (
        "The hands-free combat preference is not imported.",
        "맨손 전투 선호 설정은 가져오지 않습니다.",
    ),
    (
        "Unknown martial arts were omitted.",
        "알 수 없는 무술은 제외했습니다.",
    ),
    (
        "Unavailable martial style was deselected.",
        "쓸 수 없는 무술의 선택을 해제했습니다.",
    ),
    (
        "No BN body pools were supplied. Health starts at full.",
        "BN 저장에 신체 부위별 체력이 없어 최대 체력으로 시작합니다.",
    ),
    (
        "Stamina limited to CRT maximum.",
        "지구력을 CRT 최대치로 제한했습니다.",
    ),
    (
        "Survival needs limited to CRT ranges.",
        "생존 욕구 수치를 CRT 범위로 제한했습니다.",
    ),
    (
        "Focus limited to the CRT range.",
        "집중력을 CRT 범위로 제한했습니다.",
    ),
    (
        "Some timed effects have additional behavior outside the supported modifier and symptom rules.",
        "일부 지속 효과에는 CRT가 지원하는 보정과 증상 외의 동작이 더 있습니다.",
    ),
    (
        "Strong dressings were limited to the CRT treatment duration.",
        "강한 붕대 처치 시간을 CRT 치료 시간으로 제한했습니다.",
    ),
    (
        "Some combat effects were shortened to their CRT limits.",
        "일부 전투 효과를 CRT 한도까지 줄였습니다.",
    ),
    (
        "Unsupported temporary effects were omitted.",
        "지원하지 않는 일시 효과는 제외했습니다.",
    ),
    (
        "Health was limited to the CRT integer range.",
        "건강 수치를 CRT 정수 범위로 제한했습니다.",
    ),
    (
        "Corrosion intensity follows the remaining CRT timer.",
        "부식 강도는 CRT의 남은 시간을 따릅니다.",
    ),
    (
        "Temperature, moisture and non-food contamination tags are not simulated.",
        "온도, 습기와 음식이 아닌 물품의 오염은 다루지 않습니다.",
    ),
    (
        "Conjured items in vehicles and with residents were omitted.",
        "차량에 있거나 다른 사람이 가진 소환 물품은 제외했습니다.",
    ),
    (
        "Loose active cables keep their charge but start disconnected.",
        "따로 놓인 연결 케이블은 충전량을 유지하지만 연결이 끊긴 채 시작합니다.",
    ),
    (
        "Active tools and non-food item timers are not resumed.",
        "작동 중인 도구와 음식이 아닌 물품의 시간은 이어지지 않습니다.",
    ),
    (
        "Item variables that BN cannot read were omitted.",
        "BN이 읽을 수 없는 물품 변수는 제외했습니다.",
    ),
    (
        "Variables saved on a liquid were omitted.",
        "액체에 저장된 변수는 제외했습니다.",
    ),
    (
        "Oversized item variables were omitted.",
        "너무 긴 물품 변수는 제외했습니다.",
    ),
    (
        "Item variables beyond the limit for one save were omitted.",
        "저장 하나의 한도를 넘는 물품 변수는 제외했습니다.",
    ),
    (
        "A robot item name CRT cannot show was omitted.",
        "CRT에서 표시할 수 없는 로봇 물품 이름은 제외했습니다.",
    ),
    (
        "Liquid container wear was omitted.",
        "액체 용기의 손상은 제외했습니다.",
    ),
    (
        "Variables saved on a digital file were omitted.",
        "디지털 파일에 저장된 변수는 제외했습니다.",
    ),
    (
        "Unsupported item wear or reinforcement was omitted.",
        "지원하지 않는 물품 손상과 강화는 제외했습니다.",
    ),
    (
        "Partial item wear was rounded to whole CRT increments.",
        "물품의 부분 손상을 CRT 단계에 맞춰 반올림했습니다.",
    ),
    (
        "Installed magazine wear was omitted.",
        "장착된 탄창의 손상은 제외했습니다.",
    ),
    (
        "Unavailable BN firing mode was reset.",
        "쓸 수 없는 BN 발사 방식을 초기화했습니다.",
    ),
    (
        "Negative moves of non-friendly monsters were omitted.",
        "우호적이지 않은 몬스터의 음수 행동력은 제외했습니다.",
    ),
    (
        "Fractions below a hundredth of a monster move were omitted.",
        "몬스터 행동력의 100분의 1 미만은 제외했습니다.",
    ),
    (
        "Temporary allies do not acquire pet or payment permissions.",
        "일시적인 아군에게는 반려동물이나 결제한 로봇의 권한이 없습니다.",
    ),
    (
        "Long monster stuns and knockdowns were limited to 255 seconds.",
        "몬스터의 긴 기절과 넘어짐을 255초로 제한했습니다.",
    ),
    (
        "Unsupported monster effects were omitted.",
        "지원하지 않는 몬스터 효과는 제외했습니다.",
    ),
    (
        "Some firearm timers were shortened to the current weapon limits.",
        "일부 총기 대기 시간을 현재 무기 한도까지 줄였습니다.",
    ),
    (
        "Some monster attack timers were shortened to the current attack period.",
        "일부 몬스터 공격 대기 시간을 현재 공격 주기까지 줄였습니다.",
    ),
    (
        "Unsupported monster attack timers were omitted.",
        "지원하지 않는 몬스터 공격 대기 시간은 제외했습니다.",
    ),
    (
        "Unknown robot ammunition was omitted.",
        "알 수 없는 로봇 탄약은 제외했습니다.",
    ),
    (
        "Followers in other areas guard their original position until recruited.",
        "다른 구역의 동료는 다시 합류할 때까지 원래 자리를 지킵니다.",
    ),
    (
        "NPCs use torso health. Whole trade goods remain merchant stock, separate from personal equipment. Mission selections and opinions are retained. Other dialogue progress resets.",
        "NPC는 몸통 체력을 씁니다. 온전한 거래품은 개인 장비와 별도로 상인 재고에 남습니다. 의뢰 선택과 평가는 유지하고 다른 대화 진행은 초기화합니다.",
    ),
    (
        "Unmatched or duplicate BN vehicle seat claims were ignored.",
        "일치하지 않거나 중복된 BN 차량 좌석 정보는 무시했습니다.",
    ),
    (
        "Remote vehicle control is unavailable. The survivor starts on foot.",
        "원격 차량 조종은 지원하지 않습니다. 생존자는 걸어서 시작합니다.",
    ),
    (
        "No matching working BN seat. The survivor starts on foot, beside the vehicle if necessary.",
        "일치하는 온전한 BN 좌석이 없습니다. 생존자는 걸어서 시작하며 필요하면 차량 옆에 섭니다.",
    ),
    (
        "Only linked followers on a spare seat of the survivor's vehicle remain aboard. Other residents start on foot.",
        "생존자 차량의 빈 좌석에 앉은 연결된 동료만 계속 탑니다. 다른 사람은 걸어서 시작합니다.",
    ),
    (
        "Saved controls were locked, damaged or unavailable. The survivor starts as a passenger.",
        "저장된 조종 장치가 잠겼거나 손상되었거나 쓸 수 없습니다. 생존자는 승객으로 시작합니다.",
    ),
    (
        "Saved vehicle engine turned off. No usable driver or drive power.",
        "쓸 수 있는 운전자나 동력이 없어 저장된 차량의 엔진을 껐습니다.",
    ),
    (
        "Saved vehicle velocity {} cm/s converts to {} squares per second after rounding and land speed limits. Unsupported motion stops.",
        "저장된 차량 속도 {} cm/s는 반올림과 육상 속도 제한을 거쳐 초당 {}칸이 됩니다. 지원하지 않는 움직임은 멈춥니다.",
    ),
    (
        "Unsupported field types were omitted.",
        "지원하지 않는 필드 종류는 제외했습니다.",
    ),
    (
        "Other active furniture restarts from its current tile definition.",
        "작동 중인 다른 가구는 현재 타일 정의에 따라 다시 시작합니다.",
    ),
    (
        "An unsupported BN milking or shearing activity was omitted.",
        "지원하지 않는 BN 착유 또는 털 깎기 작업은 제외했습니다.",
    ),
    (
        "Followers outside the imported area are recorded but cannot accompany you.",
        "가져온 구역 밖의 동료는 기록만 남고 함께 다닐 수 없습니다.",
    ),
    (
        "BN missions kept as records only ({}).",
        "기록으로만 남긴 BN 의뢰가 있습니다({}).",
    ),
    (
        "BN follow-ups require a supported objective and the saved items or locations it uses.",
        "BN 후속 의뢰에는 지원하는 목표와 그 의뢰가 쓰는 저장된 물품이나 장소가 필요합니다.",
    ),
    (
        "Local missions use CRT item, skill, time and kill checks. Some BN scripts, including map changes, traits and animal rewards, are unavailable.",
        "현장 의뢰는 CRT의 물품, 기술, 시간과 처치 조건을 씁니다. 지도 변경, 특성과 동물 보상 등 일부 BN 스크립트는 쓸 수 없습니다.",
    ),
    (
        "Unavailable NPC conversation selections were cleared.",
        "쓸 수 없는 NPC 대화 선택은 지웠습니다.",
    ),
    (
        "NPC assignments outside this survivor's journal are not playable.",
        "이 생존자의 기록에 없는 NPC 의뢰는 진행할 수 없습니다.",
    ),
    (
        "An unsupported BN lesson or a lesson without an imported teacher was omitted.",
        "지원하지 않거나 가르칠 사람을 가져오지 못한 BN 수업은 제외했습니다.",
    ),
    (
        "An unsupported BN pet training activity was omitted.",
        "지원하지 않는 BN 반려동물 훈련은 제외했습니다.",
    ),
    (
        "An unsupported BN pet play activity was omitted.",
        "지원하지 않는 BN 반려동물 놀이는 제외했습니다.",
    ),
    (
        "An unsupported BN pet stash activity was omitted.",
        "지원하지 않는 BN 반려동물 짐 싣기는 제외했습니다.",
    ),
    (
        "Unknown NPC equipment was omitted.",
        "알 수 없는 NPC 장비는 제외했습니다.",
    ),
    (
        "Unknown NPC martial arts were omitted.",
        "알 수 없는 NPC 무술은 제외했습니다.",
    ),
    (
        "Some NPC needs were limited to the CRT range.",
        "일부 NPC의 욕구 수치를 CRT 범위로 제한했습니다.",
    ),
    (
        "Some BN spawn points had no free tile within three squares.",
        "일부 BN 생성 지점은 세 칸 안에 빈 타일이 없었습니다.",
    ),
    (
        "An unsupported BN spell study activity was omitted.",
        "지원하지 않는 BN 주문 공부는 제외했습니다.",
    ),
    (
        "Only the first {} connected BN areas were imported.",
        "연결된 BN 구역 중 처음 {}곳만 가져왔습니다.",
    ),
    (
        "Stairs without a saved destination are blocked.",
        "도착지가 저장되지 않은 계단은 막혀 있습니다.",
    ),
    (
        "Stairs without a matching return in the same overmap tile are blocked.",
        "같은 광역 지도 안에 짝이 맞는 계단이 없는 계단은 막혀 있습니다.",
    ),
    (
        "A power cable beyond this BN area was left disconnected.",
        "이 BN 구역 밖으로 이어진 전력 케이블은 연결이 끊긴 채로 두었습니다.",
    ),
    (
        "An unmatched BN power cable was left disconnected.",
        "짝이 맞지 않는 BN 전력 케이블은 연결이 끊긴 채로 두었습니다.",
    ),
    (
        "Saved vehicle ownership is displayed. Theft and faction penalties are not simulated.",
        "저장된 차량 소유권은 표시만 합니다. 절도와 세력 불이익은 다루지 않습니다.",
    ),
    (
        "Vehicle cables to the stationary grid are inactive.",
        "고정 전력망에 이은 차량 케이블은 작동하지 않습니다.",
    ),
    (
        "A BN cable without a saved connection is inactive.",
        "저장된 연결이 없는 BN 케이블은 작동하지 않습니다.",
    ),
    (
        "Non-fuel internal vehicle part contents omitted.",
        "연료가 아닌 차량 부품 내용물은 제외했습니다.",
    ),
    (
        "Vehicle headings use the nearest 45 degrees. Lights start off and unattended vehicles are parked.",
        "차량 방향은 가장 가까운 45도에 맞춥니다. 전조등은 꺼진 채 시작하고 운전자가 없는 차량은 주차됩니다.",
    ),
    (
        "Power connections outside the imported submaps were cut.",
        "가져온 서브맵 밖으로 이어진 전력 연결은 끊었습니다.",
    ),
    (
        "One-sided BN power connections were disconnected.",
        "한쪽에만 있는 BN 전력 연결은 끊었습니다.",
    ),
    (
        "Unsaved submaps are blocked with rock.",
        "저장되지 않은 서브맵은 바위로 막혀 있습니다.",
    ),
    (
        "Only saved areas linked by walkable borders or matching stairs and ladders are imported. World history and prior trap knowledge are omitted. Power crosses overmap tiles only through saved two-way connections.",
        "걸어서 넘는 경계나 짝이 맞는 계단과 사다리로 이어진 저장 구역만 가져옵니다. 세계 기록과 이미 알던 함정 정보는 제외합니다. 전력은 저장된 양방향 연결로만 광역 지도 경계를 넘습니다.",
    ),
    (
        "Unknown BN lesson subject was omitted.",
        "알 수 없는 BN 수업 과목은 제외했습니다.",
    ),
    (
        "Spell experience limited to the maximum level.",
        "주문 경험치를 최고 레벨로 제한했습니다.",
    ),
    (
        "Use --magical-nights to import supported spells and mana.",
        "지원하는 주문과 마나를 가져오려면 --magical-nights를 쓰세요.",
    ),
    (
        "Unavailable or unsupported spells were omitted.",
        "쓸 수 없거나 지원하지 않는 주문은 제외했습니다.",
    ),
    (
        "Unknown or debug inborn traits were omitted.",
        "알 수 없거나 디버그용인 타고난 특성은 제외했습니다.",
    ),
    (
        "Unknown or debug mutations were omitted.",
        "알 수 없거나 디버그용인 돌연변이는 제외했습니다.",
    ),
    (
        "Some mutation names are retained without all their effects.",
        "일부 돌연변이는 이름만 남고 모든 효과가 적용되지는 않습니다.",
    ),
    (
        "Active mutation timers were reset.",
        "작동 중인 돌연변이의 시간을 초기화했습니다.",
    ),
    (
        "Unsupported bionic modules were omitted.",
        "지원하지 않는 모듈은 제외했습니다.",
    ),
    (
        "Some bionic activation or ammunition states were reset.",
        "일부 모듈의 작동 상태나 탄약 상태를 초기화했습니다.",
    ),
    (
        "Storage capacity was recalculated from the installed modules.",
        "설치된 모듈에 맞춰 저장 용량을 다시 계산했습니다.",
    ),
    (
        "Mana limited to the CRT maximum.",
        "마나를 CRT 최대치로 제한했습니다.",
    ),
    (
        "Unavailable or non-learnable recipes were omitted.",
        "쓸 수 없거나 배울 수 없는 제조법은 제외했습니다.",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    /// All string literals of a source file outside its tests, with each {name}
    /// written as {}.
    fn literals(source: &str) -> Vec<String> {
        let code = source.split("#[cfg(test)]\nmod tests {").next().unwrap();
        let mut found = Vec::new();
        for line in code
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
        {
            for text in line.split('"').skip(1).step_by(2) {
                let mut parts = text.split('{');
                let first = parts.next().unwrap().to_owned();
                found.push(parts.fold(first, |text, part| {
                    let tail = part.split_once('}').map_or(part, |(_, tail)| tail);
                    format!("{text}{{}}{tail}")
                }));
            }
        }
        found
    }

    fn sources(dir: &Path, all: &mut String) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, all);
            } else if !path.ends_with("tests.rs") {
                let text = fs::read_to_string(path).unwrap();
                all.push_str(&literals(&text).join("\n"));
                all.push('\n');
            }
        }
    }

    /// The core adds a sentence for each thing that an import leaves out. Read
    /// its sources: every sentence there needs a Korean row, and every row and
    /// reason must still exist there. A new sentence in the core fails here.
    #[test]
    fn every_import_note_has_a_korean_text() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crt-core/src/world/bn_save");
        let mut all = String::new();
        sources(&root, &mut all);
        let main = fs::read_to_string(root.with_extension("rs")).unwrap();
        all.push_str(&literals(&main).join("\n"));
        let missing: Vec<_> = all
            .lines()
            .filter(|text| text.starts_with(|ch: char| ch.is_ascii_uppercase()))
            .filter(|text| text.ends_with('.') && !text.ends_with("is transferred."))
            .filter(|text| !KOREAN.iter().any(|row| row.0 == *text))
            .collect();
        assert_eq!(missing, Vec::<&str>::new());
        for (en, _) in KOREAN.iter().chain(&REASONS) {
            assert!(all.lines().any(|text| text == *en), "{en}");
        }
        for (en, ko) in KOREAN {
            let slots = |text: &str| text.matches("{}").count();
            assert_eq!(slots(en), slots(ko), "{en}");
        }
    }

    /// Some notes hold numbers or a reason. Both must reach the Korean text,
    /// and English must stay as the core wrote it.
    #[test]
    fn a_note_keeps_its_numbers_and_reason() {
        let speed = "Saved vehicle velocity -894 cm/s converts to 2 squares per second after rounding and land speed limits. Unsupported motion stops.";
        assert!(translate(speed, Language::Ko)
            .starts_with("저장된 차량 속도 -894 cm/s는 반올림과 육상 속도 제한을 거쳐 초당 2칸이"));
        let job = "BN missions kept as records only (expired deadline).";
        assert_eq!(
            translate(job, Language::Ko),
            "기록으로만 남긴 BN 의뢰가 있습니다(지난 기한)."
        );
        for note in [speed, job] {
            assert_eq!(translate(note, Language::En), note);
        }
        assert_eq!(translate("New note.", Language::Ko), "New note.");
    }
}
