# Rust 이식 현황

[한국어 실행 안내](../README.ko.md) · [English quick start](../README.md) · [v0.4 저장과 재개](docs/inventory.ko.webp) · [v0.3 생존 모드](docs/survival.ko.webp) · [v0.2 평화 모드](docs/valley.ko.webp) · [라이선스](../LICENSE.txt)

CRT 0.4의 기준은 [Cataclysm: Bright Nights의 `97f2756c01`](https://github.com/cataclysmbn/Cataclysm-BN/commit/97f2756c013934d2ba88c40d64114ca5dfbc09e9)입니다.
원본 C++ 엔진은 동작을 비교할 수 있도록 기존 위치에 두었습니다. Cargo는 Rust 코드만 빌드합니다.
두 임무 모두 실행할 때 이 저장소의 [BN 데이터](../data/json)를 읽습니다.

## 황혼 계곡에서 살아남기

저장소 루트에서 `cargo run --locked -- --survival`을 실행합니다. 기본 시드는 42입니다.
E4 대피소 `[101, 77]`에서 출발해 B4 창고 `[42, 77]`에서 배터리를 얻고 E2 중계탑 `[114, 29]`에 도착해야 합니다.
새 계곡에서 시작하려면 `--survival --seed random`을 사용하세요.

```sh
cargo run --locked -- --survival --overmap
cargo run --locked -- --survival --demo
keys=$(cargo run --quiet --locked -- --survival --route)
cargo run --quiet --locked -- --survival --replay "$keys"
```

`--route`는 표준 출력에 이동과 공격에 필요한 키를, 표준 오류에 `seed=42 survival=true`를 기록합니다.
`--replay`는 같은 모드와 시드에서 입력을 재생해 최종 상태를 JSON으로 출력합니다.
생존 모드에는 `hp`, `kills`와 살아남은 좀비의 체력·위치 목록 `zombies`가 포함됩니다.
모든 임무에서 소지품이 있으면 `inventory`에 아이템 ID별 수량을 기록합니다. 수량이 0인 아이템은 제외하고 소지품이 비면 `inventory` 자체를 생략합니다.
시간 단위는 이동 점수이며 100점이 게임 시간 1초입니다.

| 시드 42의 완주 경로 | 제한 시간 | 소요 시간 | 남은 시간 | 최종 상태 |
| --- | ---: | ---: | ---: | --- |
| 생존 모드 `--survival` | 279초 | 199.06초 | 79.94초 | 송신 성공, HP 53, 3마리 처치, 붕대 3개 |
| 평화 모드 `--seed 42` | 271초 | 193.06초 | 77.94초 | 송신 성공 |

### 전투와 추적

- [기본 좀비 `mon_zombie`](../data/json/monsters/zed-classic.json)의 체력은 80, 속도는 70, 야간 시야는 3칸입니다.
  공격 피해는 3면체 주사위 세 개의 합으로 3에서 9 사이입니다. [카탈로그](crt-core/src/catalog.rs)는 이 다섯 개의 원본 수치를 읽고 검증합니다.
- 생존자 체력은 100입니다. 인접한 `Z` 쪽으로 이동하면 제자리에서 1초 동안 40의 피해를 줍니다.
  두 번 공격해 처치한 뒤 다시 이동하면 그 칸으로 들어갑니다. 시드 42에서 처음 `s`를 네 번 누르면 남쪽 문이 열립니다.
  세 번 더 누르면 첫 좀비를 처치하고 체력이 91 남습니다. 문을 연 뒤 공격하지 않고 `.`으로 계속 대기하면 29초째에 사망합니다.
- [턴 처리](crt-core/src/world.rs)는 플레이어의 행동을 먼저 적용하고 살아 있는 좀비를 배치 순서대로 처리합니다.
  플레이어가 쓴 시간을 최대 1초씩 나누어 좀비별 속도에 따라 이동 점수를 더합니다. 추적 중에는 소수점 이하 잔여 점수도 보존합니다.
  대기 키를 눌러도 좀비는 움직입니다. 벽에 막혀 이동할 수 없을 때는 시간이 흐르지 않습니다.
- [추적](crt-core/src/world/chase.rs)은 야간 시야 안에서 장애물에 가리지 않은 생존자를 발견하면 시작됩니다.
  좀비는 반경 6칸 안에서 이동 비용과 다른 좀비의 위치를 고려하고, 시야에서 놓치면 마지막으로 본 곳을 최대 5초간 추적합니다.
  닫힌 문을 스스로 열지 못하며, 목표가 없을 때는 이동 점수를 비축하지 않습니다.
- 체력이 0이 되면 그 행동에서 중계탑에 도착했어도 사망합니다. 시간 초과와 송신 성공보다 사망 판정이 우선합니다.

### 아이템과 소지품

[월드의 아이템](crt-core/src/world/items.rs)은 바닥에 놓인 묶음과 생존자가 가진 수량으로 구분합니다.
아이템 칸에 들어서면 그 묶음을 한 번에 줍습니다. 이동 외에 추가 시간은 들지 않습니다.
**I**를 눌러 [소지품 화면](crt/src/view/inventory.rs)을 열면 시간이 멈춥니다. **I**나 **Esc**로 닫습니다.

| 표시 | BN 정의 | CRT에서 하는 일 |
| --- | --- | --- |
| `*` 중형 배터리 | [`medium_battery_cell`](../data/json/items/battery.json), 용량 500 | 모든 임무에서 하나를 줍고, 제한 시간 안에 중계기에 도착하면 자동으로 장착해 송신합니다. |
| `!` 붕대 | [`bandages`](../data/json/items/comestibles/med.json), 한 묶음 3개 | 생존 모드에서 대피소 한 곳과 오두막 세 곳에 한 묶음씩 놓입니다. 지도에서 보이는 붕대는 경로 안내를 켜도 표시됩니다. |

생존 모드의 이동 화면이나 소지품 화면에서 **F**를 누르면 붕대 한 개를 사용합니다.
CRT는 `bandages_power` 4에 5를 곱해 최대 20 HP를 먼저 회복한 뒤 `move_cost` 300점에 해당하는 3초 동안 좀비의 행동을 처리합니다.
회복량은 잃은 체력까지만 적용합니다. 체력이 가득 찼거나 붕대가 없으면 아이템과 시간을 쓰지 않습니다.
현재 지원하는 아이템은 이 두 종류입니다. 배터리 용량은 소지품에 표시하며 충전과 방전, BN의 부위별 치료는 아직 구현하지 않았습니다.

## 저장과 재개

플레이 중 **P**를 누르면 시간을 쓰지 않고 저장합니다. 소지품과 지역 지도 화면에서도 저장할 수 있습니다.
**P**는 `--save 경로`, `--load 경로`, 현재 폴더의 `crt-save.json` 순서로 저장할 파일을 정합니다.
**R**은 불러온 시점과 관계없이 임무 시작 시점의 지형, 소지품, 적, 체력, 전투 난수 상태를 복원합니다.

```sh
cargo run --quiet --locked -- --survival --replay sssssss --save demo.json
cargo run --quiet --locked -- --load demo.json --replay if
cargo run --quiet --locked -- --survival --replay sssssssif
```

첫 명령은 시드 42에서 첫 좀비를 처치한 직후인 7초째에 저장합니다. 이때 체력은 91이고 붕대가 세 개 있습니다.
두 번째는 파일을 불러와 소지품을 열고 치료합니다. 세 번째는 처음부터 같은 행동을 이어서 수행합니다.
두 결과는 모두 체력 100, `inventory` 값 `{"bandages":2}`, 경과 시간 1,000점으로 일치합니다.

- `--save`를 지정하면 정상 종료 후 자동 저장합니다. 대화형 터미널이 없으면 화면에 표시한 상태를 저장하고,
  `--replay`와 함께 쓰면 지정한 키를 모두 재생한 뒤 저장합니다. 리플레이 키에는 `p`를 넣을 수 없습니다.
- `--load`와 `--save`는 일반 플레이나 `--replay`에서만 사용합니다. `--load`는 저장된 시드와 모드를 복원하므로
  `--seed`와 `--survival`을 함께 지정할 수 없습니다. `--load`만 쓰면 **P**를 누르기 전까지 원본 파일을 유지합니다.
- [CRT 저장 파일](crt/src/checkpoint.rs)은 행동 기록을 재생해 문, 소지품, 좀비의 위치와 남은 이동 점수, 전투 난수 상태를 복구합니다.
  같은 CRT 버전과 BN 데이터를 사용해야 합니다. 체크섬으로 손상 여부를 검사하고 지도나 규칙 데이터가 달라지면 불러오기를 중단합니다.
  기존 파일은 유효한 CRT 저장 파일인 경우에만 교체합니다. BN 저장 파일은 호환되지 않습니다.
- 대화형 플레이에서는 시작 전에 `--save` 경로에 임시 파일을 쓸 수 있는지 확인합니다. 카탈로그가 읽는 BN 데이터 폴더 안에는 JSON 저장 파일을 만들 수 없습니다.

## 월드 생성과 경로 안내

1. [지역 지도](crt-core/src/overmap/mod.rs)는 5×5 구역에 강, 다리 두 곳, 대피소, 창고, 중계탑과 오두막 세 채를 배치하고 도로를 잇습니다.
2. [구역 생성기](crt-core/src/overmap/terrain.rs)는 시드와 구역 좌표로 각 24×24 구역을 채웁니다.
   [지형과 건물 배치](crt-core/data/valley.json)는 BN 지형·가구와 팔레트를 사용합니다.
   구역 경계를 건너도 같은 120×120 지도에서 이동을 계속합니다.
3. 생존 모드에서는 건물 여섯 채의 입구 바깥과 다리 두 곳에 각각 좀비 한 마리를 배치합니다.
   [A* 경로 탐색](crt-core/src/map/route.rs)은 지형과 가구의 이동 비용, 닫힌 문을 여는 비용을 반영합니다.
   [임무 생성기](crt/src/mission.rs)는 월드 사본에서 완주를 시도합니다. 좀비가 길을 막으면 처치하고 다시 이동하며
   첫 구간의 문과 적, 난수 상태를 다음 구간에 이어서 사용합니다. 완주 시간에 40%를 더하고 초 단위로 올림해 제한 시간을 정합니다.
4. [대화형 입력과 리플레이](crt/src/controls.rs)는 같은 키 처리 코드를 사용합니다.
   `M`으로 지역 지도를 보거나 `G`로 경로를 확인해도 게임 시간은 흐르지 않습니다.
   [도보 안내](crt/src/view/valley.rs)는 이동과 문 열기에 걸리는 시간을 표시합니다. 전투와 치료에 걸리는 시간은 별도로 고려해야 합니다.

[SplitMix64](crt-core/src/random.rs)를 사용하며 지도 생성과 전투의 난수열을 분리합니다.
같은 CRT 빌드와 데이터에서 같은 모드와 시드로 시작하면 입력을 재현할 수 있습니다. 시드는 부호 없는 64비트 정수입니다.
`--seed random`으로 시작했다면 화면의 시드 번호를 기록하세요. BN이나 다른 CRT 버전과의 시드 호환은 보장하지 않습니다.

## 원본 지도 읽기

```sh
cargo run --locked -- --check-data
cargo run --locked -- --list-maps
cargo run --locked -- --mapgen radio_tower --seed 42
cargo run --locked -- --mapgen dairy_farm_NW --seed 42
cargo run --locked -- --mapgen dairy_farm_NE --seed 42
```

| 기준 데이터 | 수량 | 확인 범위 |
| --- | ---: | --- |
| 지형 / 가구 | 815 / 495종 | 배치 가능한 정의만 셉니다. 지형 별칭 58개와 가구 별칭 1개도 인식합니다. |
| 이름 있는 팔레트 | 207개 | 포함 순서, 지형·가구 참조, 가중치, 매개변수와 순환 참조 |
| 기본 지역 치환 | 19개 | 지형 15개, 가구 4개의 가중치 표 |
| 지원하는 `mapgen` 레코드 | 634개 | 각 레코드의 지형·가구 레이어를 시드 0으로 생성 |
| 미리보기 ID | 1,168개 | 중복과 빈 구역 `null`을 뺀 24×24 구역 목록 |

[카탈로그](crt-core/src/catalog.rs)는 현재 디렉터리와 실행 파일의 상위 경로에서 `data/json`을 찾습니다.
`--data-dir 경로`를 지정하면 해당 폴더만 읽습니다. 일반 `.json` 파일의 최상위 객체 또는 배열을 처리합니다.
[BN의 지형·가구 정의](../src/map/mapdata.cpp)에서 `copy-from`은 파일 순서에 관계없이 해석합니다.
[플래그 규칙](../src/utils/assign.h)에 따라 `flags`는 교체하고 `extend.flags`를 추가한 뒤 `delete.flags`를 제거합니다. 가구의 `abstract` 9개는 상속에만 사용합니다.
몬스터는 `MONSTER` 중 `mon_zombie` 한 종만 읽습니다. 이 정의에는 체력, 속도, 야간 시야, 공격 주사위 수와 면수가
모두 양의 정수로 직접 지정되어야 합니다. 몬스터의 `copy-from` 상속은 아직 지원하지 않습니다.

[지도 색인](crt-core/src/mapgen/library.rs)은 미리보기와 데이터 검사 때만 구성합니다.
[BN의 `om_terrain`](../docs/en/mod/json/map/mapgen.md)은 단일 ID, 같은 지도를 공유하는 ID 목록, 구역별 ID 행렬을 허용합니다.
여러 구역에 걸친 지도는 먼저 전체를 생성하고 요청한 구역을 잘라냅니다. 위의 두 농장 구역처럼 같은 지도를 나눠 가진 구역에는
같은 시드를 사용해야 울타리 재료가 이어집니다. 한 ID에 지원되는 변형이 여러 개라면 `weight`로 하나를 선택합니다.

[지도 생성기](crt-core/src/mapgen/mod.rs)는 `rows`, `fill_ter`, `palettes`, `parameters`, `mapping`, `terrain`, `furniture`를 읽습니다.
[팔레트](crt-core/src/mapgen/palette.rs)는 중첩할 수 있으며 결합 문자를 포함해 화면 한 칸 너비의 기호를 키로 사용합니다.
팔레트 선택과 매개변수 기본값은 지도 전체에 공유되고 각 칸의 후보는 따로 추첨합니다.
배치가 끝나면 [기본 지역 설정](../data/json/regional_map_settings.json)에 따라 `t_region_groundcover` 등을
풀이나 흙으로 [치환](crt-core/src/mapgen/region.rs)합니다. 존재하지 않는 참조나 순환 치환은 로딩 오류입니다.

## 이동과 시야

`crt-core`는 터미널과 독립적입니다. [지도](crt-core/src/map.rs)는 카탈로그의 정의를 빌려 쓰며, 문을 열면 그 칸이 가리키는 정의만 바뀝니다.
[월드](crt-core/src/world.rs)는 입력에 따른 행동 결과와 누적 이동 점수를 관리합니다.
[클라이언트](crt/src/main.rs)는 임무, [한국어·영어 화면](crt/src/view.rs)과 터미널 입력을 담당합니다.

- [좌표](crt-core/src/geometry.rs)는 왼쪽 위가 `[0, 0]`이며 오른쪽과 아래로 증가합니다.
- 지형 비용이 0이거나 가구 비용이 음수이면 통과할 수 없습니다. 나머지는 두 비용을 합칩니다.
  [BN 이동 규칙](../src/map/map.cpp)에 따라 출발지와 도착지의 비용 합에 상하좌우 이동은 50, 대각선 이동은 71을 곱한 뒤 2로 나눠 나머지를 버립니다.
  `Distance::Square`에서는 대각선에도 50을 곱합니다.
- [시야 선분](../src/math/line.cpp)의 중간 칸마다 지형과 가구의 `TRANSPARENT`를 따로 확인합니다.
  불투명한 칸 자체는 보입니다. 열린 골판지 문은 걸어서 통과할 수 있어도 시야를 가립니다.
  두 임무 모두 평면도를 알고 시작하며, 색상 모드에서는 시야 밖을 어둡게 표시합니다. `NO_COLOR=1`로 색상을 끌 수 있습니다.

황혼 계곡은 CRT 전용 단일 층 월드입니다. 지도 미리보기와 검사에서는 지원되는 지형과 가구만 다룹니다.
생존 모드의 턴 처리, 추적과 공격은 CRT 전용 규칙입니다. BN의 명중·회피, 방어구, 물기와 붙잡기 등 특수 공격은 아직 지원하지 않습니다.
BN 전체 월드 생성, 층간 이동, 차량, 원본 지도에 지정된 아이템·몬스터 배치, 광원과 지도 기억, JSONC, Lua, 모드와 BN 저장 파일도 이후 이식 범위입니다.

## 검증

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --locked --release --bin crt seed_sweep -- --ignored
cargo test --locked --release --test library mapgen_id_sweep -- --ignored
```

- [도로 연결 검사](crt-core/tests/overmap.rs)는 시드 257개에서 모든 건물과 다리를 방문할 수 있는지 확인합니다.
  [통합 테스트](crt-core/tests/checkout.rs)는 시드 42의 25개 구역을 역순으로 생성해 한 번에 만든 지도의 14,400칸과 대조합니다.
- [전투 테스트](crt-core/tests/combat.rs)는 공격과 반격 순서, 속도별 행동 횟수, 추적과 문으로 가린 시야를 검사합니다.
  [기본 좀비 데이터 테스트](crt-core/tests/monsters.rs)는 원본 수치와 잘못된 입력 처리를 확인합니다.
- [아이템 테스트](crt-core/tests/items.rs)는 습득과 소모, 치료와 피격 순서를 확인합니다.
  [저장과 재개 테스트](crt/tests/checkpoint.rs)는 별도 프로세스에서 재개한 결과를 중단 없이 진행한 결과와 대조하고 손상된 파일을 보호하는지 확인합니다.
- [`valley_seed_sweep`과 `survival_seed_sweep`](crt/src/tests.rs)은 평화 모드와 생존 모드에서 각각 시드 0부터 1023까지 1,024개의 완주 입력을 재생합니다.
  생존 모드에서는 각 시드의 경로 중간에 저장 데이터를 만들고 다시 읽어 좀비의 추적 상태와 행동 점수, 완주 결과를 연속 플레이와 비교합니다.
  [`mapgen_id_sweep`](crt-core/tests/library.rs)은 시드 42로 모든 미리보기 ID의 크기와 지역 치환 결과를 확인합니다.
- 고정 임무 [황혼 중계소](crt/data/relay.json)의 기존 입력도 유지합니다. 아래 경로는 3,800점 중 3,300점을 쓰고 송신에 성공합니다.

```sh
cargo run --quiet --locked -- --replay "dd wwwww wwwww dddddd dddddd dddddd"
```

### C++ 원본과 대조하기

[BN C++ 빌드 환경](../docs/en/dev/building/cmake.md)과 [just](https://just.systems/)가 필요합니다.
[Catch2 테스트](../tests/rusty_twilight_reference_test.cpp)는 실행할 때마다 `test_user_dir_crt/`의 내용을 지우고
`crt-reference.json`에 새 기준값을 씁니다. 이 폴더는 테스트 전용으로 사용하세요.

```sh
just crt-compare
```

[Rust 비교 프로그램](crt-core/examples/compare_bn.rs)은 기준 커밋에서 총 8,524건을 대조합니다.
지형 815종과 가구 495종의 비용·기호·문 전환·플래그, 49×49 영역의 선분 2,401개, 이동 196가지,
지도 8개 구역의 4,608칸, 기본 좀비의 수치 5개, 아이템 수치 4개가 대상입니다. 각 칸의 지형과 가구 ID를 모두 확인하며, 차이가 있으면 첫 불일치를 출력하고 실패합니다.
좀비 비교 범위는 `hp`, `speed`, `vision_night`, `melee_dice`, `melee_dice_sides`입니다.
아이템은 중형 배터리의 `capacity`와 붕대의 `charges`, 치료 행동의 `bandages_power`와 `move_cost`를 대조합니다.
이 검사는 BN이 읽은 수치를 확인합니다. 실제 전투와 치료 결과에는 CRT의 규칙을 적용합니다.
지도 표본에는 큰 지도의 일부인 `urban_20_2`와 `lumbermill_1_1_roof`도 포함됩니다.

원본 엔진과 기준 데이터가 그대로라면 기존 파일로 다시 비교할 수 있습니다.

```sh
cargo run --locked -p crt-core --example compare_bn -- test_user_dir_crt/crt-reference.json
```

## 다음 이식 단위

1. 적과 무기 종류를 늘리고 공격 범위와 피해량에 따른 전투 결과를 검증합니다.
2. 무기와 방어구를 소지품에서 장착하고 교체할 수 있도록 확장합니다.
3. 원본 지도에 지정된 아이템과 몬스터의 배치 규칙을 이식하고 BN과 대조합니다.

원본을 갱신할 때는 `git fetch upstream` 후 기준 커밋과 새 `upstream/main` 사이의
`src/map`, `src/mapgen`, `src/regional_settings.cpp`, `src/math`, `data/json` 변경을 확인합니다.
카탈로그 수나 재생 결과가 달라지면 관련 BN 정의와 규칙을 검토한 뒤 테스트와 문서를 함께 갱신합니다.
