# Rust 이식 현황

[한국어 실행 안내](../README.ko.md) · [English quick start](../README.md) · [v0.5 장비와 전투](docs/gear.ko.webp) · [v0.4 저장과 재개](docs/inventory.ko.webp) · [v0.3 생존 모드](docs/survival.ko.webp) · [v0.2 평화 모드](docs/valley.ko.webp) · [라이선스](../LICENSE.txt)

CRT 0.6.0의 기준은 [Cataclysm: Bright Nights의 `97f2756c01`](https://github.com/cataclysmbn/Cataclysm-BN/commit/97f2756c013934d2ba88c40d64114ca5dfbc09e9)입니다.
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

`--route`는 표준 출력에 장비를 갖추고 이동·공격하는 키를, 표준 오류에 `seed=42 survival=true`를 기록합니다.
`--replay`는 같은 모드와 시드에서 입력을 재생해 최종 상태를 JSON으로 출력합니다.
생존 모드에서는 `hp`, `kills`와 살아남은 좀비의 BN ID·체력·위치 목록 `zombies`를 확인할 수 있습니다.
`equipment`에는 장착한 무기와 방어구의 ID(`weapon`, `armor`)와 현재 공격력·방어력(`attack_damage`, `protection`)이 들어갑니다.
비어 있는 장비 칸의 값은 `null`입니다.
모든 임무에서 소지품이 있으면 `inventory`에 아이템 ID별 수량을 기록합니다. 수량이 0인 아이템은 제외하고 소지품이 비면 `inventory` 자체를 생략합니다.
시간 단위는 이동 점수이며 100점이 게임 시간 1초입니다.

| 시드 42의 완주 경로 | 제한 시간 | 소요 시간 | 남은 시간 | 최종 상태 |
| --- | ---: | ---: | ---: | --- |
| 생존 모드 `--survival` | 285초 | 203.06초 | 81.94초 | 송신 성공, HP 65, 2마리 처치, 방망이·재킷 장착, 붕대 3개 |
| 평화 모드 `--seed 42` | 271초 | 193.06초 | 77.94초 | 송신 성공 |

### 전투와 추적

[좀비 세 종류](../data/json/monsters/zed-classic.json)의 야간 시야는 모두 3칸입니다.
속도는 1초에 얻는 행동 점수이고, 공격 비용은 한 번 공격할 때 쓰는 점수입니다.
예를 들어 강인한 좀비는 행동 점수가 0인 상태에서 바로 옆에 있는 생존자를 공격하려면 115점이 필요합니다.
첫 1초에 얻은 85점으로는 부족해 2초째에 공격하고 55점을 남깁니다.

| 기호 | 종류와 BN ID | 배치 | HP | 속도 | 공격 비용 | 피해 |
| --- | --- | --- | ---: | ---: | ---: | --- |
| `Z` | 일반 좀비 `mon_zombie` | 대피소, 창고, 오두막 세 채 | 80 | 70 | 100 | 3d3 (3~9) |
| `z` | 부패한 좀비 `mon_zombie_rot` | 다리 두 곳 | 55 | 70 | 100 | 3d2 (3~6) |
| `B` | 강인한 좀비 `mon_zombie_tough` | 중계탑 | 100 | 85 | 115 | 4d3 (4~12) |

- 생존자는 체력 100으로 시작합니다. 인접한 좀비 쪽으로 이동하면 제자리에서 1초 동안 공격합니다.
  맨손 피해는 40이고 방망이를 들면 66입니다. 부패한 좀비는 방망이로 한 번, 일반 좀비와 강인한 좀비는 두 번 공격하면 처치합니다.
  처치한 칸으로 들어가려면 한 번 더 이동합니다.
- 시드 42의 첫 전투에서 장비의 효과를 비교할 수 있습니다. 시작하자마자 `s`를 일곱 번 누르면 일반 좀비를 처치하고 체력이 91 남습니다.
  먼저 `aeddva`로 두 장비를 갖춘 뒤 같은 동작을 하면 재킷이 두 번의 공격에서 각각 3씩 막아 체력이 97 남습니다.
  장비 없이 `ssss`로 문만 연 뒤 `.`으로 계속 대기하면 29초째에 사망합니다.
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
| `/` 야구 방망이 | [`bat`](../data/json/items/melee/bludgeons.json), `bashing` 26 | 출발 지점 서쪽 한 칸에 있습니다. **E**로 들거나 넣습니다. |
| `[` 가죽 재킷 | [`jacket_leather`](../data/json/items/armor/coats.json), `material_thickness` 3 | 출발 지점 동쪽 한 칸에 있습니다. **V**로 입거나 벗습니다. |

생존 모드에서는 이동 화면과 소지품 화면에서 **E**, **V**, **F**를 쓸 수 있습니다.
장비를 줍기만 하면 가방에 들어갑니다. 장착하거나 해제하면 1초가 지나고 적도 행동합니다.
장착한 장비도 소지 수량에 포함됩니다. 소지하지 않은 장비를 사용하려 하면 시간이 흐르지 않습니다.
CRT는 방망이의 타격 수치를 맨손 피해에 더합니다. 재킷을 입으면 맞을 때마다 두께만큼 피해를 줄이며, 피해의 최솟값은 0입니다.
옷을 입거나 벗은 효과는 그 행동에 대한 적의 반격부터 적용됩니다.

**F**로 붕대 한 개를 사용합니다.
CRT는 `bandages_power` 4에 5를 곱해 최대 20 HP를 먼저 회복한 뒤 `move_cost` 300점에 해당하는 3초 동안 좀비의 행동을 처리합니다.
회복량은 잃은 체력까지만 적용합니다. 체력이 가득 찼거나 붕대가 없으면 아이템과 시간을 쓰지 않습니다.
배터리 용량은 소지품에 표시하며 충전과 방전, BN의 부위별 치료는 아직 구현하지 않았습니다.

## 저장과 재개

플레이 중 **P**를 누르면 시간을 쓰지 않고 저장합니다. 소지품과 지역 지도 화면에서도 저장할 수 있습니다.
**P**는 `--save 경로`, `--load 경로`, 현재 폴더의 `crt-save.json` 순서로 저장할 파일을 정합니다.
**R**은 불러온 시점과 관계없이 임무 시작 시점의 지형, 소지품, 장비, 적, 체력, 전투 난수 상태를 복원합니다.
v0.6.0은 이전 버전의 저장 파일을 불러오거나 덮어쓸 수 없습니다. 예전 `crt-save.json`이 있다면 `--save crt-v06.json`으로 새 임무를 저장하세요.

```sh
cargo run --quiet --locked -- --survival --replay "aeddva ssssss" --save demo-v06.json
cargo run --quiet --locked -- --load demo-v06.json --replay sif
cargo run --quiet --locked -- --survival --replay "aeddva sssssssif"
```

첫 명령은 시드 42에서 장비를 갖추고 첫 좀비를 한 번 공격한 12초째에 저장합니다. 이때 생존자의 체력은 97, 좀비의 체력은 14입니다.
두 번째는 저장 파일을 불러와 좀비를 처치하고 소지품을 열어 치료합니다. 세 번째는 처음부터 같은 행동을 수행합니다.
두 결과 모두 체력 100, 방망이와 재킷 각 1개 장착, 붕대 2개, 경과 시간 1,600점으로 일치합니다.

- `--save`를 지정하면 정상 종료 후 자동 저장합니다. 대화형 터미널이 없으면 화면에 표시한 상태를 저장하고,
  `--replay`와 함께 쓰면 지정한 키를 모두 재생한 뒤 저장합니다. 리플레이 키에는 `p`를 넣을 수 없습니다.
- `--load`와 `--save`는 일반 플레이나 `--replay`에서만 사용합니다. `--load`는 저장된 시드와 모드를 복원하므로
  `--seed`와 `--survival`을 함께 지정할 수 없습니다. `--load`만 쓰면 **P**를 누르기 전까지 원본 파일을 유지합니다.
- [CRT 저장 파일](crt/src/checkpoint.rs)은 행동 기록을 재생해 문, 소지품과 장착 상태, 좀비의 위치와 남은 이동 점수, 전투 난수 상태를 복구합니다.
  같은 CRT 버전과 BN 데이터를 사용해야 합니다. 체크섬으로 손상 여부를 검사하고 지도, 장비 수치, 좀비 능력치 등 규칙 데이터가 달라지면 불러오기를 중단합니다.
  기존 파일은 유효한 CRT 저장 파일인 경우에만 교체합니다. BN 저장 파일은 호환되지 않습니다.
- 대화형 플레이에서는 시작 전에 `--save` 경로에 임시 파일을 쓸 수 있는지 확인합니다. 카탈로그가 읽는 BN 데이터 폴더 안에는 `.json`이나 `.jsonc` 저장 파일을 만들 수 없습니다.

## 월드 생성과 경로 안내

1. [지역 지도](crt-core/src/overmap/mod.rs)는 5×5 구역에 강, 다리 두 곳, 대피소, 창고, 중계탑과 오두막 세 채를 배치하고 도로를 잇습니다.
2. [구역 생성기](crt-core/src/overmap/terrain.rs)는 시드와 구역 좌표로 각 24×24 구역을 채웁니다.
   [지형과 건물 배치](crt-core/data/valley.json)는 BN 지형·가구와 팔레트를 사용합니다.
   구역 경계를 건너도 같은 120×120 지도에서 이동을 계속합니다.
3. 생존 모드에서는 건물 여섯 채의 입구 바깥과 다리 두 곳에 각각 좀비 한 마리를 배치합니다.
   [A* 경로 탐색](crt-core/src/map/route.rs)은 지형과 가구의 이동 비용, 닫힌 문을 여는 비용을 반영합니다.
   [임무 생성기](crt/src/mission.rs)는 월드 사본에서 완주를 시도합니다. 생존 모드에서는 먼저 `4e66v4`로 두 장비를 갖추고 출발 지점으로 돌아옵니다. 좀비가 길을 막으면 처치하고 다시 이동하며
   첫 구간의 문과 적, 난수 상태를 다음 구간에 이어서 사용합니다. 완주 시간에 40%를 더하고 초 단위로 올림해 제한 시간을 정합니다.
4. [대화형 입력과 리플레이](crt/src/controls.rs)는 같은 키 처리 코드를 사용합니다.
   `M`으로 지역 지도를 보거나 `G`로 경로를 확인해도 게임 시간은 흐르지 않습니다.
   [도보 안내](crt/src/view/valley.rs)는 이동과 문 열기에 걸리는 시간을 표시합니다. 장비 교체, 전투와 치료에 걸리는 시간은 별도로 고려해야 합니다.

[SplitMix64](crt-core/src/random.rs)를 사용하며 지도 생성과 전투의 난수열을 분리합니다.
같은 CRT 빌드와 데이터에서 같은 모드와 시드로 시작하면 입력을 재현할 수 있습니다. 시드는 부호 없는 64비트 정수입니다.
`--seed random`으로 시작했다면 화면의 시드 번호를 기록하세요. BN이나 다른 CRT 버전과의 시드 호환은 보장하지 않습니다.

## 원본 지도 읽기

`--mapgen ID`는 24×24 구역의 지형과 가구를 보여 줍니다. 기본 시드는 0입니다.
`--spawns map`을 붙이면 그 위에 아이템과 몬스터가 표시됩니다. `--spawns json`은 같은 배치 정보를 JSON으로 출력합니다.
이 기능은 원본 데이터 검사와 미리보기용입니다. 황혼 계곡과 황혼 중계소에서는 각 임무의 기존 배치를 사용합니다.

```sh
cargo run --locked -- --check-data
cargo run --locked -- --list-maps
cargo run --locked -- --mapgen stadium_1_2 --seed 42 --spawns map
cargo run --locked -- --mapgen lab_escape_cells --spawns json
cargo run --locked -- --mapgen radio_tower --seed 42
cargo run --locked -- --mapgen dairy_farm_NW --seed 42
cargo run --locked -- --mapgen dairy_farm_NE --seed 42
```

경기장 예시에서 `&`는 여섯 번의 몬스터 배치가 겹친 (11, 12)이고 `!`는 스파이크화 한 켤레가 놓인 (16, 17)입니다.
시드를 0으로 바꾸면 같은 자리에 강인한 좀비 한 마리만 나와 `M`으로 표시됩니다.
[배치 화면](crt/src/view/preview.rs)에서는 같은 기호를 쓰는 빈 가구나 지형을 `·`로 바꿉니다.
지도 아래에는 위에서 아래로, 같은 줄에서는 왼쪽부터 각 배치의 좌표와 BN ID, 수량이 나옵니다.

JSON의 최상위 필드는 지도 ID `id`, 실제 사용한 `seed`, 구역 크기 `size`, 생성 순서대로 나열한 `spawns`입니다.
예를 들어 실험실의 `[3, 18]`에는 아래 세 항목이 함께 있습니다. 같은 좌표라도 배치를 합치지 않습니다.

```json
[
  { "count": 2, "id": "bottle_plastic", "kind": "item", "position": [3, 18] },
  { "count": 2, "id": "can_food_unsealed", "kind": "item", "position": [3, 18] },
  { "count": 1, "id": "steel_chunk", "kind": "item", "position": [3, 18] }
]
```

몬스터의 `kind`는 `monster`입니다. `position`은 구역 왼쪽 위를 `[0, 0]`으로 하는 `[x, y]` 좌표입니다.
`count`는 그 위치에 놓을 아이템 수나 몬스터 수입니다. 해당 구역에 배치가 없으면 `spawns`는 빈 배열입니다.

### 읽을 수 있는 BN 데이터

| 기준 데이터 | 수량 | 확인 범위 |
| --- | ---: | --- |
| 지형 / 가구 | 815 / 495종 | 배치 가능한 정의만 셉니다. 지형 별칭 58개와 가구 별칭 1개도 인식합니다. |
| 이름 있는 팔레트 | 207개 | 포함 순서, 지형·가구·아이템·몬스터 참조, 가중치, 매개변수와 순환 참조 |
| 기본 지역 치환 | 19개 | 지형 15개, 가구 4개의 가중치 표 |
| 지원하는 `mapgen` 레코드 | 731개 | 각 레코드의 지형·가구와 지원하는 아이템·몬스터 배치를 시드 0으로 생성 |
| 미리보기 ID | 1,307개 | 중복과 빈 구역 `null`을 뺀 24×24 구역 목록 |

[카탈로그](crt-core/src/catalog.rs)는 현재 디렉터리와 실행 파일의 상위 경로에서 `data/json`을 찾습니다.
`--data-dir 경로`를 지정하면 해당 폴더만 읽습니다. `.json`과 `.jsonc`에서 최상위 객체 또는 배열을 읽습니다.
[BN의 JSONC 규칙](../docs/en/mod/json/json_style.md)에 따라 `.jsonc`에서만 `//`와 `/* */` 주석, 후행 쉼표를 허용합니다.
이 형식으로 정의된 [야생화한 인간](../data/json/monsters/feral_humans.jsonc) 중 하나가 `mil_barracks_roof_2`의 저격수입니다.
[BN의 지형·가구 정의](../src/map/mapdata.cpp)에서 `copy-from`은 파일 순서에 관계없이 해석합니다.
[플래그 규칙](../src/utils/assign.h)에 따라 `flags`는 교체하고 `extend.flags`를 추가한 뒤 `delete.flags`를 제거합니다. 가구의 `abstract` 9개는 상속에만 사용합니다.
생존 모드에서 쓰는 `MONSTER` 세 종류는 체력, 속도, 야간 시야, 공격 주사위 수와 면수가 모두 양의 정수로 직접 지정되어야 합니다.
공격 비용 `attack_cost`가 생략된 경우 BN의 기본값 100을 사용합니다. 미리보기는 파생된 몬스터와 아이템의 ID도 인식합니다. 전투와 장비 수치의 `copy-from` 상속은 아직 지원하지 않습니다.

[지도 색인](crt-core/src/mapgen/library.rs)은 미리보기와 데이터 검사 때만 구성합니다.
[BN의 `om_terrain`](../docs/en/mod/json/map/mapgen.md)은 단일 ID, 같은 지도를 공유하는 ID 목록, 구역별 ID 행렬을 허용합니다.
여러 구역에 걸친 지도는 먼저 전체를 생성하고 요청한 구역을 잘라냅니다. 위의 두 농장 구역처럼 같은 지도를 나눠 가진 구역에는
같은 시드를 사용해야 울타리 재료가 이어집니다. 한 ID에 지원되는 변형이 여러 개라면 `weight`로 하나를 선택합니다.

[지도 생성기](crt-core/src/mapgen/mod.rs)는 `rows`, `fill_ter`, `palettes`, `parameters`, `mapping`, `terrain`, `furniture`를 읽습니다.
[팔레트](crt-core/src/mapgen/palette.rs)는 중첩할 수 있으며 결합 문자를 포함해 화면 한 칸 너비의 기호를 키로 사용합니다.
팔레트 선택과 매개변수 기본값은 지도 전체에 공유되고 각 칸의 후보는 따로 추첨합니다.
배치가 끝나면 [기본 지역 설정](../data/json/regional_map_settings.json)에 따라 `t_region_groundcover` 등을
풀이나 흙으로 [치환](crt-core/src/mapgen/region.rs)합니다. 존재하지 않는 참조나 순환 치환은 로딩 오류입니다.

### 아이템과 몬스터 배치

[배치 규칙](crt-core/src/mapgen/spawn.rs)은 [BN의 지도 생성 코드](../src/mapgen/mapgen.cpp)를 기준으로 합니다.

- `item`과 `monster`는 지도에 적힌 기호를 따라 배치합니다. 이름 있는 팔레트와 지도 자체의 `mapping`에도 쓸 수 있습니다.
  한 기호에 객체 배열을 지정하면 각 규칙을 차례로 적용합니다. 실험실의 `l` 한 칸에서 세 종류의 아이템이 나오는 이유입니다.
- `place_item`과 `place_monster`는 `x`, `y`로 위치를 지정합니다. 여러 구역에 걸친 지도에서는 전체 좌표로 생성한 뒤
  요청한 구역 안의 배치만 남기고 구역의 시작 좌표를 뺍니다. 예를 들어 `urban_13_6`의 TV는 전체 좌표 `[24, 19]`에서 구역 좌표 `[0, 19]`가 됩니다.
  좌표 범위 하나가 24칸 경계를 가로지르는 입력은 거부합니다.
- 아이템 생성률과 몬스터 밀도는 1.0입니다. `chance`는 퍼센트이고 기본값은 100입니다.
  `repeat`는 반복 횟수, `amount`는 아이템 수, `pack_size`는 몬스터 수입니다. 두 값으로 된 범위는 양 끝을 포함합니다.
  좌표형 아이템은 BN에서 위치와 아이템이 각각 `repeat`를 읽으므로 두 번 뽑은 값 중 큰 쪽을 적용합니다.
  기호형 아이템과 좌표형 몬스터는 최소 한 번, 기호형 몬스터는 한 번만 시도합니다.
- 몬스터는 직접 지정한 ID, 가중치가 있는 후보 목록 또는 `group`에서 선택합니다.
  [몬스터 그룹](crt-core/src/mapgen/groups.rs)은 BN 기본 시작 시점인 봄 08시와 진화 속도 계수 2.0을 기준으로 시간과 계절 조건을 검사합니다.
  단수형 `group`은 그룹에서 종류를 뽑고 지도 규칙의 `pack_size`를 사용합니다. 시간 경과에 따른 진화와 그룹 교체, 하위 그룹 복수 추첨은 지원하지 않습니다.
- 지형·가구와 배치에는 별도의 난수열을 사용합니다. 배치 규칙을 추가해도 같은 시드에서 지형·가구의 추첨 결과가 바뀌지 않습니다.
  정의되지 않은 ID는 당첨 확률이 0이어도 오류입니다. CRT는 레코드당 배치 시도와 팔레트 확장에 각각 65,535개의 상한을 둡니다.
- `items`, `monsters`, `place_items`, `place_monsters`, `place_loot`, `nested`, 회전 등 미지원 필드가 지도 객체의 최상위에 있으면 색인에서 제외합니다.
  팔레트나 `mapping` 안에서는 지원하는 규칙만 읽습니다. 예를 들어 실험실의 침대에 지정된 복수형 `items`는 미리보기에 나오지 않습니다.
  아이템을 용기에 담거나 바닥의 물건을 합치는 처리, 몬스터가 실제로 출현할 빈칸을 찾는 처리도 포함하지 않습니다.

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

황혼 계곡은 CRT 전용 단일 층 월드입니다. 미리본 BN 구역을 임무로 플레이하는 기능은 아직 없습니다.
생존 모드의 턴 처리, 추적과 공격은 CRT 전용 규칙입니다. BN의 명중·회피, 부위별 방어구 판정, 물기와 붙잡기 등 특수 공격은 아직 지원하지 않습니다.
BN 전체 월드 생성, 층간 이동, 차량, 광원과 지도 기억, Lua, 모드와 BN 저장 파일은 이후 이식 범위입니다.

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
  [좀비 데이터 테스트](crt-core/tests/monsters.rs)는 원본 수치와 잘못된 입력 처리를 확인합니다.
- [아이템 테스트](crt-core/tests/items.rs)는 습득과 소모, 치료와 피격 순서를 확인합니다.
  [장비 테스트](crt-core/tests/gear.rs)는 착용과 해제, 타격과 피해 경감, 적의 공격 비용과 잔여 점수를 확인합니다.
  [저장과 재개 테스트](crt/tests/checkpoint.rs)는 별도 프로세스에서 재개한 결과를 중단 없이 진행한 결과와 대조하고 손상된 파일을 보호하는지 확인합니다.
- [`valley_seed_sweep`과 `survival_seed_sweep`](crt/src/tests.rs)은 평화 모드와 생존 모드에서 각각 시드 0부터 1023까지 1,024개의 완주 입력을 재생합니다.
  생존 모드에서는 각 시드의 경로 중간에 저장 데이터를 만들고 다시 읽어 장비 상태와 좀비의 종류·추적 상태·행동 점수, 완주 결과를 연속 플레이와 비교합니다.
  [`mapgen_id_sweep`](crt-core/tests/library.rs)은 시드 42로 모든 미리보기 ID의 크기, 지역 치환 결과와 배치의 좌표·ID·수량을 확인합니다.
  이 시드에서 아이템 배치는 21개 구역의 57건, 몬스터 배치는 108개 구역의 355건입니다. 한 번에 여러 개를 놓아도 배치 한 건으로 셉니다.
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

[Rust 비교 프로그램](crt-core/examples/compare_bn.rs)은 기준 커밋에서 총 8,558건을 대조합니다.
지형 815종과 가구 495종의 비용·기호·문 전환·플래그, 49×49 영역의 선분 2,401개, 이동 196가지,
지도 8개 구역의 4,608칸, 좀비 세 종류의 수치 18개, 아이템 수치 6개와 고정 배치 19건이 대상입니다. 각 칸의 지형과 가구 ID를 모두 확인하며, 차이가 있으면 첫 불일치를 출력하고 실패합니다.
좀비 비교 범위는 `hp`, `speed`, `vision_night`, `melee_dice`, `melee_dice_sides`, `attack_cost`입니다.
아이템은 중형 배터리의 `capacity`, 붕대의 `charges`, 치료 행동의 `bandages_power`와 `move_cost`,
방망이의 `bashing`과 가죽 재킷의 `material_thickness`를 대조합니다.
이 검사는 BN이 읽은 수치를 확인합니다. 실제 전투와 치료 결과에는 CRT의 규칙을 적용합니다.
지도 표본에는 큰 지도의 일부인 `urban_20_2`와 `lumbermill_1_1_roof`도 포함됩니다.

고정 배치는 `state_park_0_1`의 아이템 5건과 `debug_ramps`, `mil_barracks_roof_2`, `fungal_tower`,
`lab_escape_cells`, `aircraft_carrier_2a_3`의 몬스터 14건입니다. BN과 CRT가 칸을 순회하는 순서가 달라
종류별로 좌표·ID·수량을 정렬해 대조합니다. 중복 횟수까지 확인합니다. 두 엔진의 난수열이 달라 무작위 배치는 이 비교에서 제외합니다.

원본 엔진과 기준 데이터가 그대로라면 기존 파일로 다시 비교할 수 있습니다.

```sh
cargo run --locked -p crt-core --example compare_bn -- test_user_dir_crt/crt-reference.json
```

## 다음 이식 단위

1. 복수형 아이템·몬스터 그룹 배치와 전리품 생성 규칙을 이식하고, 한 칸에 놓인 여러 아이템을 월드에서 다룰 수 있도록 확장합니다.
2. 한 종류씩 지원하는 현재 장비 칸을 확장해 여러 무기와 방어구 중에서 골라 장착할 수 있게 합니다.
3. 무기별 공격 범위와 행동 비용, 방어구 부위에 따른 피해 판정을 검증합니다.

원본을 갱신할 때는 `git fetch upstream` 후 기준 커밋과 새 `upstream/main` 사이의
`src/map`, `src/mapgen`, `src/regional_settings.cpp`, `src/math`, `data/json` 변경을 확인합니다.
카탈로그 수나 재생 결과가 달라지면 관련 BN 정의와 규칙을 검토한 뒤 테스트와 문서를 함께 갱신합니다.
