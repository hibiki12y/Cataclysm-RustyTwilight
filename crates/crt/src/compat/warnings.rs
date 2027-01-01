//! Korean text for what a BN import leaves out or changes. The core writes
//! these warnings in English and a save keeps them, so their wording there is
//! fixed. `{}` stands for a part that differs from save to save.

use std::borrow::Cow;

use crate::view::Language;

/// English and Korean.
const WARNINGS: &[(&str, &str)] = &[
    // The survivor
    ("Only the survivor is transferred. Map, NPCs, quests and world history start fresh.", "생존자만 가져옵니다. 지도, NPC, 의뢰와 월드의 역사는 새로 시작합니다."),
    ("No BN body pools were supplied. Health starts at full.", "BN 저장에 부위별 체력이 없어 최대 체력으로 시작합니다."),
    ("Stamina limited to CRT maximum.", "지구력을 CRT 최댓값으로 낮췄습니다."),
    ("Survival needs limited to CRT ranges.", "허기, 갈증과 피로를 CRT 범위로 맞췄습니다."),
    ("The survivor was asleep in BN and wakes up.", "BN에서 잠들어 있던 생존자는 깨어난 상태로 시작합니다."),
    ("Focus limited to the CRT range.", "집중력을 CRT 범위로 맞췄습니다."),
    ("Body temperature was limited to the CRT range.", "체온을 CRT 범위로 맞췄습니다."),
    ("Health was limited to the range of BN.", "건강 수치를 BN의 범위로 맞췄습니다."),
    ("Mood entries of unknown types or about unknown items were omitted.", "종류를 알 수 없거나 알 수 없는 물품에 관한 의욕 항목은 제외했습니다."),
    ("Mood entries of inactive effects were omitted.", "걸려 있지 않은 효과의 의욕 항목은 제외했습니다."),
    ("Unknown martial arts were omitted.", "알 수 없는 무술은 제외했습니다."),
    ("Meals of unknown types were left out of the food record.", "알 수 없는 음식은 식사 기록에서 제외했습니다."),
    ("Unavailable martial style was deselected.", "쓸 수 없는 무술의 선택을 해제했습니다."),
    ("Some timed effects have additional behavior outside the supported modifier and symptom rules.", "일부 시한 효과에는 CRT가 아직 지원하지 않는 작용이 더 있습니다."),
    ("Strong dressings were limited to the CRT treatment duration.", "붕대와 소독 효과의 시간을 CRT 치료 시간으로 줄였습니다."),
    ("Some combat effects were shortened to their CRT limits.", "일부 전투 효과의 시간을 CRT 한도로 줄였습니다."),
    ("Unreadable entries in the BN statistics were omitted.", "읽을 수 없는 BN 통계 항목은 제외했습니다."),
    ("Unsupported temporary effects were omitted.", "지원하지 않는 일시 효과는 제외했습니다."),
    ("Some effects are kept without their behaviour.", "일부 효과는 동작 없이 남겨 두었습니다."),
    ("Corrosion intensity follows the remaining CRT timer.", "부식의 세기는 CRT의 남은 시간을 따릅니다."),
    // Learning and the body
    ("Spell experience limited to the maximum level.", "주문 경험치를 최고 레벨로 제한했습니다."),
    ("Use --magical-nights to import supported spells and mana.", "지원하는 주문과 마나를 가져오려면 --magical-nights를 쓰세요."),
    ("Unavailable or unsupported spells were omitted.", "쓸 수 없거나 지원하지 않는 주문은 제외했습니다."),
    ("Mana limited to the CRT maximum.", "마나를 CRT 최댓값으로 낮췄습니다."),
    ("Unknown or debug inborn traits were omitted.", "알 수 없거나 디버그용인 선천 특성은 제외했습니다."),
    ("Unknown or debug mutations were omitted.", "알 수 없거나 디버그용인 변이는 제외했습니다."),
    ("Some mutation names are retained without all their effects.", "일부 변이는 이름만 남고 효과가 모두 나타나지는 않습니다."),
    ("Active mutation timers were reset.", "켜진 변이의 타이머를 초기화했습니다."),
    ("The bionic module {} is not supported and was omitted.", "지원하지 않는 생체 모듈은 제외했습니다: {}."),
    ("The bionic module {} does not fit into the body slots and was omitted.", "신체 슬롯이 부족해 제외한 생체 모듈: {}."),
    ("The active mutation {} cannot be continued and was switched off.", "이어 갈 수 없어 끈 변이: {}."),
    ("Unsupported bionic modules were omitted.", "지원하지 않는 생체 모듈은 제외했습니다."),
    ("Some bionic activation or ammunition states were reset.", "일부 생체 모듈의 작동 상태나 장전 상태를 초기화했습니다."),
    ("Storage capacity was recalculated from the installed modules.", "장착한 모듈로 전력 저장 용량을 다시 계산했습니다."),
    ("Unavailable or non-learnable recipes were omitted.", "쓸 수 없거나 배울 수 없는 제작법은 제외했습니다."),
    ("Unknown BN lesson subject was omitted.", "알 수 없는 BN 수업 과목은 제외했습니다."),
    ("An unsupported BN lesson or a lesson without an imported teacher was omitted.", "지원하지 않는 BN 수업이나 가르칠 사람을 가져오지 않은 수업은 제외했습니다."),
    ("An unsupported BN spell study activity was omitted.", "지원하지 않는 BN 주문 학습 작업은 제외했습니다."),
    ("The BN activity in progress was omitted: {}.", "진행 중이던 BN 작업은 제외했습니다: {}."),
    ("The BN activity planned at a destination was omitted: {}.", "도착한 뒤 시작할 BN 작업은 제외했습니다: {}."),
    ("A suspended BN activity was omitted: {}.", "멈춰 둔 BN 작업은 제외했습니다: {}."),
    ("Suspended BN activity {} was omitted: {}.", "멈춰 둔 BN 작업 {}번은 제외했습니다: {}."),
    ("Further suspended BN activities were omitted: {}.", "그 밖에 멈춰 둔 BN 작업도 제외했습니다: {}개."),
    ("Suspended BN activity {} was queued without full runtime support: {}.", "멈춰 둔 BN 작업 {}번은 실행 지원 없이 대기열에 남겼습니다: {}."),
    ("Resident BN activity was omitted for {}: {}.", "주민 {}의 BN 작업은 제외했습니다: {}."),
    // Items
    ("Some plants cannot grow in CRT.", "CRT에서 자랄 수 없는 식물이 있습니다."),
    ("Hallucinogenic food keeps its mark, but CRT has no hallucinations yet.", "환각성 음식의 표시는 남지만 CRT에는 아직 환각이 없습니다."),
    ("Items buried with a planted crop were omitted.", "심어 둔 작물과 함께 묻힌 물품은 제외했습니다."),
    ("Plants without a seed were removed.", "씨앗이 없는 식물은 없앴습니다."),
    ("{}: nested solid items separated", "{}: 안에 든 고체 물품을 꺼내 따로 두었습니다"),
    ("The {} takes cells now. Its built-in charge was omitted.", "{}: 이제 전지를 쓰므로 내장 충전량은 제외했습니다."),
    ("Installed magazine wear was omitted.", "장착한 탄창의 마모는 제외했습니다."),
    ("Unavailable BN firing mode was reset.", "쓸 수 없는 BN 발사 방식을 초기화했습니다."),
    ("Temperature, moisture and non-food contamination tags are not simulated.", "온도, 수분과 음식이 아닌 물품의 오염은 계산하지 않습니다."),
    ("Conjured items in vehicles and with residents were omitted.", "차량과 주민이 지닌 소환 물품은 제외했습니다."),
    ("The conjured battery of a mech stays for good.", "소환한 기체 배터리는 사라지지 않고 계속 남습니다."),
    ("Loose active cables keep their charge but start disconnected.", "연결되지 않은 활성 케이블은 충전량을 유지하지만 끊긴 채 시작합니다."),
    ("Active tools and non-food item timers are not resumed.", "켜진 도구와 음식이 아닌 물품의 타이머는 이어지지 않습니다."),
    ("The {} keeps its remaining timer, but this game has no rule for its active effect.", "{}: 남은 타이머는 유지하지만 작동 효과 규칙은 없습니다."),
    ("The {} has no active rule in this game; its state was preserved.", "{}: 작동 규칙이 없어 상태를 그대로 유지했습니다."),
    ("Lit explosives keep their remaining fuse. It waits while the explosive is in a vehicle, with someone else or on another floor.", "불붙은 폭발물의 남은 시간은 유지합니다. 폭발물이 차량 안이나 다른 층에 있거나 다른 사람이 지닌 동안에는 시간이 멈춥니다."),
    ("The {} will not go off, because this game has no rule for its gas or flash. Its remaining fuse was dropped.", "{}: 가스나 섬광을 다루는 규칙이 없어 터지지 않습니다. 남은 시간은 제외했습니다."),
    ("A carried corpse stays an object and does not rise.", "들고 있는 시체는 물품으로 남으며 되살아나지 않습니다."),
    ("Corpses of unknown species stay without one.", "종을 알 수 없는 시체는 종이 없는 채로 남습니다."),
    ("Item variables that BN cannot read were omitted.", "BN이 읽을 수 없는 물품 변수는 제외했습니다."),
    ("Variables saved on a liquid were omitted.", "액체에 저장된 변수는 제외했습니다."),
    ("Variables saved on a digital file were omitted.", "디지털 파일에 저장된 변수는 제외했습니다."),
    ("A folded vehicle stays an item and cannot be unfolded.", "접은 차량은 물품으로 남으며 펼칠 수 없습니다."),
    ("An unfinished item without a readable recipe was kept without its work.", "제작법을 읽을 수 없는 미완성 물품은 작업 내용 없이 가져왔습니다."),
    ("Some ingredients of an unfinished item were omitted.", "미완성 물품의 일부 재료는 제외했습니다."),
    ("Oversized item variables were omitted.", "너무 큰 물품 변수는 제외했습니다."),
    ("Item variables beyond the limit for one save were omitted.", "저장 하나의 한도를 넘는 물품 변수는 제외했습니다."),
    ("A robot item name CRT cannot show was omitted.", "CRT가 표시할 수 없는 로봇 물품의 이름은 제외했습니다."),
    ("Liquid container wear was omitted.", "액체 용기의 마모는 제외했습니다."),
    ("Unsupported item wear or reinforcement was omitted.", "지원하지 않는 물품의 마모나 보강은 제외했습니다."),
    ("Partial item wear was rounded to whole CRT increments.", "물품의 마모를 CRT 단위로 반올림했습니다."),
    ("Unknown gun faults were omitted.", "알 수 없는 총기 결함은 제외했습니다."),
    ("The floor of an upper vehicle deck cannot be made here. Whoever was there starts on the lowest deck.", "차량 위층이 있던 높이의 공간을 이곳에 만들 수 없습니다. 그곳에 있던 사람과 동물은 맨 아래층에서 시작합니다."),
    ("A vehicle on a floor that was not imported was omitted.", "가져오지 않은 층에 있는 차량은 제외했습니다."),
    ("A power cable on an upper deck was left disconnected.", "차량 위층에 물린 전력 케이블은 연결하지 않았습니다."),
    // The map
    ("Unfinished construction {} can only be taken down.", "짓다 만 시설 {}은(는) 철거만 할 수 있습니다."),
    ("Unfinished constructions of an old BN version can only be taken down.", "옛 BN 버전의 짓다 만 시설은 철거만 할 수 있습니다."),
    ("Unsaved submaps are blocked with rock.", "저장되지 않은 서브맵은 암석으로 막혀 있습니다."),
    ("Ground that BN never saved is drawn from the overmap when you reach it.", "BN이 저장하지 않은 지형은 도착할 때 오버맵에서 생성됩니다."),
    ("Only saved areas linked by walkable borders or matching stairs and ladders are imported. World history and prior trap knowledge are omitted. Power crosses overmap tiles only through saved two-way connections.", "걸어서 넘을 수 있는 경계나 서로 맞는 계단과 사다리로 이어진 저장 구역만 가져옵니다. 월드의 역사와 이미 알아낸 함정은 제외합니다. 전력은 저장된 양방향 연결로만 오버맵 칸을 넘습니다."),
    ("Only saved areas linked by walkable borders or matching stairs and ladders are imported. World history is omitted. Power crosses overmap tiles only through saved two-way connections.", "걸어서 넘을 수 있는 경계나 서로 맞는 계단과 사다리로 이어진 저장 구역만 가져옵니다. 월드의 역사는 제외합니다. 전력은 저장된 양방향 연결로만 오버맵 칸을 넘습니다."),
    ("A file of overmap notes was damaged and left out.", "오버맵 메모 파일이 손상되어 제외했습니다."),
    ("An overmap note that cannot be kept was left out.", "보관할 수 없는 오버맵 메모는 제외했습니다."),
    ("The traps that the survivor knew were left out.", "생존자가 알고 있던 함정 기록은 제외했습니다."),
    ("A trap of an unknown kind was forgotten.", "알 수 없는 종류의 함정 기억은 잊었습니다."),
    ("A file of remembered squares was damaged and left out.", "기억한 칸 파일이 손상되어 제외했습니다."),
    ("Only the first {} connected BN areas were imported.", "연결된 BN 구역 중 처음 {}곳만 가져왔습니다."),
    ("Liquid beyond 65535 charges in one vessel was omitted.", "한 용기에 담긴 액체는 65535회분까지만 가져왔습니다."),
    ("An endless BN stack was imported as a finite one.", "BN의 무한 묶음은 유한한 수량으로 가져왔습니다."),
    ("Stairs without a saved destination are blocked.", "저장된 도착지가 없는 계단은 막혀 있습니다."),
    ("Stairs without a matching return in the same overmap tile are blocked.", "같은 오버맵 칸에 돌아오는 계단이 없는 계단은 막혀 있습니다."),
    ("Unsupported field types were omitted.", "지원하지 않는 필드는 제외했습니다."),
    ("Other active furniture restarts from its current tile definition.", "그 밖의 작동 중인 가구는 현재 타일의 정의대로 다시 시작합니다."),
    ("Some BN spawn points had no free tile within three squares.", "일부 BN 출현 지점은 세 칸 안에 빈 자리가 없습니다."),
    ("Hordes of an unknown monster group were omitted.", "알 수 없는 몬스터 그룹의 무리는 제외했습니다."),
    ("Some BN horde members found no free square.", "일부 BN 무리 구성원은 놓일 빈 칸이 없습니다."),
    ("Power connections outside the imported submaps were cut.", "가져온 서브맵 밖으로 나가는 전력 연결은 끊었습니다."),
    ("Zones of the unknown BN type {} were omitted.", "알 수 없는 BN 종류 {}의 구역은 제외했습니다."),
    ("BN zones in another dimension were omitted.", "다른 차원에 있는 BN 구역은 제외했습니다."),
    ("A tow cable without its other vehicle came off and lies beside it.", "상대 차량이 없는 견인줄은 풀려서 차량 옆에 놓입니다."),
    ("A BN vehicle zone outside its vehicle was omitted.", "차량 밖에 저장된 BN 차량 구역은 제외했습니다."),
    ("The name of a BN zone was shortened.", "BN 구역의 이름을 줄였습니다."),
    ("Unknown or repeated categories of a BN zone were omitted.", "BN 구역의 알 수 없거나 겹치는 분류는 제외했습니다."),
    ("Fluid pipes outside the imported submaps were cut.", "가져온 서브맵 밖으로 나가는 유체 배관은 끊었습니다."),
    ("One-sided BN fluid pipes were disconnected.", "한쪽에만 있는 BN 유체 배관은 끊었습니다."),
    ("Unknown liquid in a BN fluid grid was omitted.", "BN 유체망의 알 수 없는 액체는 제외했습니다."),
    ("One-sided BN power connections were disconnected.", "한쪽에만 있는 BN 전력 연결은 끊었습니다."),
    ("Saved Lua userdata of the mod {} was omitted.", "모드 {}의 저장된 Lua userdata를 생략했습니다."),
    ("Saved Lua values of the mod {} are not restored.", "모드 {}의 저장된 Lua 값을 복원하지 않았습니다."),
    ("Saved Lua values of the mod {} were not run: the mod is not enabled.", "모드 {}의 저장된 Lua 값을 실행하지 않았습니다: 모드가 켜져 있지 않습니다."),
    // Monsters and pets
    ("Negative moves of non-friendly monsters were omitted.", "우호적이지 않은 몬스터의 음수 이동력은 제외했습니다."),
    ("Fractions below a hundredth of a monster move were omitted.", "몬스터 이동력의 100분의 1 미만은 제외했습니다."),
    ("Temporary allies do not acquire pet or payment permissions.", "일시적인 아군은 반려동물 권한이나 지불 권한을 얻지 않습니다."),
    ("Long monster stuns and knockdowns were limited to 255 seconds.", "몬스터의 긴 기절과 넘어짐을 255초로 제한했습니다."),
    ("Some unsupported monster effects are kept without their behaviour.", "지원하지 않는 일부 몬스터 효과는 동작 없이 남겨 두었습니다."),
    ("Unsupported monster effects were omitted.", "지원하지 않는 몬스터 효과는 제외했습니다."),
    ("Some firearm timers were shortened to the current weapon limits.", "일부 총기 타이머를 현재 무기의 한도로 줄였습니다."),
    ("Some monster attack timers were shortened to the current attack period.", "일부 몬스터의 공격 타이머를 현재 공격 주기로 줄였습니다."),
    ("Unsupported monster attack timers were omitted.", "지원하지 않는 몬스터의 공격 타이머는 제외했습니다."),
    ("Timers of monster attacks without a CRT rule are kept as a record only.", "CRT에 규칙이 없는 몬스터 공격의 타이머는 기록으로만 보관합니다."),
    ("Unknown robot ammunition was omitted.", "알 수 없는 로봇 탄약은 제외했습니다."),
    ("An unsupported BN milking or shearing activity was omitted.", "지원하지 않는 BN 젖 짜기나 털 깎기 작업은 제외했습니다."),
    ("An unsupported BN pet training activity was omitted.", "지원하지 않는 BN 반려동물 훈련 작업은 제외했습니다."),
    ("An unsupported BN pet play activity was omitted.", "지원하지 않는 BN 반려동물 놀이 작업은 제외했습니다."),
    ("An unsupported BN pet stash activity was omitted.", "지원하지 않는 BN 반려동물 가방 보관 작업은 제외했습니다."),
    // Residents and missions
    ("Whole trade goods remain merchant stock, separate from personal equipment. Mission selections and opinions are retained.", "온전한 거래 물품은 개인 장비와 따로 상인의 재고로 남습니다. 고른 의뢰와 평판은 유지합니다."),
    ("Residents saved without all six body parts use torso health.", "부위 여섯 곳의 체력이 모두 저장되지 않은 주민은 상체 체력을 씁니다."),
    ("Effects, bionics and mutations of residents are kept but do not act yet.", "주민의 효과, 생체 모듈과 변이는 보존하지만 아직 작용하지 않습니다."),
    ("Follower rules, guard posts, restock times and companion missions of residents are kept but not followed yet.", "주민의 동료 규칙, 경비 위치, 재입고 시각과 동료 임무는 보존하지만 아직 따르지 않습니다."),
    ("Some effects, bionics, mutations or orders of residents were omitted.", "주민의 일부 효과, 생체 모듈, 변이나 지시는 제외했습니다."),
    ("Follower rules outside the BN range were changed to valid ones.", "BN 범위를 벗어난 동료 규칙은 허용되는 값으로 바꿨습니다."),
    ("Items that residents carry on companion missions were omitted.", "동료 임무에 가져간 주민의 물품은 제외했습니다."),
    ("Followers in other areas guard their original position until recruited.", "다른 구역의 동료는 다시 합류할 때까지 원래 자리를 지킵니다."),
    ("Followers outside the imported area are recorded but cannot accompany you.", "가져온 구역 밖의 동료는 기록만 남고 함께 다닐 수 없습니다."),
    ("Unknown NPC equipment was omitted.", "알 수 없는 NPC 장비는 제외했습니다."),
    ("Unknown NPC martial arts were omitted.", "알 수 없는 NPC 무술은 제외했습니다."),
    ("Some NPC needs were limited to the CRT range.", "일부 NPC의 허기, 갈증과 피로를 CRT 범위로 맞췄습니다."),
    ("Unavailable NPC conversation selections were cleared.", "쓸 수 없는 NPC 대화의 선택을 지웠습니다."),
    ("NPC assignments outside this survivor's journal are not playable.", "이 생존자의 일지에 없는 NPC 의뢰는 진행할 수 없습니다."),
    ("BN missions kept as records only ({}).", "BN 의뢰를 기록으로만 보관합니다({})."),
    ("BN follow-ups require a supported objective and the saved items or locations it uses.", "BN 후속 의뢰에는 지원하는 목표와 그 목표가 쓰는 저장된 물품이나 장소가 필요합니다."),
    ("Local missions use CRT item, skill, time and kill checks. Some BN scripts, including map changes, traits and animal rewards, are unavailable.", "현지 의뢰는 CRT의 물품, 기술, 시간과 처치 판정을 씁니다. 지도 변경, 특성과 동물 보상을 비롯한 일부 BN 스크립트는 쓸 수 없습니다."),
    // Vehicles
    ("Saved vehicle ownership is displayed. Theft and faction penalties are not simulated.", "저장된 차량의 소유자를 표시합니다. 절도와 세력의 불이익은 계산하지 않습니다."),
    ("Vehicle headings use the nearest 45 degrees. Unattended vehicles are parked.", "차량의 방향은 가장 가까운 45도 단위로 맞춥니다. 운전자가 없는 차량은 주차합니다."),
    ("Parked vehicles that did not fit were moved to nearby clear ground.", "원래 자리에 들어가지 않는 주차 차량을 근처 빈 땅으로 옮겼습니다."),
    ("This vehicle device starts switched off: {}.", "이 차량 장치는 꺼진 채 시작합니다: {}."),
    ("A vehicle label without a part was omitted.", "부품이 없는 칸의 차량 라벨은 제외했습니다."),
    ("Vehicle cables to the stationary grid are inactive.", "고정 전력망에 이은 차량 케이블은 작동하지 않습니다."),
    ("Portals and links to other grids are kept as records only. They do not work.", "포털과 원격 전력망 연결은 기록으로만 보관합니다. 작동하지 않습니다."),
    ("A grid connector without its saved vehicle was left disconnected.", "저장된 차량을 찾지 못한 전력망 연결기는 끊긴 채로 두었습니다."),
    ("Some grid devices use the values of the current data.", "일부 전력 장치는 현재 데이터의 값을 씁니다."),
    ("A BN cable without a saved connection is inactive.", "저장된 연결이 없는 BN 케이블은 작동하지 않습니다."),
    ("A power cable beyond this BN area was left disconnected.", "이 BN 구역을 벗어나는 전력 케이블은 끊긴 채로 두었습니다."),
    ("An unmatched BN power cable was left disconnected.", "짝이 없는 BN 전력 케이블은 끊긴 채로 두었습니다."),
    ("Non-fuel internal vehicle part contents omitted.", "연료가 아닌 차량 부품의 내용물은 제외했습니다."),
    ("Unsupported internal vehicle part contents preserved without behavior.", "지원하지 않는 차량 부품 내부 내용물은 동작 없이 보존했습니다."),
    ("Unmatched or duplicate BN vehicle seat claims were ignored.", "맞지 않거나 겹치는 BN 차량 좌석 정보는 무시했습니다."),
    ("Remote vehicle control is unavailable. The survivor starts on foot.", "차량 원격 조종은 쓸 수 없습니다. 생존자는 걸어서 시작합니다."),
    ("No matching working BN seat. The survivor starts on foot, beside the vehicle if necessary.", "맞는 정상 좌석이 BN 차량에 없습니다. 생존자는 걸어서 시작하며 필요하면 차량 옆에 섭니다."),
    ("Only linked followers on a spare seat of the survivor's vehicle remain aboard. Other residents start on foot.", "생존자의 차량에서 빈 좌석에 앉은 동료만 계속 탑승합니다. 다른 주민은 걸어서 시작합니다."),
    ("Saved controls were locked, damaged or unavailable. The survivor starts as a passenger.", "저장된 조종 장치가 잠겼거나 부서졌거나 쓸 수 없습니다. 생존자는 승객으로 시작합니다."),
    ("Saved vehicle engine turned off. No usable driver or drive power.", "저장된 차량의 엔진을 껐습니다. 운전할 사람이나 구동력이 없습니다."),
    ("Saved vehicle velocity {} cm/s converts to {} squares per second after rounding and land speed limits. Unsupported motion stops.", "저장된 차량 속도 {} cm/s는 반올림과 육상 속도 한도를 거쳐 초당 {}칸이 됩니다. 지원하지 않는 움직임은 멈춥니다."),
    ("The world option {} is read, but it has no effect here.", "월드 옵션 {}을(를) 읽었지만 여기서는 적용되지 않습니다."),
    // Monster pursuit
    ("A monster's dragged target was not found, so the monster stopped dragging.", "몬스터가 끌던 대상을 찾지 못해 끌기만 해제했습니다."),
    ("A monster's wander goal outside the imported map was omitted.", "가져온 지도 밖을 가리키는 몬스터의 배회 목표는 제외했습니다."),
    ("A monster on the stairs outside the imported map was omitted.", "가져온 지도 밖의 계단 대기 몬스터는 제외했습니다."),
    ("A monster on the stairs had no free tile within ten squares.", "계단 대기 몬스터가 10칸 안에서 빈 칸을 찾지 못했습니다."),
    // Faction records
    ("A faction relation pointing to an undefined faction was omitted.", "정의되지 않은 세력을 가리키는 관계는 제외했습니다."),
];

/// Warnings of earlier releases, which their saves still show.
const RETIRED: &[(&str, &str)] = &[
    ("The hands-free combat preference is not imported.", "맨손 전투 우선 설정은 가져오지 않습니다."),
    ("Whole trade goods remain merchant stock, separate from personal equipment. Mission selections and opinions are retained. Other dialogue progress resets.", "온전한 거래 물품은 개인 장비와 따로 상인의 재고로 남습니다. 고른 의뢰와 평판은 유지하고 다른 대화의 진행은 초기화합니다."),
    ("Vehicle headings use the nearest 45 degrees. Lights start off and unattended vehicles are parked.", "차량의 방향은 가장 가까운 45도 단위로 맞춥니다. 조명은 꺼진 채 시작하고 운전자가 없는 차량은 주차합니다."),
    ("NPCs use torso health. Whole trade goods remain merchant stock, separate from personal equipment. Mission selections and opinions are retained. Other dialogue progress resets.", "NPC는 상체 체력을 씁니다. 온전한 거래 물품은 개인 장비와 따로 상인의 재고로 남습니다. 고른 의뢰와 평판은 유지하고 다른 대화의 진행은 초기화합니다."),
    (
        "Health was limited to the CRT integer range.",
        "건강 수치를 CRT 정수 범위로 맞췄습니다.",
    ),
    (
        "The {} will not go off, because this game has no rule for its gas, fire or flash. Its remaining fuse was dropped.",
        "{}: 가스, 불이나 섬광을 다루는 규칙이 없어 터지지 않습니다. 남은 시간은 제외했습니다.",
    ),
];

/// Why a mission is only a record.
const REASONS: &[(&str, &str)] = &[
    (
        "giver outside imported area",
        "의뢰인이 가져온 구역 밖에 있음",
    ),
    (
        "world target or scripted progress",
        "월드의 목적지나 스크립트로 진행함",
    ),
    ("unsupported objective", "지원하지 않는 목표"),
    ("expired deadline", "기한이 지남"),
    ("inconsistent deadline", "기한이 맞지 않음"),
    ("changed objective or reward", "목표나 보상이 바뀜"),
];

/// What a survivor was doing in BN: the `verb` of each `activity_type`.
const ACTIVITIES: &[(&str, &str)] = &[
    ("unnamed activity", "이름 없는 작업"),
    ("scanning reading material", "읽을거리 스캔 중"),
    ("reloading", "재장전"),
    ("finding a mount", "탈것 찾기"),
    ("reading", "읽기"),
    ("constructing", "건설하기"),
    ("mining", "채광"),
    ("tidying up", "정리하기"),
    ("deconstructing a vehicle", "차량 해체"),
    ("repairing a vehicle", "차량 수리"),
    ("chopping logs", "통나무 자르기"),
    ("butchering", "도축"),
    ("dissecting", "해부"),
    ("chopping trees", "벌목"),
    ("fishing", "낚시"),
    ("playing", "놀기"),
    ("waiting", "대기"),
    ("washing", "씻기"),
    ("crafting", "제작"),
    ("disassembly", "분해"),
    ("field dressing", "내장 제거하기"),
    ("bleeding", "피 빼기"),
    ("skinning", "가죽 벗기기"),
    ("quartering", "사분할"),
    ("dismembering", "해체"),
    ("salvaging", "재료 회수"),
    ("foraging", "채집"),
    ("interacting with the vehicle", "차량과 상호작용하기"),
    ("training", "수련"),
    ("socializing", "어울리기"),
    ("using first aid", "응급치료"),
    ("burrowing", "굴 파기"),
    ("smashing", "시체 짓이기기"),
    ("charging", "충전중"),
    ("heating", "데우기"),
    ("de-stressing", "스트레스 풀기"),
    ("cutting tissues", "조직 자르기"),
    ("dropping", "내려놓기"),
    ("stashing", "숨기기"),
    ("picking up", "줍기"),
    ("moving items", "물품 옮기기"),
    ("driving", "운전"),
    ("traveling", "이동"),
    ("sorting out the loot", "물품 정리"),
    ("fetching components", "재료 가져오기"),
    ("farming", "농사"),
    ("fertilizing plots", "비료 주기"),
    ("interacting with inventory", "소지품창과 상호작용"),
    ("fiddling with your clothes", "옷 만지작거리기"),
    ("lighting the fire", "불 붙이기"),
    ("working the winch", "윈치 작동시키기"),
    ("filling the container", "용기 채우기"),
    ("milking an animal", "착유"),
    ("shearing an animal", "털깎기"),
    ("hotwiring the vehicle", "배선으로 시동 걸기"),
    ("aiming", "조준"),
    ("using the ATM", "ATM 사용"),
    ("trying to start the vehicle", "시동걸기"),
    ("welding", "용접"),
    ("cracking", "따기"),
    ("picking lock", "자물쇠 따기"),
    ("repairing", "수리"),
    ("mending", "고치기"),
    ("modifying gun", "총기 개조"),
    ("modifying tool", "도구 개조"),
    ("interacting with the NPC", "NPC와 상호작용"),
    ("catching breath", "숨고르기"),
    ("clearing that rubble", "돌 치우기"),
    ("meditating", "명상"),
    ("cutting the metal", "금속 절단"),
    ("cutting the wire", "와이어 절단"),
    ("prying nails", "못빼기"),
    ("chopping down a tree", "벌목"),
    ("chopping a log", "통나무 자르기"),
    ("cutting planks", "널빤지로 가공하기"),
    ("drilling", "구멍 뚫기"),
    ("churning earth", "땅 갈아엎기"),
    ("planting seeds", "씨앗 심기"),
    ("digging", "땅파기"),
    ("filling", "채우기"),
    ("shaving", "깎기"),
    ("cutting your hair", "머리 자르기"),
    ("playing with your pet", "애완동물과 놀기"),
    ("training your pet", "애완동물 훈련시키기"),
    ("trying to fall asleep", "자려고 노력하기"),
    ("being operated on", "수술받기"),
    ("programming override", "프로그래밍 덮어쓰기"),
    ("putting on items", "착용"),
    ("communing with the trees", "나무와 교감하기"),
    ("eating", "먹기"),
    ("consuming", "소비하기"),
    ("casting", "주문 시전하기"),
    ("studying", "공부"),
    ("drinking", "마시기"),
    ("using drugs", "약물 투여"),
    ("using the mind splicer", "마인드 스플라이서 키트 사용"),
    ("hacking", "해킹"),
    ("throwing", "투척"),
    ("enchanting", "인챈트"),
    ("assisting", "보조"),
];

/// The parts of `text` that stand in the places of `{}`.
fn parts<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut pieces = pattern.split("{}").peekable();
    let mut rest = text.strip_prefix(pieces.next()?)?;
    let mut parts = vec![];
    while let Some(piece) = pieces.next() {
        let end = if pieces.peek().is_some() {
            rest.find(piece)?
        } else {
            // The value itself may contain the end of the sentence.
            rest.strip_suffix(piece)?.len()
        };
        parts.push(&rest[..end]);
        rest = &rest[end + piece.len()..];
    }
    rest.is_empty().then_some(parts)
}

/// A warning of an import in the language of the player. An unknown text
/// stays as it is: the player must not miss it.
pub(crate) fn import_warning(warning: &str, language: Language) -> Cow<'_, str> {
    if !language.korean() {
        return warning.into();
    }
    let found = WARNINGS
        .iter()
        .chain(RETIRED)
        .find_map(|(en, ko)| Some((en, ko, parts(en, warning)?)));
    let Some((en, ko, parts)) = found else {
        return warning.into();
    };
    // A value is a name only in its own sentence; an item id is not one.
    let names = match *en {
        en if en.contains("BN activity ") => ACTIVITIES,
        en if en.starts_with("BN missions ") => REASONS,
        _ => &[],
    };
    let korean = |part: &str| {
        let name = names.iter().find(|(en, _)| *en == part);
        name.map_or(part.to_owned(), |(_, ko)| (*ko).to_owned())
    };
    let text = parts.into_iter().fold((*ko).to_owned(), |text, part| {
        text.replacen("{}", &korean(part), 1)
    });
    text.into()
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs, path::Path};

    use super::*;

    fn hangul(text: &str) -> bool {
        text.chars().any(|c| ('가'..='힣').contains(&c))
    }

    /// Every string in a Rust source, without comments and line breaks. A
    /// formatted value becomes `{}`.
    fn strings(source: &str) -> Vec<String> {
        let code = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
            .replace("'\"'", "");
        let mut found = vec![];
        let mut chars = code.chars().peekable();
        while let Some(c) = chars.next() {
            if c != '"' {
                continue;
            }
            let mut text = String::new();
            let mut value = false;
            while let Some(c) = chars.next().filter(|c| *c != '"') {
                match c {
                    '\\' if chars.next() == Some('\n') => {
                        while chars.next_if(|c| c.is_whitespace()).is_some() {}
                    }
                    '\\' => {}
                    '{' => value = true,
                    '}' => {
                        value = false;
                        text.push_str("{}");
                    }
                    c if !value => text.push(c),
                    _ => {}
                }
            }
            found.push(text);
        }
        found
    }

    fn read(dir: &Path, sources: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            // The reasons of a terminal come in both languages already.
            if path.is_dir() && !path.ends_with("tests") && !path.ends_with("consoles") {
                read(&path, sources);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("tests.rs") {
                sources.push(fs::read_to_string(path).unwrap());
            }
        }
    }

    /// The core can gain a warning without a change here, and then a Korean
    /// player would read English again. Collect every sentence in the import
    /// code of the core and look for its Korean text. The reasons why a
    /// mission is only a record are the short texts of one function there.
    #[test]
    fn every_import_warning_of_the_core_has_a_korean_text() {
        let core = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crt-core/src/world");
        let mut sources: Vec<_> = [
            "bn_save.rs",
            "backlog.rs",
            "loot_zones/import.rs",
            "consumption/history.rs",
            "statistics/import.rs",
            "vehicles/decks/arrivals.rs",
            "../character/training/ledger.rs",
        ]
        .map(|file| fs::read_to_string(core.join(file)).unwrap())
        .into();
        read(&core.join("bn_save"), &mut sources);
        let sentences: BTreeSet<_> = sources
            .iter()
            .flat_map(|source| strings(source))
            .filter(|text| {
                text.starts_with(|c: char| c.is_ascii_uppercase()) && text.ends_with('.')
                    || text.starts_with("{}: ") && text.ends_with("separated")
            })
            .collect();
        for text in &sentences {
            // One source compares with the start of a warning.
            let known = |en: &str| en == text || en.starts_with(&format!("{text} "));
            assert!(WARNINGS.iter().any(|(en, _)| known(en)), "{text}");
        }
        for (en, _) in WARNINGS {
            assert!(sentences.contains(*en), "no longer used: {en}");
        }
        let journal = fs::read_to_string(core.join("bn_save/nearby/journal.rs")).unwrap();
        let (_, reasons) = journal.split_once("fn reason(").unwrap();
        let (reasons, _) = reasons.split_once("\nimpl ").unwrap();
        let reasons: BTreeSet<_> = strings(reasons)
            .into_iter()
            .filter(|text| text.contains(' '))
            .collect();
        let known: BTreeSet<_> = REASONS.iter().map(|(en, _)| (*en).to_owned()).collect();
        assert_eq!(reasons, known);
    }

    /// The Korean text must keep the values of a warning in their places. A
    /// text that nobody translated must still reach the player.
    #[test]
    fn a_warning_keeps_its_values() {
        for (en, ko) in WARNINGS.iter().chain(RETIRED) {
            assert!(hangul(ko) && !hangul(en), "{ko}");
            assert_eq!(en.matches("{}").count(), ko.matches("{}").count(), "{en}");
        }
        for (warning, expected) in [
            (
                "The hands-free combat preference is not imported.",
                "맨손 전투 우선 설정은 가져오지 않습니다.",
            ),
            ("Unsaved submaps are blocked with rock.", "저장되지 않은 서브맵은 암석으로 막혀 있습니다."),
            (
                "Ground that BN never saved is drawn from the overmap when you reach it.",
                "BN이 저장하지 않은 지형은 도착할 때 오버맵에서 생성됩니다.",
            ),
            ("backpack: nested solid items separated", "backpack: 안에 든 고체 물품을 꺼내 따로 두었습니다"),
            (
                "BN missions kept as records only (expired deadline).",
                "BN 의뢰를 기록으로만 보관합니다(기한이 지남).",
            ),
            (
                "Saved vehicle velocity -894 cm/s converts to 2 squares per second after rounding and land speed limits. Unsupported motion stops.",
                "저장된 차량 속도 -894 cm/s는 반올림과 육상 속도 한도를 거쳐 초당 2칸이 됩니다. 지원하지 않는 움직임은 멈춥니다.",
            ),
            (
                "Parked vehicles that did not fit were moved to nearby clear ground.",
                "원래 자리에 들어가지 않는 주차 차량을 근처 빈 땅으로 옮겼습니다.",
            ),
            (
                "Health was limited to the CRT integer range.",
                "건강 수치를 CRT 정수 범위로 맞췄습니다.",
            ),
            (
                "The BN activity in progress was omitted: crafting.",
                "진행 중이던 BN 작업은 제외했습니다: 제작.",
            ),
            (
                "The BN activity planned at a destination was omitted: farming.",
                "도착한 뒤 시작할 BN 작업은 제외했습니다: 농사.",
            ),
            (
                "Suspended BN activity 2 was omitted: butchering.",
                "멈춰 둔 BN 작업 2번은 제외했습니다: 도축.",
            ),
            (
                "Further suspended BN activities were omitted: 76.",
                "그 밖에 멈춰 둔 BN 작업도 제외했습니다: 76개.",
            ),
            (
                "A suspended BN activity was omitted: ACT_MOD.V2.",
                "멈춰 둔 BN 작업은 제외했습니다: ACT_MOD.V2.",
            ),
            (
                "A suspended BN activity was omitted: expired deadline.",
                "멈춰 둔 BN 작업은 제외했습니다: expired deadline.",
            ),
            (
                "mining: nested solid items separated",
                "mining: 안에 든 고체 물품을 꺼내 따로 두었습니다",
            ),
            ("Something new.", "Something new."),
        ] {
            assert_eq!(import_warning(warning, Language::Ko), expected);
            assert_eq!(import_warning(warning, Language::En), warning);
        }
    }

    /// A new or renamed activity of BN would reach a Korean player in
    /// English. Compare the table with the verbs of the shipped data.
    #[test]
    fn every_bn_activity_has_a_korean_name() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json/player_activities.json");
        let records: Vec<serde_json::Value> =
            serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
        let verbs: BTreeSet<_> = records
            .iter()
            .filter(|r| r["type"] == "activity_type")
            .filter(|r| r["id"] != "ACT_NULL" && r["id"] != "ACT_MIGRATION_CANCEL")
            .map(|r| r["verb"].as_str().unwrap())
            .chain(["unnamed activity"])
            .collect();
        assert_eq!(verbs.len(), 100);
        assert_eq!(ACTIVITIES.len(), 100);
        assert_eq!(verbs, ACTIVITIES.iter().map(|(en, _)| *en).collect());
        assert!(ACTIVITIES.iter().all(|(_, ko)| hangul(ko)));
    }
}
