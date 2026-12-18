# Rust 이식 현황

[한국어 실행 안내](../README.ko.md) · [English quick start](../README.md) · [황혼 계곡 플레이 화면](docs/valley.ko.webp) · [라이선스](../LICENSE.txt)

CRT 0.2의 기준은 [Cataclysm: Bright Nights의 `97f2756c01`](https://github.com/cataclysmbn/Cataclysm-BN/commit/97f2756c013934d2ba88c40d64114ca5dfbc09e9)입니다.
원본 C++ 엔진은 동작을 비교할 수 있도록 기존 위치에 두었습니다. Cargo는 Rust 코드만 빌드합니다.
두 임무 모두 실행할 때 이 저장소의 [BN 데이터](../data/json)를 읽습니다.

## 황혼 계곡 생성과 재생

저장소 루트에서 실행합니다. 시드 42의 시작점은 E4 대피소 `[101, 77]`입니다.
B4 창고 `[42, 77]`에서 배터리를 얻고 E2 중계탑 `[114, 29]`에 도착해야 합니다.

```sh
cargo run --locked -- --seed 42 --overmap
keys=$(cargo run --quiet --locked -- --seed 42 --route)
cargo run --quiet --locked -- --seed 42 --replay "$keys"
```

`--route`는 표준 출력에 방향 키를, 표준 오류에 시드를 기록합니다. 같은 시드로 키 입력을 재생하면
271초 중 193.06초를 쓰고 77.94초를 남깁니다. JSON의 시간 단위는 이동 점수이며 100점이 게임 시간 1초입니다.

```json
{"battery":[42,77],"elapsed_moves":19306,"phase":"transmitted","player":[114,29],"relay":[114,29],"remaining_moves":7794,"seed":42,"world_size":[120,120]}
```

1. [지역 지도](crt-core/src/overmap/mod.rs)는 5×5 구역에 강, 다리 두 곳, 대피소, 창고, 중계탑과 오두막 세 채를 배치하고 도로를 잇습니다.
2. [구역 생성기](crt-core/src/overmap/terrain.rs)는 시드와 구역 좌표로 각 24×24 구역을 채웁니다.
   [지형과 건물 배치](crt-core/data/valley.json)는 BN 지형·가구와 팔레트를 사용합니다.
   구역 경계를 건너도 같은 120×120 지도에서 이동을 계속합니다.
3. [A* 경로 탐색](crt-core/src/map/route.rs)은 지형과 가구의 이동 비용, 닫힌 문을 여는 비용을 반영합니다.
   [임무 생성기](crt/src/mission.rs)는 월드 사본에서 경로를 따라 이동합니다. 첫 구간에서 연 문은 다음 구간에서도 열린 채로 남습니다.
   완주 시간에 40%를 더하고 초 단위로 올림해 제한 시간을 정합니다. 마지막 순간의 송신도 성공입니다.
4. [대화형 입력과 리플레이](crt/src/controls.rs)는 같은 키 처리 코드를 사용합니다.
   `M`으로 지역 지도를 보거나 `G`로 다음 목표까지의 경로를 확인해도 게임 시간은 흐르지 않습니다.
   `R`은 문과 시간을 포함한 시작 상태를 복원합니다.

[SplitMix64](crt-core/src/random.rs)를 사용하므로 같은 CRT 빌드와 데이터에서 시드로 지도를 재현할 수 있습니다. 시드는 부호 없는 64비트 정수입니다.
`--seed random`으로 시작했다면 화면의 시드 번호를 기록하세요. BN의 난수열이나 다른 CRT 버전과의 시드 호환은 보장하지 않습니다.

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
BN 전체 월드 생성, 층간 이동, 차량, 아이템·몬스터 배치, 전투, 광원과 지도 기억, JSONC, Lua, 모드 덮어쓰기와 BN 저장 파일은 아직 지원하지 않습니다.

## 검증

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test --locked --release --workspace -- --ignored
```

- [도로 연결 검사](crt-core/tests/overmap.rs)는 시드 257개에서 모든 건물과 다리를 방문할 수 있는지 확인합니다.
  [통합 테스트](crt-core/tests/checkout.rs)는 시드 42의 25개 구역을 역순으로 생성해 한 번에 만든 지도의 14,400칸과 대조합니다.
- 마지막 명령은 기본 테스트에서 건너뛴 두 검사를 실행합니다. [`valley_seed_sweep`](crt/src/tests.rs)은 시드 0~1023의
  완주 입력을 재생하고 [`mapgen_id_sweep`](crt-core/tests/library.rs)은 시드 42로 모든 미리보기 ID의 크기와 지역 치환 결과를 확인합니다.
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

[Rust 비교 프로그램](crt-core/examples/compare_bn.rs)은 기준 커밋에서 총 8,515건을 대조합니다.
지형 815종과 가구 495종의 비용·기호·문 전환·플래그, 49×49 영역의 선분 2,401개, 이동 196가지,
지도 8개 구역의 4,608칸이 대상입니다. 각 칸의 지형과 가구 ID를 모두 확인하며, 차이가 있으면 첫 불일치를 출력하고 실패합니다.
지도 표본에는 큰 지도의 일부인 `urban_20_2`와 `lumbermill_1_1_roof`도 포함됩니다.

원본 엔진과 기준 데이터가 그대로라면 기존 파일로 다시 비교할 수 있습니다.

```sh
cargo run --locked -p crt-core --example compare_bn -- test_user_dir_crt/crt-reference.json
```

## 다음 이식 단위

1. 여러 행위자의 속도와 잔여 이동 점수를 반영하는 턴 처리를 구현합니다.
2. 좀비가 플레이어를 발견하고 추적하는 행동을 추가하고 같은 입력으로 추적 경로를 검증합니다.
3. 임무 전용 배터리를 일반 아이템으로 옮기고 인벤토리와 저장 후 재개를 검증합니다.

원본을 갱신할 때는 `git fetch upstream` 후 기준 커밋과 새 `upstream/main` 사이의
`src/map`, `src/mapgen`, `src/regional_settings.cpp`, `src/math`, `data/json` 변경을 확인합니다.
카탈로그 수나 재생 결과가 달라지면 관련 BN 정의와 규칙을 검토한 뒤 테스트와 문서를 함께 갱신합니다.
