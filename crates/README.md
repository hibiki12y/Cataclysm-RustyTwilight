# Rust 이식 현황

[플레이 방법](../README.ko.md) · [English quick start](../README.md) · [원본 라이선스](../LICENSE.txt)

기준은 [Cataclysm: Bright Nights의 `97f2756c01`](https://github.com/cataclysmbn/Cataclysm-BN/commit/97f2756c013934d2ba88c40d64114ca5dfbc09e9)입니다.
원본 C++ 소스와 게임 데이터는 기존 위치에 있습니다. Cargo는 Rust 코드만 빌드하며,
실행할 때 [data/json](../data/json)의 지형과 가구 정의를 읽습니다.

## 구조

| Rust 모듈 | 비교할 BN 코드 | 현재 지원 범위 |
| --- | --- | --- |
| [catalog](crt-core/src/catalog.rs) | [mapdata.cpp](../src/map/mapdata.cpp), [assign.h](../src/utils/assign.h) | 지형·가구 등록, 상속, 플래그 편집, 문 상태 참조 검증 |
| [geometry](crt-core/src/geometry.rs) | [line.cpp](../src/math/line.cpp) | 2차원 좌표, 8방향 인접 칸, 초기 기울기가 0인 `line_to` |
| [map](crt-core/src/map.rs) | [map.cpp](../src/map/map.cpp), [mapgen 형식](../docs/en/mod/json/map/mapgen.md) | 고정 지도, 보행 비용, 문 여닫기, 시야, 벽 연결 |
| [world](crt-core/src/world.rs) | [calendar.h](../src/calendar.h), [game.cpp](../src/game.cpp) | 플레이어 한 명의 행동과 누적 이동 점수 |
| [crt](crt/src/main.rs) | [황혼 중계소](crt/data/relay.json) | 새 임무, 한국어·영어 터미널 화면, 키 입력과 재생 |

`crt-core`는 터미널을 사용하지 않습니다. `Catalog`를 한 번 읽고, 각 `Map`이 정의를 빌려 씁니다.
문을 열면 해당 칸이 가리키는 정의만 바뀝니다. `World::apply`는 입력에 따른 결과를 반환하며
실제 경과 시간이나 난수를 사용하지 않습니다. 배터리와 송신 성공 조건은 클라이언트의 [임무 코드](crt/src/mission.rs)에 있습니다.

## 데이터와 동작

- 기본 검색 경로는 현재 디렉터리와 실행 파일의 상위 경로에 있는 `data/json`입니다.
  `--data-dir`를 지정하면 해당 폴더만 읽습니다. 일반 `.json` 파일의 최상위 객체 또는 배열을 처리합니다.
- 기준 커밋의 배치 가능한 지형은 815종, 가구는 495종입니다. 가구 `abstract` 9개는 상속에만 사용합니다.
  `copy-from`은 같은 종류 안에서 파일 순서와 무관하게 해석합니다. `flags`는 교체하고
  `extend.flags`를 추가한 뒤 `delete.flags`를 제거합니다. 중복 ID, 순환 상속, 잘못된 참조는 오류입니다.
- 지도는 BN `mapgen` 객체의 `rows`, `fill_ter`, `terrain`, `furniture`를 지원합니다.
  팔레트는 문자 하나에 ID 하나를 연결합니다. 좌표는 왼쪽 위가 `[0, 0]`이며 오른쪽과 아래로 증가합니다.
  [통합 테스트](crt-core/tests/checkout.rs)는 BN의 실제 24×24 지도 `mil_barracks_roof`도 읽습니다.
- 지형 비용이 0이거나 가구 비용이 음수이면 통과할 수 없습니다. 나머지는 두 비용을 합칩니다.
  한 칸 이동할 때 출발지와 도착지의 비용 합에 직선은 50, 대각선은 71을 곱한 뒤 2로 나누고 나머지를 버립니다.
  `Distance::Square`를 쓰면 대각선에도 50을 곱합니다. 100점이 게임 시간 1초입니다.
- 열린 문을 통과할 수 있어도 그 너머가 보인다는 보장은 없습니다. 두 레이어의 `TRANSPARENT`를
  따로 확인합니다. 불투명한 칸 자체는 보입니다. 이 임무에서는 평면도 전체를 알고 있는 상태로 시작하며,
  현재 시야 밖은 색상 모드에서 어둡게 표시합니다. `NO_COLOR=1`로 색상을 끌 수 있습니다.

현재 범위는 단일 층의 일반 보행과 문 전환입니다. 캐릭터 보정, 차량, 필드 효과, 안쪽에서만 여는 문,
광원과 지도 기억, 확률형 팔레트, JSONC, Lua, 모드 덮어쓰기와 BN 저장 파일은 아직 처리하지 않습니다.

## 검증

저장소 루트에서 실행합니다. 소스 변경 시 `cargo fmt --all`로 먼저 정리합니다.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -- --check-data
cargo run --quiet --locked -- --replay "dd wwwww wwwww dddddd dddddd dddddd"
```

마지막 명령은 임무를 완료하고 아래 결과를 출력합니다. 새 게임은 3,800점에서 시작합니다.

```json
{"elapsed_moves":3300,"phase":"transmitted","player":[20,2],"remaining_moves":500}
```

### 원본 엔진과 대조하기

[BN C++ 빌드 환경](../docs/en/dev/building/cmake.md)과 [just](https://just.systems/)를 갖춘 경우 다음 명령으로 두 엔진의 결과를 비교합니다.

```sh
just crt-compare
```

[Catch2 테스트](../tests/rusty_twilight_reference_test.cpp)가 기본 게임 데이터를 불러와
`test_user_dir_crt/crt-reference.json`에 기준값을 씁니다. 이 테스트 전용 폴더는 매번 새로 만들어집니다.
[Rust 비교 프로그램](crt-core/examples/compare_bn.rs)은 각 ID의 비용, 기호, 문 상태 전환 대상, 플래그를 확인하고,
49×49 영역의 선분 2,401개와 일반·대각선 이동 196가지의 결과를 대조합니다.
서로 다른 점이 있으면 첫 차이를 표시하고 실패 코드로 종료합니다.

원본과 기준 데이터가 그대로이고 Rust 코드만 바꿨다면 기존 파일로 다시 비교할 수 있습니다.

```sh
cargo run --locked -p crt-core --example compare_bn -- test_user_dir_crt/crt-reference.json
```

## 다음 이식 단위

1. 정적 지도에서 시작해 이름 있는 팔레트와 가중치 선택을 추가합니다. 시드가 같은 지도를 두 번 생성해 결과를 비교합니다.
2. 현재의 단일 플레이어 행동 처리를 여러 행위자의 속도와 잔여 이동 점수를 반영하는 턴 처리로 확장합니다.
3. 임무 전용 배터리를 일반 아이템 인스턴스로 옮기고, 인벤토리와 저장 후 재개를 같은 입력 기록으로 검증합니다.

원본을 갱신할 때는 먼저 `git fetch upstream` 후 기준 커밋과 새 `upstream/main` 사이의
`src/map`, `src/math`, `data/json` 변경을 확인합니다. 카탈로그 수나 재생 결과가 달라지면
관련 BN 정의와 규칙을 검토하고 테스트의 기대값과 이 문서의 기준을 함께 갱신합니다.
