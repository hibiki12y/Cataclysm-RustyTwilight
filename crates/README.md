# Rust 이식 현황

[한국어 실행 안내](../README.ko.md) · [English quick start](../README.md) · [이식 계획](../todo.md) · [v0.5 장비와 전투](docs/gear.ko.webp) · [v0.4 저장과 재개](docs/inventory.ko.webp) · [v0.3 생존 모드](docs/survival.ko.webp) · [v0.2 평화 모드](docs/valley.ko.webp) · [라이선스](../LICENSE.txt)

CRT 0.210.0의 기준은 [Cataclysm: Bright Nights의 `97f2756c01`](https://github.com/cataclysmbn/Cataclysm-BN/commit/97f2756c013934d2ba88c40d64114ca5dfbc09e9)입니다.
워크스페이스는 `crt-core`(결정적 시뮬레이션), `crt-kernel`(의존성·게임 규칙 0의 SoA 연산 커널), `crt`(터미널·SDL·웹 클라이언트) 세 크레이트로 구성됩니다.
원본 C++ 엔진은 [보관 커밋](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69)에서 확인할 수 있습니다. [호환성 검사](../tests/data/bn/README.md)는 원본 실행 결과를 사용합니다. 기본 빌드는 `#![forbid(unsafe_code)]` 순수 안전 Rust만 필요하며, 선택 기능은 SDL2(`graphics`), Lua 5.4(`lua`), SQLite(`bn-sqlite`) 또는 SIMD 커널(`asm-kernels`)을 사용합니다.
임무와 구역 탐험은 실행할 때 이 저장소의 [BN 데이터](../data/json)를 읽습니다.

## 타일 창에서 플레이하기

![대피소와 생존자, 행동 버튼이 보이는 타일 창](docs/tiles.ko.png)

Debian이나 Ubuntu라면 아래 명령으로 SDL2 개발 패키지를 설치하고 저장소 최상위에서 실행하세요.
저장소의 `gfx/`, `data/font/unifont.ttf`와 `data/sound/Basic/`를 사용합니다.

```sh
sudo apt-get install libsdl2-dev libsdl2-image-dev libsdl2-ttf-dev libsdl2-mixer-dev
cargo run --release --locked --features graphics -- --graphics --lang ko
```

제목 화면에서 **N**을 누르거나 새 게임을 클릭하세요. 시드, 시나리오, 직업, 성별과 시작 위치를 고릅니다.
시작 장비를 보고 기술을 골라 훈련하세요. 처음 구입하면 2레벨이 됩니다.
**L** 또는 **F3**을 누른 뒤 슬롯을 고르고 **Enter**를 누르면 이어서 플레이합니다.
게임 중 **P**로 현재 슬롯에 저장하고 **Q**로 종료합니다. `--save`를 지정하면 정상 종료할 때도 선택한 슬롯에 저장합니다.

제목 화면을 건너뛰려면 `--campaign`으로 새 게임을 시작하거나 `--load my-slot.json`으로 재개하세요.
Lua 모드가 필요한 저장 파일은 명령줄에서 허용할 모드를 함께 지정하세요.

이웃 칸을 클릭하면 한 걸음 이동합니다. 자기 칸을 누르거나 **.** 또는 **5**를 누르면 한 턴 기다립니다. 지도에서 **Enter**를 눌러도 더는 턴이 지나지 않습니다. 마우스 휠로 확대·축소하고 **Home**으로 화면을 가운데 맞춥니다.
현재 구역에서 가 본 곳이나 보이는 먼 칸을 클릭하면 경로가 나타납니다. 한 번 더 클릭하거나 **Enter**로 출발하고 우클릭으로 중단합니다.
위험한 칸이나 적 앞, 시야가 닿지 않는 곳에서 멈춥니다. 저장 파일에는 실제로 수행한 행동만 남습니다.

옆의 주민이나 차량을 클릭하면 상호작용합니다. 물건이 쌓인 칸을 우클릭하면 물건을 고를 수 있습니다.
**F4**로 다음 행동 목록을 확인하세요. 운전 중에는 운전석 위아래를 눌러 속도를, 좌우를 눌러 방향을 바꾸고 운전석을 눌러 제동합니다.
터미널에서는 **F1**로 행동 목록을 열고 방향 키로 고릅니다. **Enter**로 확정하거나 **Esc**로 취소하세요.
지도에서 **Esc**를 누르면 메인 메뉴가 열립니다. 저장하거나 저장하고 종료할 수 있으며, 게임 시간은 흐르지 않습니다. 다시 **Esc**를 누르면 닫힙니다.

**R**이나 행동 목록 끝의 **다시 시작**을 고르면 마지막으로 저장한 뒤의 진행이 사라진다고 알리고 확인을 묻습니다. **Y**를 누르거나 버튼을 클릭해야 다시 시작합니다.
**N**, **Esc**, 다시 누른 **R**을 포함한 다른 키와 버튼 밖 클릭은 취소만 하고 게임에 영향을 주지 않습니다. 질문에는 게임 시간이 들지 않습니다.

- 타일 창에서 **F1**로 이동 키 4개, 행동 키 8개, 타일셋(SDL 기본 `UltimateCataclysm`), 애니메이션, 효과음과 음악, 음량을 설정합니다.
- **F2**로 한국어와 영어를 전환하며, `--lang ID`로 Bright Nights 13개 언어를 모두 지원합니다. 물품·몬스터·특성·생체 장치·주문·효과·함정·지형/가구·차량·세력과 NPC 대사는 로컬 `lang/` 및 모드 `lang/`의 `.po`/`.mo` 파일에서 오프라인으로 번역합니다. 언어를 바꿔도 시뮬레이션 결과, 저장 파일과 입력 기록은 바이트 단위로 동일합니다.
- **F3**으로 슬롯을 열어 **1–4**로 선택한 뒤 **P**로 저장하거나 **L**로 불러옵니다. 확인 창이 뜨면 Enter를 누릅니다.
- 평소 **P**를 누르면 현재 슬롯에 저장합니다. 나머지 슬롯은 기본 경로에 `.slot2`, `.slot3`, `.slot4`를 붙입니다. 터미널, 그래픽 창, 웹 클라이언트에서 같은 저장 파일을 사용할 수 있습니다.

[렌더러](crt/src/graphics/draw.rs)는 `HitButton_iso`를 포함한 타일셋 9종과 확대 배율 7개를 지원합니다.
[음향](crt/src/graphics/audio.rs)은 메뉴·오류 효과음과 자체 생성한 스테레오 음악을 출력합니다. 장치를 열 수 없으면 음향 없이 계속 실행합니다.
그래픽 설정은 플랫폼의 SDL 사용자 설정 경로에 있는 `CataclysmRT/RustyTwilight/graphics.json`에 기록합니다. 월드 규칙과 별개입니다.

## 웹 브라우저에서 플레이하기

![웹 캐릭터 생성의 시나리오와 시작 위치 선택](docs/web-creation.ko.png)

[웹 서버](crt/src/web/mod.rs)는 외부 웹 프레임워크 없이 Rust 표준 라이브러리만으로 HTTP/1.1([`http.rs`](crt/src/web/http.rs))과 RFC 6455 WebSocket([`ws.rs`](crt/src/web/ws.rs)), 증분 장면 델타([`delta.rs`](crt/src/web/delta.rs))를 제공합니다. 정적 브라우저 자산은 [`crates/crt/web/`](crt/web/index.html)에 있습니다.

```sh
cargo run --release --locked -- --web --lang ko --save twilight.json
cargo run --release --locked -- --web --load twilight.json --save twilight.json --lang ko
```

새 게임에서 **U**를 누르면 [캐릭터 생성 화면](crt/web/creation.js)이 열립니다. 포인트, 시나리오, 직업, 능력치, 특성, 바이오닉, 기술, 개요의 여덟 단계를 진행합니다. 시나리오나 직업이 바이오닉을 금지하면 일곱 단계로 줄어듭니다. 시나리오를 바꾸면 직업과 나이, 포인트 배분을 초기화합니다. 시작 위치는 직접 고르거나 무작위로 뽑습니다. 개요에서 이름과 키(145~200 cm), 나이, 성별, 시드 등을 지정할 수 있습니다. **P**는 브라우저에 저장한 프리셋을 불러옵니다. `--load`나 명시적 시작 모드를 주면 해당 게임으로 바로 들어갑니다.

새 게임은 [세계 지도](crt-core/src/overmap/geography.rs)를 180×180칸 단위로 만들고, [시작 위치](crt-core/src/overmap/geography/select.rs)의 지형 조건을 만족하는 곳을 찾습니다. 각 칸은 24×24칸의 지역 지도로 펼쳐집니다. 대피소에서 시작하면 대피소 세 종류 중 하나와 그 지하실, 지붕을 같은 좌표에서 찾을 수 있습니다. 주변 5×5칸을 한 번에 펼치며, 가장자리를 넘어 걸으면 다음 칸으로 이어집니다.

[웹 지도](crt/src/view/scene/window.rs)는 120×120칸인 활성 구역의 네 방향에 60칸씩 더 표시합니다. [경계 시야](crt-core/src/world/senses/edges.rs)는 벽, 커튼, 조명과 시야 거리를 반영합니다. 아직 방문하지 않은 구역은 [보았던 지형과 가구](crt-core/src/world/senses/scouted.rs)만 기억합니다. 살펴보는 것만으로는 이웃 구역에 적이나 물품을 배치하지 않습니다. 이미 방문한 구역에서는 보이는 생물, 불, 연기와 발견한 함정도 경계 너머에 표시됩니다. **x** 또는 **;**로 둘러보기를 열고 경계 너머를 선택하면 **Enter**로 그 칸의 정보를 읽을 수 있습니다. 보이는 목적지를 클릭하면 경로를 확인하고 다시 클릭하거나 **Enter**로 이동할 수 있습니다. **Esc**는 이동을 취소합니다. 직업이나 시나리오에서 받은 차량은 지하에서 시작해도 지상에 주차됩니다.

새 시나리오의 [기본 단축키](crt/web/protocol.js)는 대소문자를 구분합니다. **Enter**로 행동 메뉴, **?**로 현재 화면의 단축키 검색, **Esc**로 주 메뉴를 엽니다. **m**은 세계 지도, **M**은 임무, **C**는 대화입니다. **i**에서 물건을 고르고 **Enter**로 상세 메뉴를 엽니다. **Y**는 구역 관리, **O**는 구역 작업입니다. **P**는 메시지 기록을 엽니다. **S**로 저장 후 종료하거나 **Esc** 메뉴에서 **q**로 나갈 때는 확인이 필요합니다. 플레이 화면에서 **?**로 행동을 선택하고 새 키를 지정하면 이 브라우저에 저장됩니다. 방향과 메뉴 조작은 고정입니다. 이전 캠페인 저장은 원래 지도와 조작을 유지합니다.

[세계 지도](crt/src/controls/campaign.rs)에서 **z**와 **Z**는 31×15, 63×29, 95×45칸으로 표시 범위를 바꿉니다. **0**으로 현재 위치로 돌아가고 **.**으로 지상과 현재 층을 전환합니다. **N**으로 메모를 작성하거나 수정하고 **L**로 메모를 찾아 해당 층과 위치로 이동합니다. **D**는 삭제, **G**는 표시 전환입니다. 관전자에게는 메모를 보내지 않습니다.

[소지품](crt/src/view/items/browser.rs)은 **Tab**으로 물품과 분류 단위의 이동을 전환합니다. **w**로 들기, **W**로 착용, `*`로 즐겨찾기를 실행합니다. **/**로 검색할 때 `c:전자제품`과 `c:electronics`는 같은 분류를 찾습니다. [제작](crt/src/view/crafting/browser.rs)은 **&**, [건설](crt/src/view/homestead/browser.rs)은 `*`로 열고 **Tab**으로 분류를 바꿉니다. 재료와 조건을 확인하고 작업을 확정하세요. **@**에서는 기술 훈련을 중지하거나 재개할 수 있습니다. `)`는 업적과 점수, 처치 기록을 보여 줍니다.

**R**은 시나리오와 캐릭터를 무작위로 뽑고 시작 전에 수정할 수 있게 합니다. **D**는 기본 피난민 시나리오에서, **O**는 무작위 시나리오에서 무작위 생존자로 시작합니다.

**D**와 **O**는 공개 게스트 로비에서 로그인 없이 바로 시작합니다. 단독 플레이에서는 기존 저장을 덮어쓸 때만 확인을 요청합니다. 계정 로비에서 로그인하지 않은 상태라면 로그인하거나 가입한 뒤 **개요**에서 **게임 시작**을 누르세요.

`--lobby 127.0.0.1:8080 --lobby-dir crt-lobby --lang ko`는 같은 생성 화면에 계정별 저장과 관전을 추가합니다. [생성 요청 처리](crt/src/web/creation.rs)는 서버의 BN 데이터에서 허용 직업, 시작 지점, 특성, 바이오닉, 기술, 포인트와 장비를 다시 계산합니다. 시작 바이오닉은 CRT가 설치할 수 있는 장치만 제공합니다. 직업과 시나리오가 지급하는 장치는 무료이며, 추가로 선택한 장치는 특성과 포인트 한도를 공유합니다. 프리셋에는 세계 시드가 들어가지 않습니다. 실제 계정 저장은 생존자마다 고유 디렉터리를 사용합니다.

[게스트 전용 로비](../docker/guests/README.md)는 `--lobby --lobby-guests`로 실행합니다. 가입 없이 세션마다 캐릭터 4명을 임시 저장합니다. 같은 브라우저에서 **L**을 누르면 캐릭터별로 이어갈 수 있습니다. 기본 만료 시간은 플레이어 연결 종료 후 30분입니다. 서버가 재시작되거나 **임시 저장 삭제**를 누르면 해당 세션의 저장이 모두 사라집니다. 브라우저에 저장한 프리셋은 별도로 관리합니다.

기본 BN 자료로는 시나리오 40개, 허용 직업 272개, 시작 위치 88곳을 제공합니다. [무술 선택](crt-core/src/character/styles.rs)은 직업이 가르치는 유파를 먼저 배정하고, 남은 특성별로 서로 다른 유파를 선택할 수 있게 합니다. 개요에서 장비, 동료, 시작일, 임무를 확인하세요. [직업 특전과 중독](crt-core/src/world/start_site/profession.rs)은 게임 시작 시 적용합니다. 감염과 추격처럼 시나리오가 부여한 임무가 있어도 직업의 방문 임무를 함께 진행할 수 있습니다. 생존자 이름을 클릭하면 부위별 상처, 감염, 중독 강도와 남은 시간 등을 확인할 수 있습니다.

기본 배분은 능력치 6점, 특성 0점, 기술 2점입니다. 능력치 잔액은 특성과 기술에도 쓸 수 있고, 특성 잔액은 기술에 쓸 수 있습니다. 화면 위에는 각 항목에 지금 쓸 수 있는 최대치가 표시됩니다. 기본 설정에서 장점과 단점의 한도는 각각 12점입니다. 시나리오와 직업에 고정된 특성은 무료이고 한도에는 포함됩니다. 직업이 지급하는 바이오닉은 한도에 포함되지 않습니다.

기본 자료에서 직접 선택할 수 있는 장치는 72종이고 직업 29개가 지급하는 장치는 중복을 제외하면 86종입니다. 직업이 손에 들도록 지정한 장비만 처음부터 듭니다. 수납하지 못한 물건은 실제 시작 층의 발밑이나 인접한 칸에 놓입니다.

모드의 [캐릭터 생성 설정](crt-core/src/character/select.rs)이 바뀌면 허용되는 선택지도 달라집니다. `CHARACTER_POINT_POOLS`는 배분 방식을, `INITIAL_STAT_POINTS`, `INITIAL_TRAIT_POINTS`, `INITIAL_SKILL_POINTS`는 각 항목의 시작 점수를, `MAX_TRAIT_POINTS`는 장단점 한도를 정합니다. `ENFORCE_PROFESSION_AGE_RANGE`를 끄면 직업에 관계없이 16~55세로 설정할 수 있습니다. 호환되지 않는 프리셋은 목록에서 숨기고 브라우저에 보관합니다.

`CITY_SIZE=0`이면 도시를 요구하는 시나리오가 목록에서 빠집니다. 피난민을 선택할 수 없으면 **D**는 첫 번째 허용 시나리오를 사용합니다. `CITY_SIZE`와 `CITY_SPACING`은 새 세계의 도시 크기와 간격에도 적용합니다. `STATIC_NPC`와 `STARTING_NPC`는 시작 지점에 추가 생존자가 나타나는지를 결정합니다. 직업에 딸린 동료는 별도로 배치합니다.

일반 시작에서는 5칸 이내의 적과 40칸 이내에서 이동 경로가 직선으로 열린 적을 정리합니다. 시나리오에 포위 집단이 있거나 `BLACK_ROAD`가 켜져 있으면 적이 가까이 나타날 수 있습니다.

로비의 모든 방은 기동 시 설정한 `--mods`를 사용합니다. `--features lua`로 빌드하면 `--lua-mods`로 승인한 스크립트가 방별로 격리됩니다. 저장을 다시 열려면 같은 모드와 스크립트를 지정하세요. Docker 로비는 `CRT_MODS`와 `CRT_LUA_MODS`를 사용합니다. Docker로 실행한 단독 웹 서버와 사설 게이트웨이는 기본 `CRT_MODE=new`에서 재시작해도 시작 메뉴를 엽니다. **새 게임**에서 캐릭터를 만들거나 **L 이어하기**로 최근 저장을 엽니다. 사설 월드에서는 소유자만 캐릭터를 만들 수 있으며 관전자는 게임이 시작되면 합류합니다.

첫 저장을 지정했다면 서버가 기록을 마친 뒤에 게임 화면으로 넘어갑니다. 로비는 캐릭터별 자동 저장을 만듭니다. 단독 웹은 `--autosave`가 있으면 그 파일에, `--save`만 있으면 수동 슬롯에 기록합니다. 두 옵션을 모두 생략하면 캐릭터를 만들 때 파일을 쓰지 않습니다. 경로나 권한 문제로 저장에 실패하면 개요에서 다시 시도할 수 있습니다.

직접 `--web`을 같은 저장 경로로 다시 실행하면 **L**로 최신 저장을 이어갑니다. 모드를 사용했다면 같은 `--mods`와 필요한 `--lua-mods`를 지정하세요. 새 캐릭터로 기존 저장을 교체하면 개요에서 확인을 묻습니다. 로비 플레이어 링크는 한 캐릭터의 저장에만 연결됩니다. 이전 링크가 만료되면 로비에서 원하는 생존자를 다시 선택하세요.

웹 모듈 검사는 `bash crates/scripts/check-web.sh`로 실행합니다. 브라우저가 설치된 Playwright 패키지 경로를 `CRT_PLAYWRIGHT_DIR`에 지정한 뒤 `node crates/scripts/check-web-creation.mjs "$PWD/target/release/crt" chromium`으로 단독 게임과 계정 로비의 생성, 저장, 재시작을 검사합니다. `node crates/scripts/check-web-guests.mjs "$PWD/target/release/crt" chromium`으로 가입 없는 플레이와 임시 저장의 복원 및 삭제를 검사할 수 있습니다.

- **클라이언트 경계**: `client::apply`, `client::status::status`, `Snapshot::new`, `View::inspect`만 사용합니다. 플레이어(`/ws?role=player`)와 읽기 전용 관전자(`/ws?role=watch`, 명령 차단·`hud.seed` 및 화면 시드 가림)를 구분하며, 기본 웹 타일셋은 `MSX++UnDeadPeopleEdition`(9종 전체 지원)입니다.
- **로컬 플레이**의 기본 주소는 `127.0.0.1:8080`입니다. 루프백 외 주소는 `--web-allow-remote`를 명시해야 열리며 표준 오류에 경고가 표시됩니다. 이 옵션은 인증이나 TLS를 제공하지 않습니다. 관전 링크로 접속 권한을 관리할 수 없으므로 서버를 외부에 직접 공개하지 마세요.
- **인증이 필요한 월드**에는 [전용 HTTPS/WSS 게이트웨이](../docker/gateway/README.md)를 선택할 수 있습니다. 등록된 개인 인증서와 로그인 세션을 함께 검사합니다. 관전 초대 취소·만료와 로그아웃은 열린 연결에도 적용됩니다. 이 구성은 호스트 루프백에만 게시하고, 게임은 두 컨테이너 내부의 루프백에서만 대기합니다. 브라우저는 외부 타일셋 없이 문자로 지도를 그립니다.
- **브라우저 연결**에서는 HTTP의 `Host`를 검증하고 WebSocket 업그레이드 시 `Origin`과의 일치를 검사합니다. CSP의 `connect-src 'self'`, `form-action 'none'`, `frame-ancestors 'none'`과 `nosniff`, `DENY`, `no-referrer`, 동일 출처 리소스 및 창 격리 정책을 적용합니다. 위치, 카메라, 마이크와 테스트 파일 및 숨김 파일 접근을 차단합니다. 연결은 전체 64개, 관전자 16개로 제한하며 유계 송수신 큐와 타임아웃, 핑 및 유휴 연결 정리를 유지합니다.

### 의도적으로 다르게 두는 규칙

- 새 웹 캐릭터는 직업 보너스와 구입한 기술을 합해 최대 10레벨입니다. CRT의 실제 훈련 상한에 맞춰 9레벨에서는 1레벨만 구입하고, 10레벨에서는 추가로 포인트를 쓰지 않습니다. 바이오닉도 설치와 효과를 지원하는 장치만 제공합니다.
- 새 웹 캐릭터에게는 BN의 기본 설정대로 바이오닉 부위별 슬롯 제한이 없습니다. `CBM_SLOTS_ENABLED`를 켠 모드에서는 제한을 적용합니다. 이전 규칙의 저장은 원래 제한을 유지합니다. 비행 장치(`bio_wings`)와 전자 감지의 시체 스캐너(`bio_electrosense_bscanner`)는 각각 공중 체류와 해부 전 이식물 판독을 지원할 때까지 제외합니다. 전자 감지와 내장 전압계는 사용할 수 있습니다.
- **0 b**에서 원격조종을 켜면 작동 가능한 가장 가까운 차량에 연결합니다. 배달 드론과 소형 전투 드론은 회전날개가 정상일 때 같은 층에서 이동하고 회전합니다. 연결할 때 1 kJ를 쓰고 24초마다 1 kJ를 추가로 씁니다. 층간 비행과 무선 신호로 장난감이나 물건을 조작하는 기능은 지원하지 않습니다.
- 웹의 새 세계는 BN의 지역과 건물 자료를 사용합니다. 지형 생성과 난수 사용 순서가 달라 같은 시드의 BN 지도와 일치하지 않을 수 있습니다. `BORDERED`에서는 출발지의 오버맵 경계에 채굴할 수 없는 암벽을 둡니다.
- 임무의 목적지는 세계 지도에서 찾습니다. 암살 표적은 공항에, 세무 조사 표적은 사무실 타워 5층에 배치합니다. 추적자는 지상의 들판에 배치하며 지도에 위치를 공개하지 않습니다. 아직 원거리에서 추격 무리를 이동시키는 동작은 지원하지 않습니다.

## 이전 캠페인 실행하기

`--campaign`은 시드 42의 황혼 계곡에서 시작합니다. 중계탑 송신과 시간 제한이 없으며 부상·전투·사격 규칙을 함께 사용합니다.
`--rules 0.209.0`처럼 릴리스를 지정하면 새 캠페인을 그 릴리스의 규칙으로 시작합니다(0.207.0부터). 저장 파일은 시작할 때의 규칙을 유지하므로 `--load`에는 붙이지 않으며, BN 가져오기와는 함께 쓰지 않습니다. 지정하지 않으면 최신 규칙을 씁니다.
**M**으로 현재 지역과 주위의 도시·도로·야생지·특수 지역을 확인하세요. 지도에 표시되는 출구는 현재 지도 안의 칸이고, 지역 주소는 계곡 `(0,0)`을 기준으로 합니다.
**G**를 누르면 동→남→서→북→안내 끄기 순으로 바뀝니다. **>**로 선택한 출구까지 걷습니다. 공격하거나 피격되면 멈추므로 전투가 끝난 후 **>**를 다시 누르세요.
출구에서 바깥 방향으로 한 걸음 더 이동하면 이웃 지역으로 넘어갑니다.

```sh
cargo run --quiet --locked -- --campaign --overmap
cargo run --quiet --locked -- --campaign --replay 'aeddva g>>>>>>>>d' --save city-v020.json
cargo run --quiet --locked -- --load city-v020.json --replay '>d' --save road-v020.json
cargo run --quiet --locked -- --load road-v020.json --replay 'agg>@g1>a'
```

위 예제는 방망이와 재킷을 장착하고 동쪽으로 갑니다. 좀비를 한 마리 처치한 뒤 도시 `(1,0)`의 `cs_public_art_piece`에서 저장합니다.
다시 불러와 동쪽 교차로 `(2,0)`에 도착하면 한 번 더 저장합니다. 마지막 명령은 도시에서 `@g`로 붙잡힘을 풀고 계곡 동쪽 출구 `[119,58]`로 돌아옵니다.
**R**은 방문한 곳과 모든 변경 사항을 초기화합니다. `--sector`, `--encounter`, `--route`, `--demo`는 캠페인과 함께 쓸 수 없습니다.

[지역 생성기](crt-core/src/overmap/frontier.rs)는 시드와 부호 있는 좌표로 지도를 선택합니다. 계곡은 120×120칸, 다른 지역은 24×24칸입니다.
일곱 지역 폭의 띠마다 큰길 하나를 잇고 교차점 근처에 도시를 둡니다. 건물·물·가구를 그대로 두고 이동 가능한 야외 칸에 길을 냅니다.
출구가 이어지지 않거나 장비와 몬스터를 배치할 수 없는 지도는 같은 유형의 다른 후보부터 시도합니다. 최종 대체 지도는 교차로입니다.
BN 지형과 배치를 사용하며 지역 전체의 배치는 CRT 규칙입니다. 방문 전에는 이웃의 유형과 도로 연결만 계산합니다.
방문 후에는 좌표별로 지도를 보관합니다. 다시 들어갈 때는 현재 진행 방향의 맞은편 입구를 사용합니다. 플레이어가 없는 지역의 몬스터 이동은 멈춥니다.
`region`, `exits`, `guide_exit`, `active_zone`, `visited_zones`로 지역 주소·이름, 출구, 선택한 경로와 방문 기록을 확인할 수 있습니다.

## 구역 관리자

지도에서 **)**를 누르거나 **F1** 목록에서 **구역 관리자**를 고르면 BN 방식의 물품·작업 구역을 봅니다. **새 구역** 줄에서 **Enter**를 누르고 두 모서리를 정하면 구역이 생깁니다. **E**로 이름, **T**로 종류, **O**로 옵션, **L**로 청사진 모양을 바꾸고 **A**로 켜거나 끕니다. **U/D**로 순서를 옮기고 **X**로 지웁니다. **/**는 이름과 종류 ID(`LOOT_FOOD` 등)로 찾습니다. 구역은 저장되지만 물품을 옮기는 자동 작업은 아직 없습니다. 새 규칙으로 시작한 캠페인에서만 쓸 수 있습니다.

## 물건 사용과 메시지 기록

아래 목록은 행동 목록(터미널 **F1**, 타일 창 **F4**)에서 엽니다.

- **물품 사용**: 지닌 물건을 접고 펴거나 다른 모양으로 바꿉니다. 고른 줄에 결과, 시간과 비용이 나오고 **Enter**로 확정합니다. 0.209.0부터 새로 시작한 캠페인에 있습니다.
- **반려동물·로봇**: 옆에 있는 동물과 로봇에게 할 수 있는 일을 한 화면에서 고릅니다. 먹이 주기와 가방에 물건을 넣고 꺼내는 일은 기존 `_` 이동 메뉴에 있습니다. 이동 메뉴의 키도 그대로 쓸 수 있습니다.
- **메시지 기록**: 지도에서 **`\`**를 눌러도 열립니다. 최근 메시지 255줄을 최신 순으로 보이고 저장 파일에 남깁니다. **/**로 찾고, **E**를 누른 뒤 `y`를 입력하면 모두 지웁니다.

## 시간과 계절

캠페인은 기본으로 1년 차 봄 16일 08시에 시작합니다. **~**를 눌러 날짜와 시각, 해 뜨고 지는 시각, 달의 위상과 조도를 확인하세요.
**1**은 1분, **2**는 5분, **3**은 1시간, **4**는 다음 일출, **5**는 다음 일몰, **6**은 다음 자정, **7**은 24시간, **8**은 8시간까지 대기합니다.
새 캠페인에서 **9**는 지구력이 다 찰 때까지(최대 15분) 숨을 고르고, **#**은 날씨가 바뀔 때까지 기다립니다. 적이 새로 보이면 두 대기 모두 멈춥니다.
새 캠페인에서는 추위나 연기 같은 주변 환경 때문에 다치면 어떤 대기든 멈추고 이유를 알립니다.
공격을 받거나 신관이 터지면 대기를 멈춥니다. **~** 또는 **Esc**로 취소할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --replay '~5~' --save sunset-v021.json
cargo run --quiet --locked -- --load sunset-v021.json --replay '4'
cargo run --quiet --locked -- --campaign --season-days 14 --start-day 55 --start-hour 23 --replay 'y~6'
```

첫 명령은 20시 일몰에 시간 화면을 열고 저장합니다. 두 번째 명령은 다음 날 05시 28분 일출까지 기다립니다.
마지막 명령은 한 계절을 14일로 정하고 첫해 마지막 날 23시에 시작합니다. 대각선으로 1.41초 이동한 뒤 자정까지 대기하면 정확히 3,600초가 지나 이듬해 봄 1일이 됩니다.
`--start-day`는 첫해 봄 1일부터 경과한 날짜 수(0~65,535), `--start-hour`는 시작 시각(0~23), `--season-days`는 계절 길이(14~127일)입니다.
기본값은 각각 15, 8, 30입니다. 세 옵션은 새 캠페인에만 지정합니다.

[달력](crt-core/src/calendar.rs)은 현재 월드의 100점당 1초를 사용합니다. 날짜를 따로 증가시키지 않으므로 저장, 재개, 지역 전환 뒤에도 초 미만의 점수가 유지됩니다.
`clock.partial_moves`는 남은 점수이고 `ticks`는 시작 이후 넘어간 분·시·자정 경계 수입니다. `is_dawn`과 `is_night`는 일출 시각에 동시에 참일 수 있습니다.
`light`에는 달빛이 포함되며 `solar_light`에는 태양광만 들어갑니다. v0.20.0 캠페인을 불러오면 기존 경과 시간에 기본 달력을 적용합니다.

웨이브 1의 [숨 고르기와 날씨 대기](crt/src/controls/rest.rs)는 1초씩 진행합니다. 피해, 전투 보고, 폭발물 수의 변화, 새 부상, 새로 보이는 적이나 다섯 칸 안에서 공격하려는 적이 있으면 멈추고 그 이유를 알립니다. 숨 고르기는 지구력이 최대치보다 낮을 때만 고를 수 있습니다. 나머지 여덟 가지 대기는 멈추는 조건이 전과 같습니다. 웨이브 1부터는 추위, 열기, 산, 전기, 연기, 중독이나 방사선으로 다쳐서 끝났을 때 그 이유도 알립니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay '!adadadadadadadadadadadadadadadadadadadad' --save breath-v208.json
cargo run --quiet --locked -- --load breath-v208.json --replay '~9'
cargo run --quiet --locked -- --campaign --seed 42 --replay '~#'
```

대피소에서 스무 번 왕복해 달리면 지구력이 6,581로 떨어집니다. **9**로 쉬면 08시 03분 11초에 10,000으로 돌아옵니다. 마지막 명령은 이슬비가 비로 바뀌는 08시 27분에 멈춥니다.

## 먹고 마시고 잠자기

새 캠페인의 대피소 시작점에서 북쪽 한 칸에 수통, 사과와 크래커가 있습니다.
`,`로 주변 물건을, `;`로 소지품을 연 다음 번호를 입력하고 **!**를 누르면 한 번 먹거나 마십니다.
기본 장비에서는 14번 수통에 식수 여섯 잔이 있고 16번은 사과, 17번은 여덟 번 먹을 수 있는 크래커입니다.
다른 장비로 시작했다면 목록에서 **/**를 눌러 `canteen`이나 `crackers`를 검색하세요.
상한 음식은 거부합니다. 배가 너무 부르면 5분 뒤에 다시 시도하세요.

**~**에서 **Z**를 누르면 대기와 수면을 전환합니다. **1**부터 **8**까지 같은 시간 선택 키를 사용합니다.
피로가 풀리거나 공격을 받으면 일찍 깹니다. 갈증이 심해지면 속도가 느려지며, 물을 마시지 않으면 탈수로 사망합니다.

```sh
cargo run --quiet --locked -- --campaign --replay '~8,14!,17!~z' --save meal-v022.json
cargo run --quiet --locked -- --load meal-v022.json --replay '8'
cargo run --quiet --locked -- --item-info crackers
```

시드 42에서 8시간 기다린 뒤 물 한 잔과 크래커 한 끼를 먹고 수면을 선택한 상태로 저장합니다.
다시 불러와 최대 8시간 동안 잠을 청하면 그날 20시에 피로가 풀려 일어납니다. 수통에는 다섯 잔, 크래커는 일곱 끼가 남습니다.
v0.20.0과 v0.21.0에서 시작한 캠페인은 기존 규칙을 유지합니다.

[식품 정의](crt-core/src/catalog/food.rs)는 992종을 읽습니다. [생존 상태](crt-core/src/world/needs.rs)는 5분 경계마다 소화와 대사, 갈증, 피로와 수면 부족을 갱신합니다.
`needs`는 남은 열량과 소화 중인 열량, 허기, 갈증, 피로, 수면 부족과 질병 상태를 표시합니다.
`item_instances[].food`에는 먹을 수 있는 내용물의 번호, 남은 분량, 신선도와 남은 보존 시간이 들어갑니다.
용기를 비워도 용기의 번호가 유지됩니다. 포만이나 부패로 거절한 행동은 시간과 음식 모두 소모하지 않습니다.
신규 캠페인은 보관 위치의 온도에 따라 부패량을 계산합니다. v0.79.0까지의 저장은 기준 온도 계산을 유지합니다. 식중독과 기생충은 데이터의 확률을 따릅니다. `UNSAFE_CONSUME`는 경고로 표시합니다. 수원의 종류에 따른 오염은 물을 긷는 순간 판정합니다. 빈 용기에 처음 받는 일반 빗물은 10% 확률로 오염도 1이 됩니다.

## 야간 탐색과 소리

새 캠페인에서 **^**로 손전등을 켜거나 끄세요. **&**로 소리를 지르면 가까운 적을 유인할 수 있습니다.
**~** 시간 화면에서 현재 칸의 빛, 소음과 냄새를 확인합니다. 어둠이나 문에 가려진 칸은 마지막으로 본 지형과 가구만 표시합니다.
그곳의 적과 물건은 다시 볼 수 있을 때 나타납니다. 사격의 자동 표적 선택도 현재 보이는 적만 순회합니다.

```sh
cargo run --quiet --locked -- --campaign --start-hour 0 --replay '^&~' --save light-v023.json
cargo run --quiet --locked -- --load light-v023.json --replay '1^'
```

시드 42의 자정에 시작해 손전등을 켜고 소리를 지른 뒤 시간 화면을 저장합니다.
1분을 기다렸다가 불을 끄면 소리는 사라지고 손전등 사용 시간은 9,938초 남습니다. 처음 본 지형은 기억합니다.

[감각 계산](crt-core/src/world/senses.rs)은 달력의 빛, 지붕·문·고정 광원과 손전등을 사용합니다.
10 W 손전등은 처음에 100 kJ를 저장합니다. 방전 후 다시 켜면 소지한 호환 경량 전지에서 충전합니다.
소리는 3초간 남고 벽과 문을 지날 때 약해집니다. 냄새는 걸을 수 있는 칸을 따라 퍼집니다.
각 적의 시력·청각·후각과 추적 규칙에 따라 표적을 결정합니다. v0.48.0부터 시작한 캠페인에서는 이미 지나온 계단을 통해 [이웃 층](#얼음-연구소-지하-3층까지-내려가기)에 소리와 조명이 전달됩니다. 다른 층을 직접 보지는 못하며 BN의 모든 조명·소음 보정을 재현하지 않습니다.
`--replay`는 디버깅을 위해 숨은 적과 물건도 포함하고 `visible`로 구분합니다. `senses.known_tiles`는 현재 지역에서 한 번이라도 본 칸 수입니다.
v0.22.0부터 이어 온 캠페인은 음식과 수면을 유지하고 감각 규칙은 추가하지 않습니다.

## 생존자 만들기와 기술 훈련

`--list-scenarios`로 시나리오를 찾고 `--list-professions --scenario ID`로 그곳에서 선택할 수 있는 직업을 확인하세요.
`--list-traits`와 `--list-skills`는 특성과 기술 ID를 보여 줍니다. `--character-info`로 시작 장비와 점수를 먼저 확인할 수 있습니다.
새 캠페인에서 **%**로 캐릭터 화면을 여닫습니다. **[**와 **]**로 능력치·기술·특성을 전환하고 **J**와 **K**로 목록을 스크롤합니다.

```sh
cargo run --quiet --locked -- --character-info --profession firefighter --intelligence 10 --skill melee:3
cargo run --quiet --locked -- --campaign --scenario missed --profession neighborhood_watch --replay '%'
cargo run --quiet --locked -- --campaign --profession soldier --replay '%]j' --save skills-v024.json
cargo run --quiet --locked -- --load skills-v024.json --replay '%*d+.'
```

소방관의 근접 기술은 구매한 3레벨을 합쳐 7이 됩니다. 군인은 지급 소총을 장전한 채 시작합니다.
기술 화면을 저장하고 다시 불러와 동쪽으로 한 발 쏘면 29발이 남고 소총 숙련도가 10 오릅니다.

`--female`, `--age N`, `--start-location ID`로 배경을 조정하고 `--strength`, `--dexterity`, `--intelligence`, `--perception`으로 능력치를 정합니다.
`--trait ID`와 `--skill ID:레벨`은 서로 다른 항목에 반복할 수 있습니다. `--freeform`은 점수 제한을 해제합니다.
별도 캐릭터 설정이 없으면 기존 계곡의 장비와 위치로 시작합니다.

[캐릭터 생성](crt-core/src/character/mod.rs)은 직업 274종·시나리오 40종·특성 765종·기술 28종을 읽습니다.
시작 특성은 200종이며 허용되는 직업과 시나리오 조합은 3,123개입니다. 능력치는 4~20, 구매 기술은 2~10레벨입니다.
[시작 위치](crt-core/src/world/start_site.rs)는 선택한 지도의 구역을 설치합니다. 일부 지하 시나리오는 지상으로 올라가거나 잠긴 문을 열어야 대피소로 갈 수 있습니다.
하드코딩된 지도나 특수 배치가 필요한 장소를 생성하지 못하면 들판이나 숲, 대피소로 대체하고 `start_site.fallback`에 표시합니다.
대피소의 식량은 원래 위치에 남습니다. `--ranged-kit`을 추가하면 지급 무기는 수납하거나 바닥에 놓고 추가 무기를 듭니다.
[성장 규칙](crt-core/src/character/training.rs)은 기술별로 `100 × (현재 레벨 + 1)²`만큼 연습하면 레벨을 올리고 초과분을 버립니다.
지능·특성·사기·통증·피로가 학습에 영향을 줍니다. 행동별 숙련도와 사기 변화량은 CRT 규칙입니다. 모든 특성의 개별 효과를 구현한 단계는 아닙니다.
이전 캠페인은 원래 규칙으로 이어갑니다.

## 대피소에서 제작과 요리하기

`--list-recipes`로 제작법을 찾고 `--recipe-info ID`로 소요 시간과 재료를 확인합니다. 캠페인에서 **+**를 누르면 알고 있는 제작법이 나옵니다.
**/**로 검색하고 **.**으로 검색을 끝냅니다. **J**와 **K**로 제작법을, **A**와 **D**로 필요 조건을 살펴봅니다.
**\*** 다음에 수량을 입력하고 **.**으로 작업을 시작합니다. 한 번에 10분까지 작업합니다. 같은 자리에서 **+>**로 이어가거나 **+X**로 취소할 수 있습니다.

```sh
cargo run --quiet --locked -- --recipe-info water_clean
cargo run --quiet --locked -- --campaign --replay '+/pointy_stick.*13.' --save craft-v025.json
cargo run --quiet --locked -- --load craft-v025.json --replay '+>'
cargo run --quiet --locked -- --campaign --replay '+/water_clean.*2.+/meat_cooked..+>'
cargo run --quiet --locked -- --campaign --replay ',56b,56z+/liver_onion.'
```

첫 제작은 막대 13개를 깎는 도중에 저장합니다. 재개한 뒤 24초가 지나면 뾰족한 막대 13개가 발밑에 놓입니다.
요리 예제는 대피소 북쪽의 도구로 물 두 잔을 끓이고 고기 한 끼를 익힙니다.
바닥의 물건(**,**)이나 소지품(**;**)을 선택한 뒤 **B**로 책을 읽고 **Z**로 분해하거나 **M**으로 수리합니다.
마지막 예제에서는 요리책을 종이로 분해한 뒤에도 배운 요리법을 찾을 수 있습니다.

[제작 데이터](crt-core/src/crafting/mod.rs)는 제작법 3,235개, 분해법 1,875개와 책 332종, 수리 도구 22종을 읽습니다.
[작업](crt-core/src/world/items/crafting.rs)은 재료마다 실제 물건 번호를 지정합니다. 도구의 충전량, 전지 호환성, 같은 물건의 중복 사용과 액체 용량을 확인합니다.
제작은 시작할 때 재료와 공구 충전량을 작업에 넣으며, 장소를 떠나면 원래 위치로 돌아가야 이어갈 수 있습니다. **+X**로 포기하면 고체 재료는 돌려받지만 액체와 쓴 충전량은 잃습니다. 작업 속도는 밝기, 작업대, 사기, 특성과 생존자의 현재 속도를 따릅니다. 작업 중에 실수하면 진행량이 줄고 재료가 망가질 수 있으며, 없어진 재료를 채워야 이어갑니다. BN은 공구 충전량을 작업이 진행되는 만큼 쓰지만 CRT는 시작할 때 모두 씁니다. v0.208.0까지의 캠페인은 재료를 완료할 때 소모하는 이전 규칙을 유지합니다. 분해할 때는 각 물건을 만들 때 선택한 재료를 먼저 확인합니다. 이력이 없는 물건에는 기본 분해법을 씁니다.
수리할 물건을 고르면 도구, 소재, 손상 단계와 숙련도에 따른 성공률과 추가 손상 확률을 확인할 수 있습니다.

## 대피소를 고치고 밭 가꾸기

새 캠페인에서 **|**로 거점 화면을 열고 숫자판의 **1–9**로 주변 칸을 고릅니다. 설치·해체할 때는 **5**로 발밑을 지정할 수 있습니다.
**B**로 설계도를 열고 **/**로 검색합니다. **.**으로 검색을 끝낸 뒤 **J/K**로 설계도, **A/D**로 필요 조건을 확인하고 **.**으로 작업합니다.
**M**은 옮길 방향을 한 번 더 고릅니다. **X**는 지형이나 가구를 강타합니다.

```sh
cargo run --quiet --locked -- --construction-info constr_chair
cargo run --quiet --locked -- --campaign --skill fabrication:2 --replay 'aeddva|1b/constr_chair..|>|>|1m4.|4'
cargo run --quiet --locked -- --campaign --replay '|7v.~2~2|7' --save grid-v026.json
cargo run --quiet --locked -- --load grid-v026.json --replay 'v.~2|7'
cargo run --quiet --locked -- --campaign --season-days 14 --start-day 18 --replay 'aeddvawssssssssssssss|6t.|6s*2.|6'
```

시드 42에서 첫 번째 건설 예제는 방망이와 재킷을 챙긴 뒤 남서쪽에 의자를 만들고 서쪽으로 옮깁니다.
**V**로 북서쪽 천장등을 켜고 10분 기다리면 가랑비 속에서 태양광으로 발전한 44kJ가 축전지에 쌓입니다.
마지막 예제는 북쪽 선반에서 씨앗과 도구를 챙기고 출입구의 좀비를 쓰러뜨린 뒤 문밖 동쪽 땅을 **T**로 갈고 **S**로 주키니를 심습니다.
계절 길이가 14일이면 7일 뒤 **H**로 수확할 수 있습니다. 서쪽 우물 펌프에서 **F**로 물을 긷고 `water_clean` 제작법으로 끓이세요.

[건설과 농사](crt-core/src/world/settlement.rs)는 BN의 단층 설계도 549종과 씨앗 69종을 지원합니다.
별도 C++ 실행기가 필요한 공정은 목록에서 제외합니다. 지형·가구 변경과 작물은 구역마다 저장하며, 성장 기간은 계절 길이에 비례합니다.
[전력망](crt-core/src/world/settlement/grid.rs)은 구역 안의 설비가 축전량 하나를 공유합니다. 접속한 충전기에서 휴대 전지 충전량을 1 올릴 때마다 1kJ를 사용합니다.
시드 42에서 `w~2~2;57c40.`을 입력하면 휴대 전지가 100에서 140, 축전지가 44에서 4가 됩니다. 설치형 발전기는 연료 공급과 배선을 개별 모사하지 않습니다.
`--list-constructions`로 전체 설계도 ID를 확인할 수 있습니다. 물을 끓일 때 빈 용기가 필요하면 남은 분량의 합이 맞는 용기 조합을 먼저 찾습니다.

## 일기예보와 환경 위험

캠페인에서 **#**으로 날씨와 노출 화면을 엽니다. 지붕이 있는지, 체온과 옷이 젖은 정도, 연기·중독·방사선 수치를 확인할 수 있습니다.
아래에는 1시간, 3시간, 6시간 뒤의 예보가 나옵니다. 파종하려면 기온이 10°C 이상이어야 합니다.
새 캠페인에서는 야외에서 눈과 눈보라를 맞으면 젖고, 뇌우에서는 천둥이 울리고 번개가 밤을 밝힙니다. 지붕, 방수 옷이나 우산으로 눈을 막을 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --replay '#' --save forecast-v027.json
cargo run --quiet --locked -- --load forecast-v027.json --replay '#~3~3~3#'
cargo run --quiet --locked -- --campaign --replay '|3l.+/water_clean.*2.|3e.|3'
cargo run --quiet --locked -- --campaign --hazard fd_fire:3 --replay 'a~1#'
cargo run --quiet --locked -- --campaign --hazard fd_toxic_gas:3 --replay 'w;78e;78as~1#'
```

시드 42에서 **|3L.**은 남동쪽 작업대의 막대 한 개와 북쪽 선반의 성냥 한 개로 불을 피웁니다.
인접한 불로 물 두 잔을 끓이면 전지를 아낄 수 있습니다. **|3E.**는 물 한 잔으로 불의 세기를 1 낮추며, 끄고 나서도 연기는 남습니다.
`--hazard`로 발밑에 불·연기·독가스·피 등 BN의 모든 필드를 강도 1–3으로 둘 수 있습니다. 최고 강도가 3보다 낮은 필드도 있습니다. 마지막 예제에서는 북쪽으로 피한 뒤
`;78e`로 78번 방독면을 쓰고 `;78a`로 필터를 준비합니다. 독가스로 돌아와 1분을 기다리면 시드 42에서 필터가 92회분 남고 다음 1회분의 흡수량은 75가 됩니다.

[날씨](crt-core/src/catalog/environment/forecast.rs)는 BN의 기후 정의와 조건 순서를 읽고 계절·시각·월드 시드로 매분 다시 계산합니다.
월드 전체에서 같은 날씨를 쓰며 BN의 위치별 기상 난수와는 차이가 있습니다. 강수와 바람은 발전·체온에, 날씨에 따른 소음 감쇠와 시야·사격 보정은 추적과 전투에 영향을 줍니다.
[불과 기체](crt-core/src/world/environment/fields.rs)는 기존 14종을 1분 단위로 계산합니다. 웨이브 1의 [나머지 71종](crt-core/src/world/environment/fields/kinds.rs)은 데이터에 적힌 확산, 반감기와 강도 단계에 따라 1초 단위로 바뀝니다.
새 종류가 생물에게 직접 주는 효과는 아직 없습니다. 다만 분출구에서 나온 독가스처럼 기존 종류의 필드는 전과 같이 해를 줍니다. [필드 검사](crt-core/tests/field_kinds.rs)는 BN에서 1분, 10분 뒤 저장한 값과 비교합니다.
[눈과 뇌우](crt-core/src/world/environment/storm.rs)는 날씨의 `effects`를 읽습니다. 눈은 세기 10, 눈보라는 40으로 적십니다. 천둥은 깨어 있고 들을 수 있을 때 지도 아래에 한 줄로 알리고, 번개는 한 턴 동안 야외를 낮처럼 밝힙니다. 그 줄에 운전이나 제작처럼 다른 보고가 있으면 뒤에 `천둥!`이나 `번개!`를 붙입니다. 리플레이의 `storm`에는 마지막으로 알아차린 천둥과 번개의 시각이 초 단위로 나옵니다.
정지한 구역에 돌아오면 경과 시간만큼 위험 물질이 줄어듭니다. 그동안의 번짐과 강수는 따로 계산하지 않습니다.
점화는 내장 연료를 쓰며 별도 부싯깃이나 햇빛이 필요 없는 도구를 지원합니다. 밭을 가꿀 때는 일기예보와 기온을 먼저 확인하세요.

## 지하실과 건물 탐험

계단이나 사다리 위에서 **[**로 내려가고 **]**로 올라갑니다. 시드 42의 대피소에서는 **Y**를 눌러 북서쪽 계단으로 가세요.
지하에서는 자연광과 태양광 발전이 사라집니다. **^**로 손전등을 켜세요. **복귀 불가**라고 표시되는 집 지하실은 올라간 뒤 같은 길로 돌아갈 수 없습니다.

```sh
cargo run --quiet --locked -- --campaign --replay 'y[^m' --save cellar-v028.json
cargo run --quiet --locked -- --load cellar-v028.json --replay 'm]'
cargo run --quiet --locked -- --list-start-locations --scenario basement_dweller
cargo run --quiet --locked -- --list-sites --seed 42
cargo run --quiet --locked -- --campaign --site hospital --replay 'gad'
cargo run --quiet --locked -- --campaign --freeform --start-location water_tower --replay 'w[]s]w]s]w]s]w]'
cargo run --quiet --locked -- --campaign --seed 10 --scenario lab_chal --start-location sloc_lab_finale --replay 'ddddu,/id_science..aaaab]!wwwwwwwwwwwwwwwwwwww|7c.www'
```

`--list-sites`는 지정한 시드에서 서쪽으로 출입할 수 있는 건물을 보여 줍니다. `--site`로 시작하면 **A**로 계곡에 나가고 **D**로 돌아옵니다.
일반 캐릭터는 시나리오의 시작 위치에서 고릅니다. `--freeform`에서는 전체 위치 92곳을 고를 수 있습니다.

아파트 실내·옥상, 컨벤션 센터 옥상, 쇼핑몰 하역장 지붕, 석유 플랫폼, 리조트, 식당 휴게실, 발전소와 지하 연구소는 실제 시작 층에서 출발합니다. 예를 들어 `--campaign --freeform --start-location sloc_apartments_rooftop --seed 12345`는 6층 옥상에서 시작합니다. **[**로 내려가고 **]**로 올라갑니다. 같은 옥상도 건물 배치에 따라 1층 또는 6층에 있습니다. 지상은 Z0입니다.

큰 건물은 출발 구역부터 지상 출구까지 필요한 연속 구역만 조립합니다. 빈 곳에 통로를 추가하지 않습니다. 리조트의 남문은 건물을 통째로 돌려 계곡 쪽으로 연결합니다. 석유 플랫폼은 서쪽 승선 지점으로 나가고, 식당에서는 휴게실의 마스코트 가면을 착용하고 지상 계단 옆 판독기에 대면 금속문이 열립니다. 지하 3층 연구소에서는 출입증을 찾아야 합니다. 적과 잠금장치는 그대로 남으므로 도중에 길이 막힐 수 있습니다. 이 시작 위치들은 별도 건물 선택처럼 계곡 동쪽 지역을 사용합니다. 새 저장은 건물·배치 시드·층·출발점·계단 쌍을 다시 생성해 대조합니다. 이전 저장은 기존 시작 위치를 유지합니다.
물탑 내부에서는 **|**와 숫자판 방향을 누른 뒤 **G**로 레버를 조작하거나 **U**로 철망을 넘습니다.
**N**은 낙하 높이를 먼저 표시합니다. **.**으로 내려가면 다치거나 사망할 수 있습니다.
마지막 예제는 연구소 지하에서 출입증을 줍습니다. 지상에 올라오자마자 **!**로 달려 터렛이 쏘기 전에 사선을 벗어나세요.
북쪽 단말기에서 **|7C.**로 출입증을 쓰면 문이 열리고 터렛이 정지합니다.

[다층 지역](crt-core/src/overmap/levels.rs)은 지상 좌표와 층을 함께 기록하며 이웃 지역으로 가는 출구는 지상에 있습니다.
[건물](crt-core/src/overmap/complex.rs)은 BN 구역의 회전·위치와 층별 원점을 적용해 계단을 연결합니다. 24×24 구역이 빈틈없이 모인 층을 지원합니다.
시드 42의 병원은 72×72 크기이며 동쪽과 남쪽은 벽입니다. 물탑의 수조 층은 72×72, 바로 위쪽은 24×24입니다.
일반 시나리오는 계곡 일부에 시작 구역을 배치합니다. `--site`와 물탑 내부 시작은 계곡 바로 동쪽에 건물을 둡니다.
연구소는 BN 지도 조각을 조립한 지하층과 지상 출입구를 사용합니다. v0.48.0부터 계단에서 시작한 캠페인은 지하 3층까지 내려갈 수 있습니다. 빙설 연구소는 깊을수록 기온이 낮아집니다. 최하층에서 시작하면 지하 한 층만 사용합니다. 층간 소리·조명 전파는 [이웃 층](#얼음-연구소-지하-3층까지-내려가기)에서 확인하세요. BN의 절차적 다층 배치와 다른 층을 보는 시야는 남아 있습니다.
실제 생성이 실패하면 `start_site.fallback`으로 표시합니다. 검사한 네 시드에서 지하 시작은 각각 14곳입니다.

## 생존자와 동행하기

대피소 옆에서 **"**를 누르면 이웃과 대화합니다. **[**와 **]**로 상대를 바꾸고 **I**로 인사하거나 **M**으로 의뢰를 읽으세요.
**A**로 수락하고 **C**로 물건을 건네 완료합니다. **X**로 포기하면 평판이 떨어집니다. 행동을 고른 뒤 **.**으로 확정하세요.

**S**는 판매, **B**는 구매입니다. **J**와 **K** 또는 행 번호로 물건을 고릅니다. 판매 대금은 그 상인에게만 쓸 수 있습니다.
다음 예제는 방망이를 팔고 전지를 고른 뒤 저장합니다. 다시 불러와 구매하면 잔액이 1,260센트이고 전지는 발밑에 놓입니다.

```sh
cargo run --quiet --locked -- --npc-info NPC_evac_shelter_survivor
cargo run --quiet --locked -- --faction-info hells_raiders
cargo run --quiet --locked -- --mission-info MISSION_LEARN_ABOUT_CATTAIL_JELLY
cargo run --quiet --locked -- --campaign --replay 'ws"s1."b4' --save trade-v029.json
cargo run --quiet --locked -- --load trade-v029.json --replay '.'
cargo run --quiet --locked -- --campaign --replay '"f.y[]"g.'
cargo run --quiet --locked -- --campaign --replay 'ws"f."t."d1."v.'
cargo run --quiet --locked -- --campaign --skill survival:2 --replay '"a.2222236669888888887778877882233333333333333333333333333333332233322222222144478888"c.'
```

**F**로 동행을 요청하세요. 가까운 동료는 층과 구역을 함께 이동합니다. **G**로 경계를 맡기거나 **T**로 정착시킵니다.
**D**로 한 끼를 기부하고 **V**로 주변 식량을 모으게 할 수 있습니다.
마지막 예제는 강가에서 부들 줄기 20개를 모아 빌린 가방과 함께 돌려줍니다. 보상은 부들 젤리 7회분과 제작법입니다.

[주민 데이터](crt-core/src/world/community/data.rs)는 `--list-npcs` 111종, 직군 99종, `--list-factions` 17개 세력과 `--list-missions` 의뢰 177개를 읽습니다.
의뢰의 `objective_supported`는 목표를 판정할 수 있는지 표시합니다. 빈 의뢰 `MISSION_NULL`을 제외한 176건에서 물품·기술·처치·방문·인물·경과일·현장 상호작용 또는 복합 조건을 해석합니다.
전체 대화 트리에서 답변을 고르는 화면과 일부 의뢰의 고유 지형·완료 이벤트는 아직 없습니다. 거래는 실물과 판매 재고를 갱신하며 호감도에 따라 가격이 달라집니다.
[주민 행동](crt-core/src/world/community/turns.rs)은 근접전, 문 열기, 인근 채집과 식량 소비를 처리합니다. 다른 구역에 있을 때도 물과 음식이 줄어듭니다.
전투 피해와 거래 가격 배율, 캠프 운영은 CRT 규칙을 사용합니다.

## 자세를 바꾸고 작업 이어가기

**_**로 이동 메뉴를 엽니다. **U**로 서고 **C**로 웅크리거나 **L**로 엎드립니다. 낮은 자세는 이동이 느리고 소리가 작습니다.
숫자판 방향을 선택하고 **G**로 오르거나 **V**로 장애물을 뛰어넘으세요. **F**로 가구를 밀거나 **B**로 당깁니다.
물에 빠지면 하중과 수영 실력에 따라 가라앉을 수 있습니다. 산소가 다 떨어지기 전에 짐을 줄이고 **_S**로 수면에 오르세요.

한 번에 최대 10분씩 건설합니다. **|>**로 이어가고 **|-**로 포기합니다. 제작은 **+>**와 **+X**를 사용합니다.
피격이나 근처의 위협으로 중단되면 같은 자리에서 필요한 재료와 공구를 다시 확인하세요. 건설 재료는 완성할 때 사용합니다. 제작 재료는 시작할 때 작업에 들어갑니다.

```sh
cargo run --quiet --locked -- --campaign --replay '_c_6' --save movement-v030.json
cargo run --quiet --locked -- --load movement-v030.json --replay 'ld_u'
cargo run --quiet --locked -- --campaign --skill fabrication:2 --replay 'aeddva|1b/constr_chair..' --save chair-v030.json
cargo run --quiet --locked -- --load chair-v030.json --replay '|>|>|1'
cargo run --quiet --locked -- --campaign --seed 42 --season-days 14 --start-day 18 --skill fabrication:2 --replay-file crates/crt/data/settlement-week.keys --save farm-v030.json
cargo run --quiet --locked -- --load farm-v030.json --replay '|6'
```

마지막 두 명령은 시드 42에서 동료와 대피소 지하를 탐험한 뒤 의자를 만들고 텃밭을 지키며 일주일을 보냅니다.
저장된 밭에 애호박 3개가 있습니다. `--replay-file`은 여러 줄의 UTF-8 키 입력을 읽습니다. 검색어 안의 공백은 유지합니다.

[7일 리플레이](crt/data/settlement-week.keys)는 18개 구간입니다. 중간에 문을 열거나 대화 중이어도 다음 줄에서 이어집니다.
한 시간 동안 축적한 전력과 기존 전력으로 휴대 전지를 100에서 320으로 충전합니다. 여섯 잔씩 13번 정수한 뒤 전지에 86이 남습니다.
동료에게 음식과 물을 건네면 마지막 날 갈증은 37이며 캠프의 물이 13만큼 남습니다. 수영과 자세는 [이동 규칙](crt-core/src/world/mobility.rs)을 사용합니다.
일반 등반은 한 칸 너비의 장애물을 넘어 착지할 공간이 필요합니다. 물탑 철망은 기존 미끄러짐과 부상 규칙을 사용합니다.

## 차량 운전과 정비

지도에서 `V` 옆에 서서 **$**를 누르세요. **B**로 타고 **E**로 시동을 겁니다. **L**로 전조등을 켜거나 끕니다.
운전할 때 **W/S**로 가속하거나 후진하고, **A/D**로 45도씩 방향을 바꿉니다. **.**으로 계속 달립니다. 차량의 운전 화면에서는 방향키도 **WASD**와 같습니다.
**5**로 정지한 뒤 **$E**로 시동을 끄고 **$B**로 내리세요. 가까운 동료는 빈 좌석이 있으면 함께 탑니다.

차량 메뉴에서 **O**로 물건을 싣고 **T**로 꺼냅니다. **F**로 연료를 넣고 **C**로 휴대 전지를 충전합니다. **U**는 차량에 전기를 돌려줍니다.
정비할 때는 차에서 내려 조명과 엔진을 끄세요. **M**으로 수리하고 **X**로 부품을 분리합니다. **I**로 장착 위치를 고르고 **/**로 부품 ID를 입력합니다.

```sh
cargo run --quiet --locked -- --vehicle-info bicycle_electric
cargo run --quiet --locked -- --vehicle-part-info horn_bicycle
cargo run --quiet --locked -- --vehicle-group-info FUNERAL
cargo run --quiet --locked -- --campaign --replay 'aeddvawssssssssssssss1aaa$x3.$i1/horn_bicycle..'
cargo run --quiet --locked -- --campaign --replay 'aeddvawssssssssssssss1aaa$o1.$l$b$ew' --save bike-v031.json
cargo run --quiet --locked -- --load bike-v031.json --replay '5$e$b$t1.'
cargo run --quiet --locked -- --campaign --seed 4 --strength 20 --dexterity 20 --melee 10 --replay-file crates/crt/data/road-trip.keys --save road-v031.json
cargo run --quiet --locked -- --load road-v031.json --replay '5s5$e$b$t1.'
```

첫 세 명령은 차량, 부품, 배치 그룹을 조회합니다. 다음 세 명령은 전기자전거의 경적을 분리해 다시 장착하고, 붕대를 실은 채 주행 중에 저장한 뒤 재개해서 붕대를 꺼냅니다.
마지막 두 명령은 동료와 자동차로 서쪽 구역에 갔다가 후진으로 돌아옵니다. 셸에서 `$`가 바뀌지 않도록 작은따옴표를 사용하세요.

`--list-vehicles`, `--list-vehicle-parts`, `--list-vehicle-groups`로 모델 266종, 부품 823종과 그룹 78개를 찾습니다.
[동승 경로](crt/data/road-trip.keys)는 시드 4에서 동료 1번, 자동차 2번과 화물 7번을 서쪽 옷가게 구역으로 옮깁니다.
돌아오면 붕대 3회분과 원래 물품 번호를 확인할 수 있습니다. 같은 자리에 다른 탑승자나 차체를 놓을 수 없습니다.
타일 단위 회전, 가속, 충돌 피해와 연료 소모는 CRT의 [주행 규칙](crt-core/src/world/vehicles/drive.rs)을 따릅니다.

## 붙잡기에서 벗어나고 무술 익히기

캠페인에서 **@**를 누르면 전술 화면이 열립니다. **V**에서 보이는 적과 다음 특수 공격까지 남은 시간을 확인하세요.
붙잡히면 적이 있는 방향으로 공격하거나 **@G**로 벗어나세요. 탈출을 시도하면 성공 여부와 관계없이 시간이 흐릅니다.
물품 목록의 **@**는 투척입니다.

지도에서 **%**는 시체입니다. 바로 옆에서 **@C**를 누른 뒤 **X**로 파괴하면 좀비의 부활을 막을 수 있습니다.
도축 도구를 들고 **B**로 해체하면 종류에 따라 살코기와 뼈, 가죽, 내장을 얻습니다.
**@M**으로 소지한 무술 교재를 읽고, **@S**로 유파와 **@T**로 기술을 선택하세요. 각 화면에서 번호를 입력하고 Enter나 **.**으로 확정합니다.

```sh
cargo run --quiet --locked -- --campaign --replay 'aeddvag>>@v1' --save grab-v032.json
cargo run --quiet --locked -- --load grab-v032.json --replay 'g'
cargo run --quiet --locked -- --campaign --replay 'aeddvag>>>>>>>@c' --save corpse-v032.json
cargo run --quiet --locked -- --load corpse-v032.json --replay 'x'
cargo run --quiet --locked -- --campaign --melee 5 --shelter-item manual_boxing --replay 'w@m.@s2.@t2.'
```

첫 예제는 붙잡힌 채 적을 살펴보다가 저장한 뒤 다시 열어 탈출합니다. 두 번째는 시체를 골라 부활을 막습니다.
마지막 예제는 복싱 교재를 한 장 읽고 크로스를 선택합니다. 반격은 조건을 충족하면 자동으로 발동합니다.

부활하는 종류는 사망 6시간 뒤부터 체력 절반으로 일어납니다. 사람이 서 있거나 차량 부품이 놓인 칸은 비워질 때까지 기다립니다.
같은 개체는 전리품을 다시 떨어뜨리지 않습니다. 성장 시기는 생성 시드와 구역, 개체별로 결정하며 `age_grow`와 `half_life`, 개별·그룹 진화 대상을 읽습니다.
실제 전투는 붙잡기·물기·할퀴기·비명과 동료의 목표 공유, 직선으로 모인 무리의 장애물 파괴를 지원합니다.
무술은 기술 선택, 무기 조건, 정적 배율, 밀치기, 방어와 반격을 처리합니다. BN의 복합 효과와 광역 공격은 일부만 반영합니다.

## 몸에 장치를 설치하고 주문 배우기

캠페인에서 **0**을 눌러 **V**로 변이, **B**로 장착한 생체 모듈을 살펴보세요.
**J/K** 또는 번호로 항목을 선택하고 Enter나 **.**으로 실행합니다. **[**와 **]**로 화면을 바꿉니다.

- `--augmentation-kit`으로 시작하면 **I**로 손전등을 설치할 수 있습니다. **F**로 전지를 고르고 `*4`를 입력해 4회분을 충전한 뒤 **B**에서 손전등을 켜세요.
- 대피소 북쪽 선반에서 유발제와 정화제를 주워 **D**로 차례로 마셔 보세요. 정화하면 후천 변이가 사라지고 빈 유리병 두 개가 남습니다.
- `--magical-nights`로 시작하면 **M**에서 교재를 읽고 **S**에서 주문을 시전할 수 있습니다. **,**와 **;**로 보이는 표적을 바꾸고 마나 비용과 시간을 확인하세요.

```sh
cargo run --quiet --locked -- --campaign --augmentation-kit --replay '0i.0f*4' --save implant-v033.json
cargo run --quiet --locked -- --load implant-v033.json --replay '.0b2.'
cargo run --quiet --locked -- --campaign --augmentation-kit --replay 'w0d.0d.'
cargo run --quiet --locked -- --campaign --magical-nights --replay 'w0m.saeddvag>0s;' --save magic-v033.json
cargo run --quiet --locked -- --load magic-v033.json --replay '.0s;.0s;.'
cargo run --quiet --locked -- --campaign --freeform --profession bionic_worker --trait QUICK --replay '0b2'
```

첫 예제는 충전량 입력 도중 저장합니다. 재개해 손전등을 켜면 3,992J가 남습니다.
마법 예제는 북쪽 밝은 곳에서 마법 화살을 배우고 적을 조준해 저장합니다. 두 번 실패한 뒤 9 피해를 주고 1레벨에 도달합니다. 마지막 예제의 생체공학 노동자는 250kJ 저장 장치 두 개를 지닙니다.

기본 설치는 10분이 걸립니다. 학습 시간은 주문마다 다릅니다. 피격되어 중단되면 물품이 남습니다. 손전등은 정전 중에도 시야를 넓히고, 차량의 불투명한 부품은 적과의 시선을 차단합니다.
직업별 장치와 후천 변이, 충전량과 켜진 상태, 배운 주문과 조준한 대상을 각각 저장합니다.
두 선택 사항을 같이 사용할 수 있습니다. `--magical-nights`는 `data/mods/MagicalNights`의 주문과 교재를 읽습니다.

## BN 생존자를 데려오고 모드 사용하기

아래 예제에서 사용할 BN 형식의 저장 파일을 저장소 최상위 폴더에서 한 번 생성하세요. Python 3가 `demo` 폴더를 새로 만듭니다. 이미 있는 경로는 덮어쓰지 않습니다.

```sh
python3 crates/scripts/demo-worlds.py demo
```

예제는 장면마다 필요한 구역만 담습니다. 일부 구역이 없거나 체력을 최댓값으로 설정했다는 경고는 정상입니다. 자신의 캐릭터를 쓰려면 `demo/player.sav` 대신 BN 버전 29·30 형식의 `.sav`를 지정하세요.
`--character-info`로 먼저 이름, 시각, 능력치, 장비와 경고를 확인하세요. `--site hospital`을 빼면 대피소에서 시작합니다.
이후에는 CRT 저장 하나로 재개하거나 **R**로 처음 가져온 상태로 돌아갈 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn demo/player.sav --character-info
cargo run --quiet --locked -- --import-bn demo/player.sav --site hospital --replay '' --save survivor-v035.json
cargo run --quiet --locked -- --load survivor-v035.json --replay '.r'
cargo run --quiet --locked -- --list-mods
cargo run --quiet --locked -- --mod-info aftershock
cargo run --quiet --locked -- --mods aftershock --recipe-info afs_titanium_vest
cargo run --quiet --locked -- --mods Only_Wildlife --campaign --replay '.' --save wildlife-v035.json
cargo run --quiet --locked -- --load wildlife-v035.json --replay ''
```

`--mods` 뒤에 데이터 모드를 쉼표로 구분해 쓰면 의존하는 모드를 먼저 읽습니다. `--include-obsolete`로 이전 모드도 조회할 수 있습니다.
`--mods-dir`로 폴더를 별도로 지정했다면 이어서 할 때도 같은 인자를 쓰세요. 저장 파일에 모드 목록과 데이터 지문이 들어갑니다.

BN 월드를 가져오면 그 월드의 `mods.json`에 적힌 순서대로 데이터 모드를 적용합니다. `--mods`를 쓰면 지정한 목록을 쓰고 월드 목록과 다른 점을 알립니다. 스크립트는 `--lua-mods`로 허용한 모드만 실행합니다.
모드를 고르면 스크립트가 꺼진 모드의 이름을 표준 오류에 알립니다.
설치되지 않은 모드가 있으면 이름을 모두 밝히고 멈춥니다. 모드를 `data/mods`에 넣거나 `--mods`로 다른 목록을 고르세요. `--mods-dir`는 `data/mods`를 대신하므로 그 폴더는 `data/json` 옆에 있고 `bn`을 포함한 모든 모드가 들어 있어야 합니다.
0.209.0부터 새로 가져온 BN 월드에서는 바닥의 시체가 종류와 부패를 유지하고 때가 되면 일어납니다. 점화된 폭발물은 남은 시간대로 터집니다. 가스, 화염과 섬광 수류탄은 터지지 않습니다. 능력치는 100까지 받습니다. BN의 구역과 사기 항목도 가져옵니다.
아직 효과가 없는 모드 옵션은 시작하거나 재개할 때 표준 오류에 알립니다. 타일 창에는 나오지 않습니다.

Lua 5.4는 선택 기능이며 컴파일에 C 컴파일러가 필요합니다. 신뢰하는 스크립트만 `--lua-mods`로 직접 허용하세요.
재개할 때도 허용할 목록을 입력해야 합니다. 아래 SpeedyDex 예제에서는 민첩 14로 동쪽 한 걸음에 93 이동 포인트를 씁니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --dexterity 14 --lua-mods speedydex --replay d --save speed-v035.json
cargo run --quiet --locked --features lua -- --load speed-v035.json --lua-mods speedydex --replay ''
```

[캐릭터 변환](crt-core/src/world/bn_save.rs)은 체력 비율, 생존 수치, 기술, 유파, 장착한 총과 탄창을 옮깁니다. 장비의 손상과 식품의 부패도도 보존합니다. 지원하지 않는 중첩 구조는 경고를 확인하세요.
[모드 호환성 검사](crt-core/examples/mod_compat.rs)는 모드마다 캐릭터를 만들고 장비를 다시 읽습니다. 스크립트 실행은 지원하는 이벤트와 저장 형식으로 제한합니다. 지문은 변경을 감지하며 작성자를 인증하지 않습니다.

[월드의 모드 목록](crt/src/compat/world_mods.rs)은 BN의 `replacements.json`으로 바뀐 이름을 고치고, 목록에 없는 의존 모드도 먼저 읽습니다. 목록에 없는 모드의 스크립트를 `--lua-mods`로 허용하면 거부합니다. 가져온 CRT 저장을 다시 열 때는 월드의 목록을 읽지 않습니다.
[가져오기 경고](crt/src/compat/warnings.rs)와 모드 목록을 거부하는 [이유](crt/src/compat/notice.rs)는 화면 언어를 따릅니다. 없는 `--mods-dir` 폴더와 `bn-sqlite` 기능 없이 연 SQLite 월드의 오류는 아직 영어로만 나옵니다. 저장과 `--replay` 보고서의 경고는 영어입니다.
[게임 옵션](crt-core/src/catalog/options.rs)은 모드 순서대로 이름별로 모읍니다. 지구력, 욕구와 총기 분산처럼 CRT가 쓰는 옵션의 형식이 틀리면 모드와 옵션의 이름을 밝히고 멈춥니다. 효과가 없는 옵션과 형식이 맞지 않아 무시한 옵션은 시작하거나 재개할 때 표준 오류에 한 번 나옵니다. 터미널 화면에서는 종료한 뒤에야 보일 수 있고, 바탕 화면에서 실행한 SDL 창에서는 볼 수 없습니다.
[가져온 물품의 개별 상태](crt-core/src/world/items/native.rs)는 새긴 이름과 메모 같은 변수를 물리 번호마다 보관합니다. 옮기거나 저장해도 남고, 물품을 소모하면 사라집니다. 상태가 다른 물품은 한 묶음으로 합치지 않습니다. 그 종류의 모든 새 물품이 가진 값은 기록하지 않고 `ItemDefinition::item_vars`에서 읽습니다. 목록에는 이름, 메모 표시와 남은 시간이 나오고 줍기 알림도 새긴 이름을 씁니다. 주문 물품이 사라졌다는 알림과 로봇의 배터리 화면은 아직 새긴 이름을 쓰지 않습니다. 주문이 만든 물품은 차량과 주민에게 둘 수 없으므로 가져올 때 경고와 함께 제외하고, 그 물품을 담았던 용기는 남깁니다. 기체에 장착된 배터리는 제한 시간 없이 남습니다.

## 의뢰인의 부탁을 받고 돌아오기

`--quest-giver`로 대피소의 의뢰인을 고르세요. 첫 의뢰에 특정 장소나 사람이 필요하면 계곡 동쪽 `(1,0)`에 목적지가 생깁니다.
`--site`로 건물을 직접 고르면 그 건물이 우선합니다. **"**로 대화를 열고 **A**로 수락, **I**로 지정 인물과 대화, **C**로 보고합니다. **.**으로 확정하세요.

```sh
cargo run --quiet --locked -- --mission-info MISSION_ISHERWOOD_BARRY_1
cargo run --quiet --locked -- --campaign --quest-giver isherwood_barry --replay '"a.aeddvag>>>>>>>>d' --save dairy-v036.json
cargo run --quiet --locked -- --load dairy-v036.json --replay 'a77@g447474411222222222222222112222222214447888"c.'
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c."m'
```

두 번째 명령은 배리의 부탁을 받고 낙농장 서쪽 구역에 도착해 저장합니다. 이어서 좀비에게 붙잡히면 **@ G**로 벗어나세요.
대피소로 돌아가 보고하면 20,000¢를 받습니다. 마지막 예제는 카를로스에게 모루를 건네고 두 번째 부탁을 확인합니다.

[의뢰 현장](crt/src/mission/community.rs)은 도착한 구역과 위치, 지정한 주민의 고유 번호와 대화 여부를 기록합니다.
같은 건물의 다른 구역이나 같은 원형을 가진 다른 주민은 목표 달성으로 인정하지 않습니다. v0.35.0까지의 캠페인은 기존 124개 판정과 데이터 지문을 사용합니다.



## 자기 폭풍과 기술 경험치

아래는 스크립트 두 개를 함께 사용하는 예제입니다. 신뢰하는 모드만 허용하세요.
시드 155에서 자기 폭풍을 만나면 5분에 5,000J씩 충전합니다. 첫 저장 시 5,000J가 있고, 이어서 5분 더 기다리면 10,000J가 됩니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --augmentation-kit --start-day 105 --start-hour 0 --seed 155 --lua-mods weather_variants,skills_through_kills --save storm-v038.json --replay '~2%]'
cargo run --quiet --locked --features lua -- --load storm-v038.json --lua-mods weather_variants,skills_through_kills --replay '%~2'
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods npc_lua_hook_test --replay '1"m'
```

`skills_through_kills`가 켜져 있으면 적을 처치해 경험치를 받습니다. **% ]**로 기술을 열고 **J/K**로 고른 뒤
필요한 경험치를 확인하고 **Y** 또는 **.**으로 한 단계 올리세요. 마지막 명령에서는 대화 모드의 첫 번째 항목을 고른 다음 주민의 응답을 확인합니다.

[스크립트 이벤트](crt-core/src/catalog/mods/lua/events.rs)는 새 실행 환경에 등록한 콜백을 호출합니다. 정해진 저장 값과 화면 선택을 복원합니다.
Lua 전역 변수, 열린 파일과 실행 중인 함수는 저장하지 않습니다. 기상은 CRT의 모델을 사용합니다.

## 주문을 연습하고 범위 정하기

밝은 곳에서 **0 M**으로 주문을 익히세요. 이미 아는 주문은 시간을 정하거나 다음 레벨까지 연습할 수 있습니다.
**0 S**에서 **,**와 **;**로 표적을 바꾸세요. 지면을 지정할 수 있으면 **H/L/U/N**으로 조준점을 옮깁니다.
**.**을 누르기 전에 실패 확률과 소모할 마나·체력·재료를 확인하세요.
새 캠페인에서는 벽이 범위 주문을 막고, 적중할 때마다 피해가 90~110% 사이에서 달라집니다. 시전 화면은 범위 안의 아군 수를 표시하고 자신이 범위에 들어가면 경고합니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item pyro --replay 'w0m3.0m3.0sl' --save fire-v039.json
cargo run --quiet --locked -- --load fire-v039.json --replay '.'
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item druid_spellbook --replay 'w0m2.saeddvag>0s;.0s;.0s;.'
```

첫 명령은 불타는 손을 익히고 연습한 뒤 동쪽을 조준해 저장합니다. 마지막은 식물로 적에게 7 피해를 주고 84초 동안 속도를 늦춥니다.

[시전](crt-core/src/world/magic/progression.rs)은 실패 시 경험치 일부를, 성공 시 주문에 맞는 경험치를 줍니다. 채혈 비용은 지불 가능한 가장 건강한 부위에서 차감합니다.
[조준](crt-core/src/world/magic/targeting.rs)은 투사체가 통과할 수 없는 칸 직전의 지점을 구하고 폭발, 직선, 부채꼴 범위를 나눕니다.
웨이브 1의 [주문 규칙](crt-core/src/world/magic/rites.rs)은 대상(`self`, `ally`, `hostile`, `ground`)을 칸마다 정하고 `min_accuracy`로 명중, 스침과 빗나감을 가립니다. 반려동물은 `ally`를 허용하는 주문에만 맞거나 치유됩니다. WONDER 주문은 목록에서 무작위로 추가 주문을 뽑습니다.
[BN 원본 저장 대조](scripts/native-save-smoke.py)의 `spell_rules` 39단계는 시전 전후의 상처, 필드와 소환한 물품의 남은 시간을 비교합니다. 원본을 지운 뒤 주문 12번을 CRT에서 다시 시전해 피해, 벽에서 멈추는 범위, 반려동물이 맞는지를 BN의 결과와 맞춥니다.
이전 캠페인은 기존 교재와 시전 규칙을 유지합니다.

## 접이식 자전거 조립하기

첫 프레임과 공구를 준비한 뒤 **$ N**을 누르세요. 부품을 고르고 **W/A/S/D**로 옆의 빈 평지를 지정한 뒤 **.**으로 확정합니다.
**$ H**로 프레임을 연장하고 **$ I**로 부품을 장착합니다. 다른 부품을 쓰려면 **/** 뒤에 부품 ID를 입력하세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --profession mechanic --skill fabrication:2 --replay-file crates/crt/data/folding-bike.keys --save bike-v040.json
```

시드 42의 정비공이 기존 자전거에서 부품을 떼어 접이식 프레임 두 개를 만들고, 부품 여덟 개로 새 자전거를 조립합니다.
**$ Z**로 접고 **$ V**로 다시 펼친 뒤 주행하고 내려서 저장합니다. 접기 전에는 짐을 내리고 조명과 동력을 끄세요.

[조립 작업](crt-core/src/world/vehicles/assembly.rs)은 첫 프레임의 건설 조건과 이후 부품별 정비 조건을 따로 검사합니다.
이 예제의 첫 프레임은 60,000 이동력, 두 번째는 360,000 이동력과 용접 전지 50을 씁니다. 모든 부품이 접혀야 하며 탑승자와 짐이 없는 정차 차량만 접습니다.
조립 한 건의 시간은 한 번에 흐릅니다. 펼치면 동쪽을 바라봅니다.

## 생체 모듈 수술과 충전

`--surgery-kit`으로 시작하면 대피소 북쪽에 자동 수술기와 수술대, 마취제와 에탄올이 있습니다.
**0 I**로 설치할 모듈을, **0 X**로 제거할 모듈을 고릅니다. **.**을 누르기 전에 성공률과 마취제 양을 살펴보세요.

```sh
cargo run --quiet --locked -- --campaign --surgery-kit --replay '0i' --save surgery-v041.json
cargo run --quiet --locked -- --load surgery-v041.json --replay '.0x'
cargo run --quiet --locked -- --campaign --surgery-kit --replay 'w0f3*2.'
```

첫 예제에서 손전등 모듈의 무사고 확률은 20%입니다. 재개해 수술하면 마취제 84회분을 쓰고 전력 관련 부작용이 생깁니다.
마지막 예제는 **0 F**에서 에탄올 두 회분을 써 24,000 J를 채웁니다. 전력망 충전기 옆에서 케이블 모듈을 쓰려면 **0 G**를 누르세요.

[수술](crt-core/src/world/bionics/surgery.rs)은 부위별 공간과 선행 장치, 마취량을 검사합니다. 수술 시간과 판정은 설치와 제거에 따라 달라집니다.
[연료](crt-core/src/world/bionics/fuel.rs)는 같은 병의 액체나 충전기에서 실제 사용한 양만 뺍니다. `--surgery-kit` 캠페인에서는 자동수술대 수술만 할 수 있습니다. [체내 발전기 돌리기](#체내-발전기-돌리기)의 `--implant-kit` 캠페인과 가져온 BN 월드에서는 수동 수술과 옆에 있는 동료의 도움을 쓸 수 있습니다. 제거한 장치는 **0 Z**로 다시 멸균하고, 원자로에는 **0 F**로 플루토늄 전지를 넣습니다.



## Lua 훈련 로봇과 이발 도구

`--lua-training`을 지정하면 대피소 옆에 훈련 로봇 두 대가 나타납니다.
첫 명령에서 한 턴을 보내고, 저장한 뒤 한 턴 더 기다려 공격 간격을 확인하세요. 두 로봇이 각자의 재사용 시간을 기억합니다. 이전 실행의 Lua 메시지는 다시 출력되지 않습니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --lua-mods lua_special_attack_demo --lua-training --replay '.' --save robots-v043.json
cargo run --quiet --locked --features lua -- --load robots-v043.json --lua-mods lua_special_attack_demo --replay '.'
```

`change_hairstyle`을 승인하고 `survivor_hairtrimmer`나 `elec_hairtrimmer`를 휴대하면 **0 H**에서 도구를 선택할 수 있습니다.
**1**은 머리 모양, **2**는 색상입니다. 후보 번호를 고르고 **.**으로 확정하세요. 작업 도중 공격을 받아도 이미 바뀐 외형은 남습니다.

[로봇의 공격과 대기](crt-core/tests/lua_ai.rs)는 원본 스크립트를 호출해 각각 결정합니다. 새 캠페인에서 명시적으로 훈련을 선택해야 로봇이 생깁니다.
외형 변경은 능력 효과가 없고 정화되지 않는 머리 모양과 색상만 허용합니다.

## 원본 의뢰 ID로 시작하기

`--quest-id`를 쓰면 원본 의뢰 단계와 의뢰인으로 캠페인을 시작합니다.
아래 예제는 소프트웨어를 구하는 의뢰의 수락 직전에 저장합니다. 이어서 **.**을 누르면 의뢰가 시작되고 발밑에 USB 드라이브 한 개가 놓입니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_SOFTWARE --replay '"a' --save usb-v044.json
cargo run --quiet --locked -- --load usb-v044.json --replay '.'
```

**" m**으로 목표를 확인하세요. 지급품을 챙겨 `quest_route`에 나온 동쪽 현장으로 이동합니다.
지정 단말 옆에서는 **" e .**으로 파일을 받고, 의뢰인에게 돌아와 **" c .**으로 보고하세요. 다른 빈 드라이브로는 완료할 수 없습니다.

현장 목표는 [원본 의뢰 검사](crt-core/tests/community.rs)와 [프로세스 간 저장 검사](crt/tests/checkpoint/community.rs)에서 확인합니다.
동물 구조, 협상, 특정 개체 처치, 단말 조작에 필요한 물품과 현장 개체는 고유 번호로 구분합니다. 현장은 대피소 동쪽의 연속 구역에 연결합니다.
이전 단계의 보상은 건너뛰고 선택한 단계부터 진행합니다. 원본의 모든 대화와 완료 이벤트, 현장 사이의 지리적 거리는 이식 범위에 남아 있습니다.

## 병원에서 빠져나와 추격 확인하기

시드 42의 병원에서 왼쪽으로 두 번 움직여 계곡으로 빠져나갑니다. 세 턴을 기다린 뒤 저장하세요.
`tactics.pursuers`는 다른 지역에서 이쪽으로 다가오는 적의 수입니다. 일곱 턴 더 기다리면 병원에서 따라온 적을 확인할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --site hospital --seed 42 --replay 'aa...' --save pursuit-v045.json
cargo run --quiet --locked -- --load pursuit-v045.json --replay '.......'
```

붙잡혔을 때는 **@ G**로 빠져나오고 다시 이동하세요. 무술에 따라 무장을 해제하거나, 적을 기절시키거나, 여러 대상을 한꺼번에 공격할 수 있습니다.

[추격](crt-core/tests/migration.rs)은 직전에 사용한 출구를 아는 적을 대상으로 최대 24칸, 32마리, 60초까지 계산합니다.
공격의 원래 구역, 생성 번호, 부활 이력과 놓친 무기를 유지합니다. [전투 기술](crt-core/tests/advanced_tactics.rs)은 방어구와 장애물을 검사하고 개별 표적마다 피해와 전리품을 판정합니다.
지역 밖 무리의 이동은 [총성이 무리를 부르는지 비교하기](#총성이-무리를-부르는지-비교하기)에서 다룹니다. 새 캠페인에서 `--wandering-hordes`를 지정해야 하며 지상 무리만 움직입니다. 투사체의 조준 오차와 경로는 [말이 공격받을 때](#말이-공격받을-때)에서 다룹니다. 회전 차량 모서리의 경로 보정과 사선상의 NPC 피해는 남아 있습니다.

## BN 월드에서 이어서 생존하기

본인의 월드를 가져오려면 BN을 닫은 뒤 월드 폴더 안의 캐릭터 파일을 지정하세요. `--character-info`로 좌표와 주변 지형, 경고를 먼저 확인합니다.
`--import-bn-world`는 통행 가능한 경계와 계단·사다리로 연결된 120×120칸 구역을 최대 64개까지 읽습니다. CRT 저장 경로는 BN 월드 폴더 밖으로 지정하세요.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/world/#Q1JUIEV4cGxvcmVy.sav' --character-info
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/world/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save neighborhood-v046.json
cargo run --quiet --locked -- --load neighborhood-v046.json --replay '.'
```

기존 파일 형식의 월드에서는 `--features bn-sqlite`를 생략할 수 있습니다. 가져온 뒤에는 CRT 저장과 같은 게임 데이터만 있으면 됩니다.
**M**으로 주변 지역을 확인하고 **R**로 가져온 시점으로 돌아갈 수 있습니다. 지원하지 않는 물품과 누락된 지도에 관한 경고를 확인하세요.

[지역 변환](crt-core/src/world/bn_save/nearby.rs)은 가져온 각 구역에서 지형과 가구, 물품, 활성 몬스터, 주민과 의뢰, 차량 부품과 화물을 연결합니다.
[원본 읽기](crt-core/src/world/bn_save/nearby/source.rs)는 미반영된 SQLite 로그, 심볼릭 링크와 과도한 압축 데이터를 거부합니다.
깊은 물에 떠 있는 빈 배는 BN이 저장한 자리에 묶어 둡니다. 옆에서 짐을 싣거나 내릴 수 있지만 타거나 몰 수는 없습니다. 생존자가 깊은 물 위의 배에 탄 채 저장한 월드는 아직 가져오지 못합니다.
미저장 지형은 만들지 않으며 연결되지 않은 구역은 제외합니다. [회귀 검사](crt-core/tests/bn_world.rs)는 음수 좌표의 서브맵과 저장 후 원본을 삭제한 경우를 포함합니다.

## 기존 생존자의 기술과 주문 확인하기

Magical Nights를 사용했던 캐릭터라면 가져올 때 `--magical-nights`를 지정하세요.
미리보기의 `progress`와 `warnings`에서 이식할 능력과 제외되는 항목을 확인합니다.

```sh
cargo run --quiet --locked -- --import-bn demo/powers.sav --magical-nights --character-info
cargo run --quiet --locked -- --import-bn demo/powers.sav --magical-nights --replay '' --save powers-v047.json
cargo run --quiet --locked -- --load powers-v047.json --replay '..'
```

결과의 `powers`에서 변이, 작동 중인 장치와 잔여 전력, 주문별 경험치와 마나를 확인할 수 있습니다.
`learned_recipes`에는 익힌 제작법이 남습니다. 작동 중인 장치는 기다리는 동안 전력을 소모할 수 있습니다.

[능력 변환](crt-core/src/world/bn_save.rs)은 선천 특성과 후천 변이를 구분합니다.
외부 모드의 주문을 선택하지 않은 경우 경고를 표시합니다. [재개 검사](crt/tests/checkpoint/compatibility.rs)에서 원본 파일을 지우고, 저장한 마나와 전력으로 다시 시작합니다.

## 얼음 연구소 지하 3층까지 내려가기

시드 0의 연구소에서 북쪽 계단을 따라 지하 2층에 도착하면 저장합니다. **[** 로 한 층 더 내려가고 **]** 로 다시 올라오세요.

```sh
cargo run --quiet --locked -- --campaign --scenario lab_chal --seed 0 --start-location sloc_ice_lab_stairs --replay 'wuwwwwwwwwwwwwwwwwww[' --save ice-v048.json
cargo run --quiet --locked -- --load ice-v048.json --replay 'nnnsnnnssnnnndd[' --save cold-v048.json
cargo run --quiet --locked -- --load cold-v048.json --replay ']'
```

`region.z`가 −2에서 −3으로 바뀌며 기온이 −27°C에서 −32°C로 떨어집니다. 복귀 지점은 지하 2층의 남동쪽 계단입니다.
열린 계단 너머로 소리가 전달되고 가까운 적이 따라올 수 있습니다.

[이웃 층](crt-core/tests/expedition.rs)은 계단 위치와 거리, 장애물을 기준으로 소리·조명 전파와 접근을 계산합니다.
이전 층의 불도 경과 시간에 따라 변합니다. 모든 비활성 층의 전투를 실시간으로 돌리지는 않습니다.

## Lua 직업 선택 중에 저장하기

신뢰하는 스크립트에만 실행을 허용하세요. 아래 예제는 구형 모드 목록에서 `rpg_system`을 선택해 직업 선택 화면에서 저장합니다.
다음 명령에서 같은 모드를 다시 승인하고 첫 번째 직업인 전사를 고릅니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.1.' --save class-v049.json
cargo run --quiet --locked --features lua -- --load class-v049.json --lua-mods rpg_system --replay '1.'
```

`lua_rpg.class`가 `RPG_WARRIOR`가 됩니다. 시작 또는 재개 직후의 `lua_messages`는 그때 실행된 스크립트의 출력입니다.
다른 모드에서도 **0**을 누르고 **U**로 소지한 장치를 확인할 수 있습니다.

[루아 장치](crt-core/tests/lua_devices.rs)와 [전자책](crt-core/tests/lua_ebook.rs), [민간인](crt-core/tests/lua_civilians.rs), [드론](crt-core/tests/lua_drones.rs)과 [직업 선택](crt-core/tests/lua_rpg.rs)을 각각 검증합니다.
저장과 재개는 실제 물품 번호와 모드, 스크립트 지문을 유지합니다. v0.71.0부터 시작한 캠페인의 장치망은 다른 지역과 층의 앵커와 충전소도 찾습니다. 이전 저장은 지역별 장치망을 유지합니다.
동료 경험치와 상위 직업은 [정찰병의 승급 조건 확인하기](#정찰병의-승급-조건-확인하기)에서 확인합니다. BN의 모든 Lua 바인딩을 재현하지는 않습니다.

## 알파 계열의 임계점 넘기

`--mutation-kit`으로 주사기와 시험관 26개를 받습니다. **0 D**로 주사제를 고르고 **.** 으로 확정합니다.
시드 42에서는 알파 혈청을 세 번 사용한 뒤 네 번째 시험관을 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --mutation-kit --replay '0d.0d.0d.0d' --save alpha-v050.json
cargo run --quiet --locked -- --load alpha-v050.json --replay '.0dk'
```

재개 후 한 번 더 주사하면 `powers.progression.threshold`가 `ALPHA` 1단계로 바뀝니다. **0 D K**는 정화제를 가리킵니다.
사용한 시험관은 빈 채로 남습니다.

[변이 진행](crt-core/tests/mutations.rs)은 25개 계열의 선행·상충·승급 조건과 임계점을 확인하고 현재 부위 체력의 비율을 보존합니다.
[주사제 검사](crt/tests/checkpoint/powers.rs)에서는 주사 직전의 선택, 일회분 소모, 사용 후 빈 시험관과 정화 결과를 대조합니다.

## 거미줄을 만들고 유지 비용 확인하기

**0 A**에서 `WEB_WEAVER`를 켜고 **~ 1**로 1분을 기다립니다. `powers_menu.upkeep_in`은 다음 비용이 발생할 때까지 남은 이동 점수입니다.
아래 예제에서 4,000점은 40초입니다.

```sh
cargo run --quiet --locked -- --campaign --mutation-kit --active-mutation WEB_WEAVER --replay '0a.~10a' --save web-v051.json
cargo run --quiet --locked -- --load web-v051.json --replay '0~10a'
```

다시 1분이 지나면 갈증이 8에서 16으로 늘고 다음 비용까지 80초가 남습니다. **.** 으로 능력을 끌 수 있습니다.

`--active-mutation ID`를 반복하면 양립 가능한 능력을 함께 시험할 수 있습니다.
[행동과 유지비](crt/tests/checkpoint/powers.rs)는 거미줄, 발광, 날갯짓과 껍질의 상태를 추적합니다. 별도 시작 옵션은 캐릭터 생성 점수를 쓰지 않습니다.

## 복싱 기술을 고르면서 자세 효과 확인하기

복싱 교본을 읽고 **@ S**에서 복싱 자세를 고릅니다. 아래 예제는 **@ T**에서 두 번째 항목을 입력한 시점에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --melee 5 --shelter-item manual_boxing --replay 'w@m.@s2.@t2' --save cross-v052.json
cargo run --quiet --locked -- --load cross-v052.json --replay '.'
```

첫 결과의 `tactics.buffs`에는 복싱 자세의 기본 효과가 하나 있습니다. 다시 불러와 **.** 으로 크로스를 확정해도 경과 이동 점수는 60,100으로 같습니다.

[무술 검사](crt-core/tests/martial_buffs.rs)는 11개 발동 목록에 있는 지속·일시 효과 97종의 조건, 중첩과 만료를 확인합니다. [몬스터 공격 검사](crt-core/tests/combat_effects.rs)에는 넘어짐, 출혈, 독과 원거리 찌르기가 포함됩니다. 도약 지점과 비명 범위는 단순화했습니다.

## 필요 없는 변이 하나만 정화하기

`--smart-purifier`로 선택 정화 주사제를 한 개 받습니다. 알파 혈청을 투여한 뒤 **0 Y**에서 두 번째 항목인 `WEAKSTOMACH`을 가리킨 채 저장합니다. 직접 플레이할 때는 **P**로 저장하고 **Esc**로 선택을 취소합니다. 기존 `0p` 리플레이도 실행할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --mutation-kit --smart-purifier --replay '0d.0y2' --save select-v053.json
cargo run --quiet --locked -- --load select-v053.json --replay '.'
```

다시 불러와 **.** 으로 확정하면 `QUICK`은 남고 빈 주사기는 두 개가 됩니다. 시드 42에서 두 차례의 주사에 총 498점을 씁니다.

정화 전에 이동 비용과 통증·건강 변화를 표시합니다. [약품 검사](crt/tests/checkpoint/powers.rs)는 후천 변이의 계보와 억제된 선천 특성을 구분하고 투여 전의 선택과 소모한 주사제의 신원을 검사합니다.

## 긴 지팡이의 공격 방식 고르기

지팡이를 들고 **@ W**를 열면 자동 선택과 거리별 공격이 나옵니다. 아래 예제는 세 번째 항목을 입력한 상태로 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --shelter-item q_staff --replay 'w;12e@w3' --save staff-v054.json
cargo run --quiet --locked -- --load staff-v054.json --replay '.'
```

**.** 으로 확정하면 `equipment.weapon_attacks.selected`가 `BASH_REACH`로 바뀝니다. 선택에는 시간이 들지 않습니다. **@ W 1 .** 로 자동 선택으로 돌아갑니다.

BN의 상속 관계를 풀면 무기 40종에서 공격 60개를 읽고, 57개가 무기의 실제 사거리에 들어옵니다. [무기 검사](crt-core/tests/weapon_attacks.rs)는 거리, 방어구 관통과 내구도를 확인합니다. 같은 종류의 다른 실물로 바꿔 들면 선택을 해제합니다.

## 저장된 불과 연기 확인하기

아래 예제는 북쪽 두 칸과 동쪽 한 칸에 불과 연기가 함께 있는 월드에서 실행했습니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/station/#Q1JUIEV4cGxvcmVy.sav' --replay 'w' --save smoke-v055.json
cargo run --quiet --locked -- --load smoke-v055.json --replay 'wd'
```

칸의 세기는 `fields`, 경과 시간은 `field_ages`에 나옵니다. 예제에 쓰인 지점에는 세기 2의 불과 세기 1의 연기가 있고 축전지에는 734kJ가 남아 있습니다. `bn_import.world.stored_kj`는 가져온 시점의 총량입니다. `grid.stored_kj`는 현재 위치와 연결된 축전지의 잔량만 셉니다.

[월드 검사](crt-core/tests/bn_world.rs)는 불·연기·독가스·핵가스·거미줄·곰팡이 포자·전기 불꽃의 위치와 세기, 음수로 저장된 시간과 물품에 남은 전력을 확인합니다. 읽지 못한 필드는 `bn_import.warnings`에 남깁니다.

## BN에서 쓰던 계단으로 지하에 내려가기

생존자가 계단 위에 있고 반대편 층도 저장된 BN 월드를 사용하세요. **[** 로 내려간 뒤 지하에서 저장하고 **]** 로 돌아옵니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/stairs/#Q1JUIEV4cGxvcmVy.sav' --replay '[' --save stairs-v056.json
cargo run --quiet --locked -- --load stairs-v056.json --replay ']'
```

예제 월드의 지하 계단은 지상 입구보다 동쪽으로 한 칸 떨어져 있습니다. `bn_import.current_position`은 지하에 내려가면 `[2401,2400,-1]`, 돌아오면 `[2400,2400,0]`이 됩니다.

[인접 층 연결](crt-core/src/world/bn_save/nearby/floors.rs)은 계단과 사다리의 반대편을 찾고, 연결된 층의 기온·광량과 개체를 복원합니다. 예제의 지하 기온은 −4°C, 주변 광량은 0이며 지상으로 돌아오면 경과 이동 점수는 200입니다.

## 스크롤로 고양이를 불러오기

북쪽 선반에서 고양이 소환 스크롤을 집고 **0 M**으로 배웁니다. 시드 42에서는 첫 두 번의 시전이 실패합니다. 세 번째 시전을 확정하기 전에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item spell_scroll_summon_cats --replay 'w0m.0s.0s.0s' --save cat-v057.json
cargo run --quiet --locked -- --load cat-v057.json --replay '.'
```

재개해 **.** 을 누르면 우호적인 고양이 한 마리가 소환되고 마나는 735가 남습니다. `powers.magic.arcana.summons`에서 고양이의 식별자와 소환 종료 시각을 확인할 수 있습니다.

[시전 검사](crt/tests/checkpoint/powers.rs)에서 살아 있는 소환 개체가 재개 시 중복되지 않는지 확인합니다. 순간이동, 밀치기, 빛과 안개, 전기·산성·냉기 효과도 지도와 전투에 반영합니다.

## 등각 타일로 길 찾기

```sh
cargo run --release --locked --features graphics -- --graphics --campaign --seed 42
```

기본 설정에서 **F6**을 세 번 누르면 `HitButton_iso`로 바뀝니다. 동쪽은 화면 오른쪽 위, 남쪽은 오른쪽 아래입니다.
목적지를 한 번 클릭해 경로를 확인하고 두 번 클릭해 이동하세요. **F5**는 카메라 고정과 추적을 전환합니다. 설정은 다음 실행에도 남습니다.

기존 타일셋 세 개의 설정 번호는 유지했습니다. [설정 검사](crt/src/graphics/settings.rs)에서 배포 타일 아홉 세트의 구성, 실제 그림 파일과 설정을 읽습니다. 창 크기와 확대 배율에 맞춰 클릭 좌표를 변환하며 창 여백은 이동 대상에서 제외합니다.

## 못판을 찾아 해체하기

아래 예제는 생존자 바로 동쪽에 못판이 있는 BN 저장을 사용합니다. **| 6**으로 동쪽 칸을 조사하고 **Y**로 해체 확인 화면을 엽니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/trap/test.sav' --seed 8 --replay '|6y' --save disarm-v059.json
cargo run --quiet --locked -- --load disarm-v059.json --replay '.'
```

해체를 준비하는 동안에는 시간이 흐르지 않습니다. **.** 으로 확정하면 100점을 쓰고 못판 한 개를 회수합니다. `traps.last`에서 결과와 회수 수량을 확인하세요.

BN의 함정 정의 77개를 읽습니다. 시드 42로 지도 5,661개를 생성해 지형 자체에 속한 함정을 제외하고 지도 61개에 함정 389개가 배치됨을 확인했습니다. [배치 검사](crt-core/tests/trap_maps.rs)는 선분과 팔레트, 중첩 지도의 좌표를 확인합니다. 특수 함정의 보조 효과 중 일부와 연쇄 폭발은 단순화했습니다.

## 주변과 몸의 방사선량 측정하기

**#** 으로 날씨 화면을 열고 **G**로 발밑, **S**로 몸과 소지품을 측정합니다. **B**는 체내 선량계를 사용하고 **#** 은 화면을 닫습니다.

```sh
cargo run --quiet --locked -- --campaign --profession hazmat_unit --hazard fd_nuke_gas:2 --replay '..'
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/radiation/#Q1JUIEV4cGxvcmVy.sav' --replay '#g' --save meter-v060.json
cargo run --quiet --locked -- --load meter-v060.json --replay 'sb#'
```

첫 예제에서는 방호복을 입은 대원이 핵가스에 노출됩니다. 다음 두 줄은 휴대 측정기와 체내 선량계가 있는 BN 캐릭터용입니다. 저장할 때 열어 둔 날씨 화면에서 바로 측정을 이어갈 수 있습니다.

휴대 측정은 전지 한 회분과 기본 100점을 쓰며 속도에 따라 시간이 달라집니다. 체내 측정은 시간 경과 없이 100J를 씁니다. [판독 검사](crt-core/tests/radiation.rs)는 구역과 층별 오염도, 물품의 누출과 방호복 착용 여부를 다룹니다. 누적·회복과 장기 후유증은 BN 규칙을 일부만 반영합니다.

## 체내 발전기 돌리기

`--implant-kit`의 전지에서 **0 F**로 일곱 회분을 옮기고 **0 B**로 발전기를 켭니다. 전원을 켠 직후에는 체내 저장 전력이 0J입니다.

```sh
cargo run --quiet --locked -- --campaign --implant-kit --replay '0f*7.0b.' --save implant-v061.json
cargo run --quiet --locked -- --load implant-v061.json --replay '...0b'
```

다시 불러와 3초를 기다리면 첫 1초는 예열에 쓰입니다. 나머지 2초 동안 2,000J를 얻고 체내 연료 다섯 회분이 남습니다.

[장치 검사](crt-core/tests/implants.rs)는 실제 연료량과 발열, 고장 난수, 접고 펼 수 있는 무기와 수술 중 도움을 확인합니다. 내장 칼날·손톱·와이어는 떨어뜨릴 수 있는 물품을 만들지 않습니다. **0 I**와 **0 X**에서 자동수술대가 없으면 수동 수술의 위험을 미리 확인하세요.

## 저장한 인물의 남은 회복 시간 확인하기

첫 명령은 가져온 직후, 두 번째 명령은 한 번 기다린 뒤의 상태를 표시합니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/wounds/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save wounds-v062.json
cargo run --quiet --locked -- --load wounds-v062.json --replay '.'
```

`injuries.parts.arm_l.bleed_seconds`는 왼팔의 남은 출혈 시간입니다. 예제 인물은 넘어진 상태에서 2초를 써서 출혈 시간이 123초에서 121초로 줄어듭니다.

[인물 변환 검사](crt-core/tests/bn_world.rs)는 생존자의 부상·집중도·수련 진척과 물품 손상, 주민의 장비와 생리 수치, 차량 소유와 절도 시각, 몬스터의 속도·우호도·공격 대기 시간을 대조합니다. 변환할 수 없는 효과와 별도 모드의 동작을 모두 복원하지는 않습니다.

## 총성이 무리를 부르는지 비교하기

새 캠페인에서 `--wandering-hordes`를 지정하면 지역 밖의 무리도 소리를 좇아 움직입니다. 기본 설정에서는 꺼져 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --wandering-hordes --ranged-kit glock_19 --replay '~3'
cargo run --quiet --locked -- --campaign --seed 42 --wandering-hordes --ranged-kit glock_19 --replay ':*6.~3' --save noise-v063.json
cargo run --quiet --locked -- --load noise-v063.json --replay '~3'
```

같은 시드에서 첫 번째는 한 시간 조용히 기다리고, 두 번째는 동쪽으로 권총 한 발을 쏜 뒤 같은 시간 동안 기다립니다. 두 번째 결과의 `hordes`에는 남쪽 `[0,1]`에서 들려온 소문이 표시됩니다. 한 시간 더 기다리면 유입이 이어집니다.

새 캠페인에서는 도시 아래 하수도와 간선 도로 아래 지하철에도 무리가 돌아다닙니다. 같은 층의 소리를 따라가고, 그 층에 있을 때 나타납니다. 지역 지도에는 표시되지 않습니다.

[무리 검사](crt-core/src/world/lifecycle/migration/hordes/tests.rs)는 150초 주기의 이동, 지형과 소리, 유입과 지역 재방문, 사망과 부활을 확인합니다. 예제의 초기 124마리 중 한 시간 뒤 4마리, 두 시간 뒤 31마리가 지역에 들어옵니다. 소문은 위치를 대략적으로만 알려 주며 화면 밖 무리의 정확한 수는 숨깁니다.

웨이브 1의 [지하 무리](crt-core/src/world/lifecycle/migration/hordes/underground.rs)는 하수도(z -1)와 지하철(z -2)의 무리를 따로 저장하고 별도 난수열을 씁니다. 지상 무리의 난수 순서는 그대로입니다. 뚫린 지역만 지나며 암반은 돌아갑니다.

BN 월드를 가져올 때는 오버맵에 저장된 [무리](crt-core/src/world/bn_save/nearby/hordes.rs)도 읽습니다. 저장된 구획에 있는 `horde` 그룹만 가져오고, 구획 밖 그룹과 일반 그룹은 건너뜁니다. 그룹 이름, 구획 위치, 규모, 목표와 관심도를 `hordes`에 남깁니다. 규모는 개체를 직접 저장한 그룹이면 그 수이고, 아니면 BN의 `population`입니다. `population`은 무리가 쓰는 예산이므로 나타나는 수와 다를 수 있습니다. [BN 캡처](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/tests/rusty_twilight/horde_test.cpp)에서 `GROUP_ZOMBIE` 12는 5마리, `GROUP_BEE` 10은 5마리였습니다. 개체를 저장한 그룹은 그 개체만 만들고 `population`은 무시하므로 같은 개체가 두 번 나타나지 않습니다. 이미 나타나 그룹이 비워진 저장은 몬스터를 더하지 않습니다. 몬스터는 그 구획의 빈 칸에 무작위로 놓이고, 칸이 없으면 놓지 않습니다. 원본의 목표 지점으로 걸어가는 동작은 아직 옮기지 않았습니다. 이 규칙은 `gates::B_OVERMAP_HORDES` 이후의 가져오기에만 적용되고, 무리가 없는 저장은 달라지지 않습니다. [가져오기 시험](crt-core/tests/bn_world/native_hordes.rs)과 [원본 대조](scripts/native_cases/overmap_horde.py)가 이를 확인합니다.

## 주민의 여러 의뢰 중 하나를 완료하기

이 예에서는 부관 배지를 들고 있으며 같은 주민에게 진행 중인 의뢰 둘과 새 제안 하나가 있습니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/badge/#Q1JUIEV4cGxvcmVy.sav' --replay '."n' --save badge-v064.json
cargo run --quiet --locked -- --load badge-v064.json --replay 'c.'
```

**"** 로 대화를 열고 **N**으로 다음 의뢰를 봅니다. 선택한 배지 의뢰를 **C**와 **.** 으로 완료하면 주민의 외상 장부가 갱신됩니다. 다른 의뢰는 진행 중으로 남습니다.

[의뢰 기록](crt-core/src/world/bn_save/nearby/journal.rs)은 BN 의뢰 번호로 진행·완료·실패 기록과 제안을 구분합니다. 예제의 3번 의뢰를 마치면 주민의 장부는 154,830이 됩니다. 같은 보상은 두 번 받을 수 없습니다.

## 마나 결정과 피로 효과 확인하기

`--magical-nights`로 시작해 두루마리를 주운 뒤 **0 M**으로 주문을 배웁니다. 아래 예제는 첫 시전에 실패한 뒤 두 번째 시전 직전에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --freeform --intelligence 20 --shelter-item spell_scroll_crystallize_mana --replay 'w0m.0s.0s' --save crystal-v065.json
cargo run --quiet --locked -- --load crystal-v065.json --replay '.'
```

시전을 확정하면 소지품에 `crystallized_mana` 한 회분이 생깁니다. `powers.magic.effects`에는 `mana_fatigue`가 60초 동안 남습니다.

[주문 효과 검사](crt-core/tests/spell_effects.rs)는 물품 생성, 분신 소환, 지혈 보호와 연쇄 효과를 확인합니다. 기본 데이터와 Magical Nights의 주문 폴더만 합치면 288개 중 180개를 처리합니다. 웨이브 1부터는 184개입니다. 더해진 네 개는 교재나 교사에게 배울 수 없고 BN 캐릭터의 주문책으로 가져옵니다. 이전 캠페인의 180개 중 Magical Nights 고유 주문은 179개 중 158개이며, 교재로 배울 수 있는 주문은 122개입니다.

## 연결된 배터리의 잔량 확인하기

`demo/circuit/` 예제에서는 서쪽 건물과 지하가 배선으로 연결되어 있습니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/circuit/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save grid-v066.json
cargo run --quiet --locked -- --load grid-v066.json --replay '.|w*4'
```

첫 결과의 `network.members`에는 연결된 세 구역이 나옵니다. **| W**로 배선 메뉴를 열어 `*4`로 서쪽을 고르면 현재 연결 상태를 확인할 수 있습니다. 전선이 이어지지 않은 북쪽 배터리는 합계에서 빠집니다.

[전력망](crt-core/src/world/settlement/network.rs)은 배터리별 좌표와 잔량을 보존합니다. 예제에서 서쪽 두 배터리의 211kJ, 734kJ와 지하 133kJ가 합계 1,078kJ를 이룹니다. 북쪽 517kJ는 독립적입니다. 배선을 끊어도 각 배터리의 잔량은 그대로입니다.

## 눈보라 속에서 방한화의 효과 보기

겨울 새벽에 방한화 한 켤레를 챙겨 **; 12 E**로 신습니다. **~ 2**로 5분을 기다리고 **#** 로 날씨와 체온을 봅니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --start-day 95 --start-hour 2 --shelter-item boots_winter --replay 'w;12e~2#' --save boots-v067.json
cargo run --quiet --locked -- --load boots-v067.json --replay '#~2#'
```

예제에서는 지붕 아래에서 양발은 37.96°C, 맨손은 35.98°C입니다. 다시 5분을 기다린 뒤 `exposure.parts`에서 부위별 온도와 젖은 정도를 비교하세요.

[체온 검사](crt-core/tests/thermal.rs)는 몸통과 머리, 입, 양팔·다리·손·발을 따로 살핍니다. 옷의 보온·방풍·방수, 풍속, 수온과 활동을 반영해 분 단위로 온도를 근사합니다. `centi_c`의 단위는 0.01°C입니다.

## 자전거 바퀴가 못판을 밟았을 때

`demo/wheel/test.sav`는 자전거의 앞바퀴가 다음 칸에서 못판을 밟도록 배치한 BN 월드의 예입니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/wheel/test.sav' --seed 8 --replay '$b$ew' --save wheel-v068.json
cargo run --quiet --locked -- --load wheel-v068.json --replay ''
```

탑승해 동쪽으로 한 칸 진행하면 바퀴의 내구도가 40에서 0으로 떨어지고 자전거가 멈춥니다. 재개한 뒤 `wheel_hit`와 `vehicles`에서 바퀴와 짐을 확인하세요.

[바퀴 검사](crt-core/src/world/vehicles/hazards/tests.rs)는 앞바퀴와 뒷바퀴를 따로 추적하고 경계를 넘을 때도 실제 접촉 위치에서 함정을 발동합니다. 지뢰는 운전자와 부품의 위치를 기준으로 폭발 피해를 계산합니다.

## 밀봉된 우유를 열고 다시 저장하기

`demo/pantry/`의 BN 월드에는 상한 사과와 병에 든 우유, 밀봉 우유가 있습니다. 첫 결과에서 `item_instances`의 `jar_glass_sealed` 번호를 찾으세요. 이 예제의 번호는 11입니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/pantry/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save milk-v069.json
cargo run --quiet --locked -- --load milk-v069.json --replay '.;11!'
```

우유를 한 번 마시면 밀봉 용기가 일반 유리병으로 바뀝니다. 병과 우유의 개별 번호는 각각 그대로이고 우유 한 회분이 남습니다.

[원본 물품 검사](crt/tests/checkpoint/compatibility.rs)는 불러온 시점의 사과 579,600초, 병 우유 79,200초, 밀봉 우유 25,200초를 구분합니다. 원본 도구에서 빠진 잔량은 0입니다. 새 도구의 기본 충전량을 넣지 않습니다. 작동 중인 폭발물은 저장에 남은 신관 시간으로 가져옵니다. CRT에 효과가 없는 가스, 화염, 섬광 수류탄은 터지지 않는 물건으로 가져오고 종류마다 알립니다.

## 카포에라 쓸어차기 조건 확인하기

피난소에서 교본을 챙기고 칼을 수납한 뒤 카포에라를 익힙니다. 한 걸음 이동하면 300 이동력 동안 쓸어차기를 쓸 수 있습니다. 예제는 기술 번호를 입력한 직후에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --freeform --skill unarmed:5 --shelter-item manual_capoeira --replay 'w;21e@m.@s2.s@t3' --save sweep-v070.json
cargo run --quiet --locked -- --load sweep-v070.json --replay '....' --save wait-v070.json
cargo run --quiet --locked -- --load wait-v070.json --replay 'w@t'
```

첫 재개에서 선택을 확정하고 세 번 기다리면 효과가 끝납니다. 선택한 기술은 그대로 남습니다. 한 걸음 이동해 **@ T**를 열면 다시 활성화됩니다.

[무술 검사](crt/tests/checkpoint/tactics.rs)는 지정한 기술과 현재 사용 가능한 기술을 나누어 확인합니다. `tactics.selected_technique`에는 선택이 남고, `tactics.technique`에는 현재 조건을 만족하는 선택만 나옵니다.

## 순간이동 앵커 설치하기

`--lua-mods`에 허용할 모드만 지정합니다. 아래 예에서는 순간이동과 부활 모드를 허용합니다. **0 U**에서 진열대의 첫 번째 앵커를 선택하고 재개한 뒤 현재 칸에 설치합니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --seed 42 --lua-mods teleportation_tech,resurrection_tech --shelter-item teleporter_anchor_undeployed --replay '0u1' --save anchor-v071.json
cargo run --quiet --locked --features lua -- --load anchor-v071.json --lua-mods teleportation_tech,resurrection_tech --replay '.'
```

다른 지역이나 층에서도 조종기로 이 앵커를 찾을 수 있습니다. 기본 설정에서 충전소는 시간당 1씩 충전되며 같은 구역의 전력망에서 1,000kJ씩 추가로 충전할 수 있습니다. 이동하려면 충전량이 이동 거리보다 커야 합니다.

[장치 검사](crt-core/tests/lua_devices.rs)는 대피소와 지하의 거리, 지도 경계를 넘는 부활, 충전량 보존과 막힌 도착지의 취소를 확인합니다. 순간이동은 지정된 앵커의 실제 칸에 도착합니다. [스마트홈 검사](crt-core/tests/lua_remote.rs)는 원격 조작 시 등록한 집의 전력만 소모하는지 확인합니다.

## 정찰병의 승급 조건 확인하기

원본 `rpg_system`은 비활성 모드입니다. **0 U**로 직업 메뉴를 열어 정찰병을 선택한 뒤 관리 화면으로 돌아갑니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.1.4.0u1.1.' --save scout-v072.json
cargo run --quiet --locked --features lua -- --load scout-v072.json --lua-mods rpg_system --replay '1.'
```

레인저와 장인의 요구 조건이 표시됩니다. 이 예제에서는 레벨이 부족해 레인저가 될 수 없습니다. 거절된 선택에는 시간이 들지 않습니다. 세 번째 항목으로 직업을 포기하면 72시간 동안 약해집니다.

[직업 검사](crt-core/tests/lua_rpg.rs)는 기본 직업 네 가지와 상위 직업 여덟 가지, 동료의 경험치와 직업 포기 후 `damaged_soul`을 확인합니다. 같은 지역의 살아 있는 동료는 처치 경험치의 절반을 받습니다. 절반 단위도 저장되며 동료가 얻은 물리 단말기는 동료의 소지품으로 남습니다.

## 못판을 설치한 뒤 해체하기

북쪽 진열대에서 못판 두 개를 줍습니다. **| 2 O**로 남쪽 칸의 설치 도구를 열고 **J**로 두 번째 못판을 고릅니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item board_trap --replay 'w|2oj' --save board-v073.json
cargo run --quiet --locked -- --load board-v073.json --replay '.|2y.'
```

**.** 으로 설치한 뒤 **| 2 Y .** 으로 해체합니다. 350 이동력이 지나고 남쪽 칸에는 회수한 못판이 남습니다. 설치나 해체 메뉴에서 **5**로 발밑을 지정할 수도 있습니다.

[설치 검사](crt/src/tests/traps.rs)는 도구 하나만 소모하는지, 발밑의 깔개와 매설할 곰덫, 미발견 지뢰와 회전 칼날의 범위를 확인합니다. 숨은 함정이 먼저 발동하면 설치하려던 도구는 소모되지 않습니다.

## 카포에라 기술을 자동으로 고르기

교본을 읽고 이동한 뒤 **@ T K**로 자동 선택 행을 가리킵니다. **.** 으로 확정한 뒤 적에게 다가갑니다.

```sh
cargo run --quiet --locked -- --campaign --freeform --skill unarmed:5 --shelter-item manual_capoeira --replay 'w;21e@m.@s2.s@tk' --save auto-v074.json
cargo run --quiet --locked -- --load auto-v074.json --replay '.g>>'
```

재개 후 공격 결과의 `combat_report.attacks`에서 선택된 기술을 볼 수 있습니다. **@ T 1 .** 으로 기본 공격을 선택하면 자동 선택이 꺼집니다.

[자동 무술 검사](crt/tests/checkpoint/tactics.rs)는 반격, 치명타, 빗나감 회복과 공격의 비용을 확인합니다. 37개 유파와 실물 무기가 참조하는 고유 기술 173개 중 167개의 조건을 판정합니다. 방어용 표식 세 개, 디버그 기술 두 개, 원본 반격 조건과 모순되는 기술 한 개는 자동 후보에서 빠집니다.

## 산성 액체 위에서 부식 확인하기

산성 액체 위에서 한 턴을 기다린 뒤 **#**으로 날씨 화면을 엽니다. 예제에서는 왼발과 오른발에 각각 2초의 부식이 남습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --hazard fd_acid:1 --replay '.#' --save acid-v075.json
cargo run --quiet --locked -- --load acid-v075.json --replay '#.#'
```

재개한 뒤 **#**으로 화면을 닫고 한 번 더 기다립니다. 다시 **#**을 누르면 두 발의 부식 시간이 각각 3초로 늘어납니다. 명령행 결과에서는 `field_exposure`와 `corrosion`을 확인하세요.

[유해 필드 검사](crt-core/tests/hazard_fields.rs)는 자세와 방호구, 방독면 필터, 지붕과 벽에 따른 차폐, 몬스터의 재질과 회피 경로를 대조합니다. 화염의 복사열은 부위별 체온에 반영합니다. 물에서 전기가 빨리 사라지는 규칙은 떠난 지도에도 적용합니다. [균류 감염](#균류-감염-확인과-치료)은 경과 시간과 재노출에 따라 증상이 달라집니다.

## 해치에서 아군 맨핵 꺼내기

아래 예제는 동쪽에 맨핵 해치를 설치할 수 있는 BN 저장을 사용합니다. **| 6 O**로 동쪽을 지정한 채 저장합니다.

```sh
cargo run --quiet --locked --features bn-sqlite,lua -- --import-bn-world 'demo/hatch/test.sav' --seed 8 --lua-mods bn --replay '|6o' --save hatch-v076.json
cargo run --quiet --locked --features lua -- --load hatch-v076.json --lua-mods bn --replay '.d'
```

재개한 뒤 **.** 으로 설치를 확정하고 **D**로 동쪽에 들어갑니다. 해치가 사라지고 가까운 빈 칸에 아군 맨핵이 나옵니다. 신뢰하는 데이터에만 `--lua-mods bn`을 사용하세요. 다시 열 때도 같은 승인이 필요합니다.

[함정 효과](crt-core/src/world/traps/tests/utilities.rs)에는 순간이동 패드, 침구, 깔때기와 장치가 포함됩니다. 설치 도구 34종 중 31종은 기본으로 쓸 수 있습니다. 나머지 3종은 `--features lua`와 `--lua-mods bn`을 지정해 원본 `data/json/lua/traps.lua` 실행을 승인해야 합니다. 테슬라 장치는 연결된 전력망에서 100kJ를 씁니다. 스프링클러는 같은 층의 같은 24×24 구역에 있는 배관 물탱크를 씁니다. 깔때기는 현재 지도에서만 비를 모읍니다.

## 마법사의 마나 상한 비교하기

`--magical-nights`로 마법을 켜고 `rpg_system`의 직업 메뉴에서 마법사를 고릅니다. `powers.magic`에 마나 1,000과 상한 2,000이 표시됩니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --magical-nights --lua-mods rpg_system --replay '0u1.1.2.' --save mage-v077.json
cargo run --quiet --locked --features lua -- --load mage-v077.json --lua-mods rpg_system --replay '0u1.1.3.'
```

재개한 뒤 직업을 포기하면 남은 마나와 상한이 모두 600이 됩니다. 직업을 선택해도 늘어난 최대치만큼 마나가 즉시 채워지지는 않습니다.

[직업별 검사](crt-core/tests/lua_rpg/traits.rs)는 직업과 일반 변이의 합산, 수호자의 방어, 암살자의 감각, 학자의 독서 시간과 장인의 제작 속도를 비교합니다. 직업이 바뀌어도 이미 마친 공부와 제작 작업량은 보존됩니다. 장인의 기술 보정은 제작 화면에 표시되며 새 캠페인의 제작 성공 판정에 주사위를 더합니다. v0.208.0까지의 캠페인에는 성공 판정이 없습니다.

## 첫 특성을 선택하고 초기화하기

처음에는 특성 한 개를 고를 수 있고 5레벨마다 한 칸이 더 열립니다. 아래 예제는 **0 U**에서 단말기를 열고 8번 `Efficient Metabolism`을 고릅니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.2.8.' --save trait-v078.json
cargo run --quiet --locked --features lua -- --load trait-v078.json --lua-mods rpg_system --replay '0u1.2.28.'
```

재개하면 28번으로 모든 특성을 초기화합니다. 빈 한 칸을 다시 쓸 수 있지만 72시간 동안 `damaged_soul`의 영향을 받습니다. 목록을 구경하거나 조건에 맞지 않는 항목을 고르면 시간이 지나지 않습니다.

[특성 선택 검사](crt-core/tests/lua_rpg/selection.rs)는 원본 특성 27종과 선택할 때의 능력치·레벨·직업, 5분마다 적용하는 전력·건강·방사선 효과를 확인합니다. 열과 산 피해를 줄이는 특성은 피복과 별도로 적용됩니다. 침구의 수면 부족 완화와 특성에 따른 피로 회복도 구분합니다. 체온은 1분마다 보정하고 건강 보너스는 소수점 아래 두 자리까지 누적합니다. 손을 하나만 쓰는 무장 무술의 빈손 판정은 아직 구분하지 않습니다.

## 순간이동 조종기의 충전 설정 바꾸기

**0 U**로 조종기를 열고 6번 설정에서 시간당 자연 충전량을 선택합니다. 아래 예제는 배율을 고르기 직전에 저장합니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --seed 42 --lua-mods teleportation_tech --shelter-item teleporter_controller --replay '0u1.6.1.' --save rates-v079.json
cargo run --quiet --locked --features lua -- --load rates-v079.json --lua-mods teleportation_tech --replay '3.0u1.6.2.2.0u1.5.'
```

재개하면 자연 충전량을 두 배로, 전력망 단가를 절반으로 바꿉니다. 5번 안내에 시간당 2회분과 회당 500kJ가 표시됩니다. **J**와 **K**로 본문을 읽고 **.** 으로 닫습니다. 4번은 같은 구역의 충전소나 앵커를 회수합니다.

[조종기 검사](crt-core/tests/lua_devices.rs)는 요금을 변경하기 전까지의 충전량, 다른 지역의 충전소와 회수한 장치의 위치를 확인합니다. 설정과 안내에는 이동력이나 배터리를 쓰지 않습니다. 원본 안내문은 영어로 나옵니다. 전력 요금은 정수 kJ와 결제 범위 안에서만 변경할 수 있습니다.

## 겨울 피난소에서 사과 보관하기

겨울에 시작해 5분 기다리고 주변 물품에서 사과를 찾습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --start-day 105 --replay '~2,/apple.' --save cold-v080.json
cargo run --quiet --locked -- --load cold-v080.json --replay '!'
```

`item_instances`의 16번 사과는 영하 19도에서 부패가 멈춥니다. `food.temperature.rot_per_hour`는 0이고 남은 시간은 `null`입니다. 재개한 뒤 **!** 로 먹으면 위에 95kcal가 들어갑니다.

[식품 온도 검사](crt-core/tests/food_temperature.rs)는 기온, 지하 저장고, 가동 중인 냉장·냉동 가구, 전기료 미납과 다른 지역의 식품을 확인합니다. 원본의 시간당 부패량 계산과 −30~80°C를 0.001°C 간격으로 비교했습니다. 밀봉 식품은 개봉 전까지 기존 부패량을 유지합니다. 혼합한 액체는 회분 수로 가중평균합니다. CRT는 실제로 진행한 시간마다 부패량을 누적합니다. 새 캠페인에서는 [시체의 부패](#시체의-부패와-부활-확인하기)에도 같은 온도표를 사용합니다. 원본의 초기 무작위 편차는 적용하지 않습니다.

## RPG 레벨 보정 바꾸기

**0 U**로 단말기를 열고 도움말에서 레벨 보정 메뉴를 고릅니다. 첫 명령은 100%가 선택된 화면을 저장합니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.3.2.' --save scale-v081.json
cargo run --quiet --locked --features lua -- --load scale-v081.json --lua-mods rpg_system --replay '2.0u1.3.2.' --save half-v081.json
cargo run --quiet --locked --features lua -- --load half-v081.json --lua-mods rpg_system --replay '1.'
```

재개해 50%로 낮추면 `lua_rpg.level_scaling`이 50이 되고 체크 표시가 두 번째 줄로 이동합니다. 다음에는 0%로 낮춥니다. 변경할 때마다 이동력 100을 씁니다. 경험치, 이미 선택한 직업과 특성은 유지됩니다.

[레벨 보정 검사](crt-core/tests/lua_rpg/scaling.rs)는 원본 Lua의 속도와 능력치, 5분 회복량과 흡혈을 비교합니다. 승급과 특성 선택 당시의 능력치와 배율을 따로 기록합니다. 보정으로 마나 상한이 낮아지면 현재 마나를 제한합니다. 다시 올려도 사용한 마나는 채워지지 않습니다. 이전 저장은 기존 메뉴와 100% 보정을 유지합니다.

## 우물에서 물을 긷고 정수하기

시드 24에서 58번 병의 물을 한 잔 마시고 서쪽 펌프에서 다시 채웁니다. 거점 메뉴의 **F**는 물을 긷기 전에 오염 확률과 소요 시간을 표시합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 24 --shelter-item pur_tablets --replay 'aeddvawssssssssssssss;58!|4f.;58' --save pump-v082.json
cargo run --quiet --locked -- --load pump-v082.json --replay 'y' --save clean-v082.json
```

첫 명령은 오염도 4인 물 두 잔이 담긴 병을 선택한 채 저장합니다. 재개한 뒤 물품 화면에서 **Y**를 누르면 12번 묶음에서 정수제 한 알과 이동력 207을 씁니다. 59번 액체 500ml가 깨끗한 물로 바뀝니다. `water_clean` 제작법으로 끓일 수도 있습니다.

[수질 검사](crt-core/tests/water_sources.rs)는 물을 긷는 순간에만 오염을 판정하는지 확인합니다. 얕은 고인 물과 펌프는 1/3, 깊은 고인 물은 1/4, 얕은 흐르는 물은 1/10, 깊은 흐르는 물은 1/20입니다. 일반 용기끼리 물을 섞을 때는 높은 오염도를 적용합니다. [차량 탱크 이송](#차량-탱크에-액체-넣고-꺼내기)에서는 BN의 탱크 이송 규칙에 따라 받는 쪽에 이미 들어 있는 물의 오염도를 유지합니다. 오염된 물을 마시면 오염도 1당 식중독이 30분씩 생기고 급성 중독도 발생할 수 있습니다. 소금물과 하수는 마시거나 이 방법으로 정수할 수 없습니다. v0.81.0까지의 캠페인은 재저장해도 기존 수질 규칙을 유지합니다.

## 중단된 수리를 마치고 옷 분해하기

가까운 물건은 **,**, 소지품은 **;**에서 선택한 뒤 **M**으로 수리합니다. 첫 명령에서 위협이 다가오면 2번 방망이의 수리가 중단됩니다. 같은 장소에서 같은 도구와 방망이로 남은 작업을 마치세요.

```sh
cargo run --quiet --locked -- --campaign --weapon-wear always --replay 'aeddva ssssssswwwwww;2m' --save bench-v083.json
cargo run --quiet --locked -- --load bench-v083.json --replay ';2m;2m;2m'
cargo run --quiet --locked -- --campaign --replay '+/loincloth..' --save cloth-v083.json
cargo run --quiet --locked -- --load cloth-v083.json --replay ',100z'
```

수리에 필요한 이동력 1,000 중 처음 94만 쓴 상태로 저장됩니다. 이어서 세 번 더 작업하면 키트 충전량이 50에서 45로 줄고 방망이 손상은 2로 유지됩니다. 이때 나무 조각은 쓰지 않습니다. 다음 예제에서 만든 옷은 `craft_report.produced`의 100번입니다. **Z**로 분해하면 천 조각 네 개가 각각 새 번호로 돌아옵니다.

[수리와 재료 회수 검사](crt-core/tests/crafting/workshop.rs)는 수리 성공·변화 없음·추가 손상·파손, 재료 선택과 분해 손실을 대조합니다. 민첩 8로 손상 2인 방망이를 수리할 때 제작 기술 0이면 성공 0%, 추가 손상 5.4%입니다. 기술 6이면 각각 18%, 0%입니다. CRT는 별도의 난수열을 사용합니다. 수리 재료는 성공할 때만 차감합니다. 충전량으로 세는 제품과 한 번에 여러 개가 나오는 제작법은 개별 재료 이력을 저장하지 않습니다. 옷의 [보강과 맞춤](#옷-한-벌만-몸에-맞추기)과 [재료별 부패량](#고기를-익힌-뒤-신선도-확인하기)은 별도 기록으로 보존합니다. 총기는 [부착물 조작](#권총에-조준기-달기)을 사용합니다. v0.82.0까지의 저장은 기존 수리와 분해 규칙을 유지합니다.

## 거미줄에서 벗어나기

시드 9에서 강도 3인 거미줄에 걸린 상태로 시작합니다. **.**으로 한 번 벗어나려 한 뒤 **@**로 전술 화면을 열고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 9 --hazard fd_web:3 --replay '.@' --save silk-v084.json
cargo run --quiet --locked -- --load silk-v084.json --replay 'g'
```

처음에는 거미줄이 바닥에서 사라지고 속도가 30 낮아집니다. 이동력 143을 쓴 뒤에도 몸에 거미줄이 남아 있습니다. 재개한 뒤 **G**로 벗어나면 총 286을 쓴 상태로 같은 칸에 서 있습니다.

[거미줄 접촉 검사](crt-core/tests/hazard_fields.rs)는 별도의 탈출 난수열, 면역, 몬스터의 이동과 차량의 좌석을 확인합니다. 얽힘의 강도에 따라 속도가 20·25·30 낮아집니다. 이동, 대기 또는 **@ G**로 한 차례 탈출을 시도합니다. `WEB_WEAVER`로 방금 만든 거미줄은 다시 밟을 때까지 바닥에 남습니다. v0.83.0까지의 저장은 이전 필드 규칙을 따릅니다. 주민은 [동료의 얽힘](#거미줄에-걸린-동료-살피기) 규칙을 사용합니다. 말에 탄 채 거미줄에 걸리면 [말이 벗어나야 합니다](#말을-타고-거미줄-빠져나가기).

## 실명과 거미줄이 남은 생존자 불러오기

앞에서 생성한 `demo/effects/test.sav`에 거미줄에 걸린 생존자와 좀비가 있습니다. 이동력 200만큼 실명한 상태로 시작합니다.

```sh
cargo run --quiet --locked -- --import-bn-world 'demo/effects/test.sav' --seed 9 --replay '' --save effects-v085.json
cargo run --quiet --locked -- --load effects-v085.json --replay '.' --save blink-v085.json
cargo run --quiet --locked -- --load blink-v085.json --replay '.'
```

한 번 기다리면 생존자는 거미줄을 벗어나고 실명은 46만큼 남습니다. 다시 불러와 한 번 더 기다리면 제자리에서 시야가 돌아옵니다. 옆 좀비는 여전히 거미줄에 묶여 있습니다. **@**에서 남은 실명과 투명화 시간을 확인하세요.

[BN 월드 검사](crt-core/tests/bn_world.rs)는 생존자와 몬스터가 이미 걸린 거미줄, 실명의 남은 시간과 다른 층의 상태를 대조합니다. 생존자의 투명화와 부위별 부식, 곰팡이 감염도 읽습니다. 부식 강도는 남은 시간으로 다시 계산합니다. 균류 감염은 원본이 기록한 강도와 진행 시간부터 이어집니다. 불러올 수 없는 효과는 `bn_import.warnings`에 표시합니다.

예제 전체를 검사하려면 저장소 최상위에서 다음 명령을 실행하세요. [검사 스크립트](scripts/import-smoke.py)는 임시 폴더를 만들고 원본을 숨긴 채 이어서 플레이합니다. 결과와 저장 파일을 연속 실행과 대조하고 Lua 모드를 허용하지 않았을 때 저장 파일이 보호되는지 확인합니다.

```sh
cargo build --release --locked --features lua
python3 crates/scripts/import-smoke.py
```

## 푸드트럭에 사과 싣기

앞에서 생성한 `demo/food_truck/test.sav`에서 시작합니다. **$**로 차량 화면을 열고 **K**로 냉동고를 켭니다. **O**로 물건을 고르고 **<** 또는 **>**로 적재칸을 바꿀 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world 'demo/food_truck/test.sav' --seed 42 --replay '$k$o1>>' --save cooler-v086.json
cargo run --quiet --locked -- --load cooler-v086.json --replay '.~2$t' --save cargo-v086.json
cargo run --quiet --locked -- --load cargo-v086.json --replay 'gk$y'
```

첫 명령은 두 번째 적재칸을 선택한 채 저장합니다. 다시 불러와 사과를 싣고 5분 뒤 **T**로 꺼내기 목록을 엽니다. 일반 바구니의 사과는 171초, 냉장고에서는 62초만큼 부패했습니다. 냉동고의 사과는 그대로입니다. 마지막 명령은 **G**로 돌아가 **K**와 **Y**로 냉동고와 냉장고를 끕니다.

[차량 냉장 검사](crt-core/tests/vehicle_refrigeration.rs)는 작은 장치 75L와 대형 200L의 적재 한도, 분리·파손과 정전을 확인합니다. 작은 냉장고와 냉동고는 각각 30W와 45W, 대형은 60W와 90W입니다. 같은 종류의 정상 부품을 한꺼번에 전환하거나 [한 대씩 선택](#냉장고-한-대만-켜기)할 수 있습니다. 식품 보관 온도는 냉장 2°C, 냉동 −5°C를 넘지 않습니다. 전력이 소진되면 정전 이후에만 일반 온도를 적용합니다. 조명과 같은 전지를 쓰며 발전기와 태양광을 반영합니다. [차량 간 전력 연결](#차량-두-대의-전지-연결하기)로 다른 차량의 전력을 쓸 수 있습니다.

예제는 구동계가 없는 간이 차체입니다. 화면에는 전체 부품 번호를 1부터 표시합니다. JSON의 `cargo_parts`와 `cooling_parts`는 0부터 세는 전체 부품 번호, `vehicle.hold`는 적재칸만 0부터 세는 순번입니다. v0.85.0까지의 저장은 종전의 적재 한도와 온도 규칙을 유지합니다.

## 옷 한 벌만 몸에 맞추기

**,** 또는 **;**로 물품 목록을 열고 옷 번호를 고릅니다. **M**은 손상이 있으면 수선하고, 치수를 조절할 수 있으면 맞추고, 그다음 보강을 시도합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 61 --shelter-item loincloth --replay ',12' --save sewing-v087.json
cargo run --quiet --locked -- --load sewing-v087.json --replay 'm' --save fitted-v087.json
cargo run --quiet --locked -- --load fitted-v087.json --replay ''
```

시드 61에서는 천 조각 하나와 실 한 번 분량을 써서 12번 옷만 맞춥니다. 13번 옷은 원래 치수를 유지합니다. 새로 만든 일반 맞춤형 의류는 이미 몸에 맞으므로 손상되지 않았다면 바로 보강할 수 있습니다.

[재봉 검사](crt-core/tests/crafting/tailoring.rs)는 실제 장비 번호, 중단한 작업의 남은 시간과 재료를 대조합니다. 후드티의 부담은 맞춤 전 12에서 6으로 줄어듭니다. 보강하면 원단의 타격 저항은 3에서 4로 오르고 착용자에게 적용되는 방호력은 3으로 유지됩니다. 옷이 마모되면 보강이 먼저 사라집니다. `NO_RESIZE` 제작과 분해 시 기존 옷의 치수를 이어받는 경우도 구분합니다. [작은 체격을 위한 치수](#작은-체격에-맞춰-옷-줄이기)는 조절할 수 있습니다. 추가 개선 없이 연습만 하는 단계는 지원하지 않습니다.

## 진압 방패로 공격 막기

새 캠페인에서 **;**로 착용한 방패를 고르면 몸통과 다리에 날아오는 투사체를 막을 확률이 보입니다. **[**와 **]**로 왼팔과 오른팔 사이에서 옮깁니다. 피격 직후 **?**로 전투 기록을 열어 방어량과 장비 손상을 확인하세요.

첫 명령은 대피소에서 진압 방패 두 개를 주워 12번을 착용합니다. 나머지 세 명령은 앞에서 생성한 `demo/shield/test.sav`에서 좀비의 공격을 세 차례 받습니다.

```sh
cargo run --quiet --locked -- --campaign --shelter-item shield_riot --seed 42 --replay 'w;12e;12'
cargo run --quiet --locked -- --import-bn-world 'demo/shield/test.sav' --seed 42 --weapon-wear always --replay '.' --save shield-v088.json
cargo run --quiet --locked -- --load shield-v088.json --replay ';4e.' --save parry-v088.json
cargo run --quiet --locked -- --load parry-v088.json --replay '.'
```

BN에서 오른팔에 착용한 1번 방패의 손상은 2로 시작합니다. 첫 타격에서 몸통 피해 5를 모두 막습니다. 두 번째 타격 전에 4번 양손 곤봉을 들려고 하면 방패 때문에 거부되고 시간은 흐르지 않습니다. 세 번째 타격에서 방패가 부서져도 3번 예비품은 손상되지 않습니다.

[방어 판정](crt-core/src/world/martial/blocking.rs)은 [BN 방패 24종](../data/json/items/armor/shields.json)과 [양팔 보호대 13종](../data/json/items/armor/arms_armor.json), 방어 기술이 있는 주무기를 비교합니다. 주무기 이상의 방어 보너스를 가진 착용품 가운데 가장 바깥쪽 장비를 우선하고, 같은 층에서는 나중에 착용한 장비를 고릅니다. 방패 쪽 팔이 골절됐거나 체력이 최대치의 8분의 1 이하면 주무기로 대신 막을 수 있습니다. 투사체를 막으려면 방어 기술이 있는 착용품이 선택돼야 합니다. 각목 팔 보호대는 양팔 중 한 팔만 쓸 수 있어도 몸통 52%, 다리 18% 확률로 막습니다. 키틴 팔 보호대는 근접 공격만 막습니다. 진압 방패는 몸통 90%, 다리 75%입니다. 이미 방패가 덮고 있는 팔에는 별도 투사체 판정을 하지 않습니다.

일반 근접 공격은 피격 효과를 먼저 발동합니다. 고정 방어량을 타격·절단·찌르기 피해에 나눠 쓰고 남은 피해에 힘과 숙련도를 반영합니다. 맨손으로 막으면 가능한 부위 중 체력이 가장 높은 팔다리로 타격이 옮겨 갑니다. 태권도는 맨손 기술 3부터 다리로도 막습니다. 반격으로 적이 죽어도 이미 명중한 공격은 처리합니다. 물기나 전기 충격처럼 직접 피해를 주는 특수 공격에는 이 규칙이 적용되지 않습니다.

장비를 줍기 전에 `--combat --item-info`로 조회할 수 있습니다. `campaign_block`은 방어 보너스와 착용 여부, 몸통과 다리의 투사체 방어 확률을 보여 줍니다. 실제 행동에서는 팔 부상과 다른 착용품 때문에 `equipment.block`에 다른 물건이 선택될 수 있습니다.

```sh
cargo run --quiet --locked -- --combat --item-info shield_riot
cargo run --quiet --locked -- --combat --item-info 2byarm_guard
```

`combat_report.attacks[].block`에는 방어한 물품 번호, BN 종류, 직접 가로막았는지와 방어량이 남습니다. 두 번째 공격은 오른팔로 받아넘겨 4를 막고, 팔을 덮는 방어구가 1을 더 막습니다. `--weapon-wear always`는 공격을 막을 때마다 마모를 일으켜 파손을 재현하는 설정입니다. 기본 설정에서는 재질과 숙련도에 따라 마모를 판정합니다. 일반 피복에 의한 방어구 마모는 별도로 판정합니다. [회귀 검사](crt-core/src/world/martial/blocking/tests.rs)는 방패의 마지막 방어와 저장 후 다음 공격을 대조합니다. v0.87.0까지의 캠페인은 저장할 당시의 방어 규칙을 유지합니다.

## 거미줄에 걸린 동료 살피기

**"**로 대화 상대를 고르거나 **@**로 위협을 확인하면 동료의 얽힘 강도가 보입니다. 동료가 빠져나올 때까지 가까이서 기다리세요. 거미줄을 밟은 동료는 벗어나려고 이동력을 쓰지만 제자리에 서서 적을 공격할 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/residents/test.sav --seed 2 --replay '..' --save neighbor-v093.json
cargo run --quiet --locked -- --load neighbor-v093.json --replay '..'
```

시드 2의 예제에서 동료는 두 번 기다린 뒤에도 강도 3의 거미줄에 묶여 있습니다. 세 번째에 벗어나고 네 번째에 동쪽으로 한 칸 움직입니다. 옆에 있는 경비원은 거미줄에 면역입니다.

[주민 이동](crt-core/src/world/community/turns.rs)과 [다른 프로세스에서 재개하는 검사](crt/tests/checkpoint/compatibility.rs)는 동료가 구역 경계를 따라오거나 차에 올라탈 때도 같은 이동 규칙을 적용합니다. BN의 `webbed`와 `WEB_WALKER`를 주민별로 읽습니다. 접촉한 거미줄은 즉시 지우며, 벗어나는 데 쓰는 난수열은 별도로 저장합니다. v0.88.0까지의 저장에는 이전 주민 이동 규칙을 적용합니다.

## 냉장고 한 대만 켜기

차량에서 **$ J**를 누르고 냉장 부품의 순번을 입력합니다. **.**으로 선택한 부품만 켜거나 끕니다. **Y**는 모든 냉장고, **K**는 모든 냉동고를 한꺼번에 전환합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/coolers/test.sav --seed 42 --replay '$j3' --save truck-v090.json
cargo run --quiet --locked -- --load truck-v090.json --replay '.$j1.~2$j'
```

첫 명령은 세 번째 장치를 고른 채 저장합니다. 이어서 그 장치를 켜고 첫 번째 장치를 끈 뒤 5분을 기다립니다. 작동 중인 부품 번호는 JSON 기준 8과 10이고 전지에는 77,320J가 남습니다.

[차량 전력 검사](crt-core/tests/vehicle_refrigeration.rs)는 같은 종류의 두 장치를 따로 켜고, 다른 구역에 주차한 상태에서 전력이 끊긴 시각과 각 칸의 부패량을 확인합니다. 예제에서 100,000J의 전지로 첫 1초에 105J, 다음 301초에 초당 75J를 씁니다. 일괄 전환은 BN의 조작이고 개별 스위치는 CRT의 추가 기능입니다.

## 작은 체격에 맞춰 옷 줄이기

앞에서 생성한 `demo/tailor.sav`를 사용합니다.

**;**에서 입고 있는 14번 후드티를 골라 **M**으로 수선합니다. 한 번은 몸에 맞추고 다시 한 번은 크기를 줄입니다.

```sh
cargo run --quiet --locked -- --import-bn demo/tailor.sav --seed 388 --replay ';14m' --save tailor-v091.json
cargo run --quiet --locked -- --load tailor-v091.json --replay ';14m'
```

후드티의 부담이 24에서 12로, 다시 6으로 줄어듭니다. 매번 이동력 1,000과 재봉 도구 1회분을 씁니다. 두 번째 수선 결과는 `downsized`입니다.

BN의 `TINY` 체격인 `SMALL2`와 `SMALL2_OK`는 보통 크기 옷의 부담이 두 배입니다. `SMALL`을 포함한 나머지 체격은 작은 옷의 부담이 세 배입니다. 맞춤을 먼저 반영합니다. 크게 만든 옷과 부담이 없는 옷은 일반 수선으로 크기를 바꾸지 않습니다. [치수 변경 검사](crt/tests/checkpoint/crafting.rs)는 원본 파일을 제거한 뒤 같은 옷의 맞춤, 줄이기와 저장을 검증합니다.

## 고기를 익힌 뒤 신선도 확인하기

대피소에서 생고기를 익히다 10분 뒤 저장합니다. 이어서 **+ >**로 남은 5분을 마칩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay '+/meat_cooked..' --save kitchen-v092.json
cargo run --quiet --locked -- --load kitchen-v092.json --replay '+>'
```

`item_instances`에서 남은 생고기 35번의 부패량은 279초, 익힌 고기 100번은 558초입니다. 익힌 고기의 보존 기간이 두 배라서 두 고기는 같은 비율만큼 상했습니다.

[재료 검사](crt-core/tests/crafting/ingredients.rs)는 실제로 소모한 재료 중 보존 기간이 가장 많이 지난 비율을 완성품과 부산물에 적용합니다. 액체를 섞으면 양에 따라 가중평균합니다. 분해할 수 있는 제작품에 보존된 개별 재료의 부패량은 보관 중 변하지 않습니다. 이미 상한 물품은 분해할 수 없습니다. 기본 데이터에 없는 가역 식품 제작법은 검사 전용 자료로 검증했습니다. v0.91.0까지의 캠페인은 이전 제작 규칙을 유지합니다.

## 시체의 부패와 부활 확인하기

시드 42에서 부패한 좀비를 처치하고 **@ C**로 시체 목록을 엽니다. 옆에 있는 시체를 **X**로 짓이기면 부활을 막을 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay 'aeddvag>>>>>>>@c' --save body-v093.json
cargo run --quiet --locked -- --load body-v093.json --replay 'x..@c'
```

처음에는 `tactics.corpses[0].revive_at`에 부활 예정 시각이 있습니다. 다시 불러와 시체를 짓이기고 두 번 기다리면 부활 시각은 `null`이고 실온 기준 부패량인 `age_seconds`는 1초입니다. 부패량은 시체가 있는 칸의 온도에 따라 달라집니다.

[시체 부패](crt-core/src/world/lifecycle/decay.rs)는 BN의 재질 목록에서 부패하는 재질을 하나라도 찾으면 보존 기간을 24시간으로 정합니다. 631종 가운데 545종이 해당합니다. 18°C 기준 하루를 넘으면 상하고, 부활할 수 없는 시체는 열흘이 지나면 사라집니다. 27°C에서는 한 시간에 두 시간만큼, 2°C에서는 744초만큼 상합니다. 냉동 상태에서는 부패량이 늘지 않습니다.

[해체](crt-core/src/world/lifecycle/harvest.rs)로 얻은 고기는 작업을 끝낼 때까지 쌓인 부패 시간을 그대로 물려받습니다. 작업 중 부활한 시체에서는 고기를 얻지 못합니다. 자연 부패 시에는 질량 비율이 있는 수확 표에서 아직 상하지 않은 고형물을 남깁니다. 시간 분할과 구역 재방문으로 잔해의 양이 바뀌지 않습니다. 원본의 초기 무작위 편차, 내장 제거에 따른 감속과 전자 부품 회수는 제외합니다. [수명 검사](crt-core/tests/lifecycle.rs)는 정상적인 사망과 재사망, 저장 복원, 온도에 따른 부패와 두 시간 경계를 확인합니다.

## 권총에 조준기 달기

**;**로 소지품을 열고 부착물 번호를 입력한 뒤 **G**를 누릅니다. 분리할 때는 주무기를 고르고 **G**로 장착 목록을 엽니다. 부착물을 선택하고 다시 **G**를 누르세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit glock_19 --shelter-item red_dot_sight --replay ':w;12g' --save optics-v094.json
cargo run --quiet --locked -- --load optics-v094.json --replay ';14g12g'
cargo run --quiet --locked -- --ranged --item-info red_dot_sight
```

14번 권총에 12번 조준기를 달면 조준 분산이 30에서 26으로 줄어듭니다. 재개한 뒤 조준기를 떼면 다시 30이 됩니다. 15번 탄창에는 15발이 그대로 남습니다.

[부착물 규칙](crt-core/src/catalog/ranged/modifications.rs)은 활성 `GUNMOD` 142종, 구형 14종과 `gunmod_data`가 있는 8종을 읽습니다. 직접 장착 대상 80종과 총기 331종의 26,480개 조합을 원본에서 따로 시험했습니다. 양쪽 모두 8,631개를 허용했습니다. `focusing_lens`는 현재 맞는 총기가 없습니다.

내장품은 총기에 귀속되고, 분리할 수 있는 기본 부품에는 물품 번호가 있습니다. 장착 칸을 추가하는 레일은 그 칸을 비운 뒤 뗄 수 있습니다. 탄종이나 탄창을 바꾸는 부착물은 잔탄과 탄창을 먼저 비워야 합니다. [실물 검사](crt-core/tests/gun_mods.rs)는 실제 장전 상태에서 발사, 재장전과 부품 회수를 확인합니다. 고난도 부품은 [장착 도구](#소총에-양각대-달기)를 이용할 수 있습니다. v0.93.0까지의 저장은 기존 규칙을 유지합니다.

## 구충제와 항생제 복용하기

예제 생존자는 왼팔에 물린 상처가 있고 기생충과 식중독을 앓고 있습니다. **]**로 한 층을 올라가 2번 구충제를 선택한 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/illness/test.sav --seed 42 --replay '];2' --save clinic-v095.json
cargo run --quiet --locked -- --load clinic-v095.json --replay '!;3![i'
```

다시 불러와 **!**로 구충제를 먹고 3번 강한 항생제를 복용합니다. 아래층에 돌아와 **I**로 상태를 확인하세요. 두 약은 한 회분씩 남고 기생충은 사라집니다. 식중독은 16초 남았습니다.

[질병과 투약](disease-progression.md)은 식중독, 촌충, 세 등급의 항생제와 회복 효과를 불러옵니다. 항생제는 각자 남은 시간이 줄어들며 가장 강한 약효가 상처에 적용됩니다. 강한 약은 감염 진행 시간을 되돌리고, 일반 약은 멈추며, 약한 약은 달력 기준 네 턴마다 한 번만 진행시킵니다. 같은 등급의 약을 다시 먹으면 12시간이 추가됩니다.

[치료 검사](crt-core/tests/bn_save/disease.rs)는 물린 뒤 6시간과 감염 후 하루를 넘는 시점, 회복 판정과 재개를 검증합니다. `needs.disease`는 약효와 회복의 남은 시간이고, `wound_seconds`는 상처가 진행된 시간입니다. [기생충과 식중독](#복합-감염-치료하고-사과-먹기)의 증상은 별도로 처리합니다. 생존자의 건강 목표는 [증상과 함께](#연기를-들이마신-뒤-기침-시점-확인하기) 처리합니다.

## 우옌에게 붕대를 전달하고 다음 의뢰 받기

BN 저장 예제를 만든 뒤 우옌에게 말을 겁니다. 첫 명령은 붕대 전달을 확인하기 직전에 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/followup/test.sav --seed 42 --replay '"c' --save uyen-v096.json
cargo run --quiet --locked -- --load uyen-v096.json --replay '."na.'
cargo run --quiet --locked -- --mission-info MISSION_REFUGEE_Uyen_2
```

재개한 뒤 **.**으로 전달을 확정하고 다시 말을 겁니다. **N**으로 후속 의뢰를 골라 **A**와 **.**으로 수락합니다. 첫 의뢰의 번호는 7로 유지되고 피난민 만족도는 5에서 6이 됩니다.

[의뢰 사건 처리](crt-core/src/world/community/events.rs)는 의뢰 177개 가운데 163개의 대화 원문을 단계별로 표시합니다. 생존자와 주민의 변수, 임시 동행과 경비, 일부 의뢰 포기나 기한 초과에 따른 의뢰인의 사망을 처리합니다. 변환 당시 진행 중이던 임무의 시작 사건은 다시 실행하지 않습니다. 새 캠페인에서는 [후속 의뢰 목록](#후속-의뢰-확인과-교역-계약서-전달)을 조회할 수 있습니다. 원본 월드를 가져올 때는 [저장된 후속 정보](#의사에게-프로그램과-혈액-분석-자료-전달하기)를 우선합니다. 실제로 열리는 의뢰는 주민의 기록과 이미 받은 의뢰에 따라 다릅니다.

[가져오기 검사](crt-core/tests/bn_world.rs)는 현장 대화, 중복 의뢰, 실패와 기한을 대조합니다. 무선탑을 수색한 뒤 허브에 복귀할 수 있습니다. 임의의 대화 조건식, 원거리 지도 생성과 전체 보상 처리는 이 단계의 범위 밖입니다.

## 지팡이를 든 채 발차기 자세로 전환하기

**@S**로 유파를 고릅니다. 시드 42에서는 12번 지팡이를 들고 두 번째 공격을 선택한 뒤 발차기 자세를 취할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item q_staff --replay 'w;12e@w2.@s2.@w' --save kicks-v097.json
cargo run --quiet --locked -- --load kicks-v097.json --replay 's1.'
```

인접 공격의 예상 피해가 10에서 3으로 줄어듭니다. 다시 불러와 유파를 해제하면 10으로 돌아옵니다. 무기를 놓지 않아도 처음 선택한 지팡이 공격이 유지됩니다.

근접전에서 맨손 자세를 취하면 무기 피해, 명중, 비용, 마모와 무기 전용 기술을 제외합니다. 장병기로 거리를 두고 찌를 때는 그 무기를 씁니다. 자연 공격에 쓰는 손은 장갑의 특성, 방패 방향과 너클의 오른손 점유를 반영합니다. 유효한 팔과 대각선 장애물도 판정합니다. 부피를 생략한 너클 두 종류에만 원본 기본 부피 1mL를 적용합니다.

원본의 여섯 가지 무장, 맨손 기술 0과 5, 대각선 책장의 유무를 조합했습니다. 무기 빼앗기와 치명타 반격을 포함한 [기술 조건 대조](#칼을-든-채-태권도-기술-고르기)에서 4,776건이 모두 일치했습니다. [장착 검사](crt-core/tests/bn_save.rs)는 손상된 황동 너클을 확인합니다.

## 말을 타고 거미줄 빠져나가기

**_6M**으로 동쪽의 말에 올라탄 뒤 동쪽으로 한 칸 갑니다. 말이 거미줄에 걸린 상태로 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mounts/test.sav --seed 42 --replay '_6md' --save ride-v098.json
cargo run --quiet --locked -- --load ride-v098.json --replay '@gd_2d'
```

**@G**로 거미줄을 벗어난 다음 한 칸 더 갑니다. **_2D**로 남쪽에 내리면 말은 (51,48)에 남고 생존자는 (51,49)에 섭니다. 쓴 시간은 모두 1.96초입니다.

[탑승 동작](crt-core/src/world/mounts.rs)은 BN의 영구 우호 상태인 탈 수 있는 동물을 확인하고 장비와 무게, 지형에 따라 이동 시간을 계산합니다. `movement.mount`에서 탈것의 위치와 속도를 확인합니다. 거미줄은 말에게만 3단계로 적용되고 속도는 300에서 270으로 낮아집니다. 첫 이동에 46, 탈출 직후까지 84, 하차까지 196의 시간이 듭니다. 생존자의 지구력은 8,000으로 유지됩니다.

[탑승 검사](crt-core/tests/bn_world/mounts.rs)는 끊어진 탑승 관계, 탈출 실패, 잘못된 저장을 확인합니다. [길들이기와 안장 탈착](#말에게-먹이를-주고-안장-채우기)을 지원합니다. [말에 탄 채 이웃 구역으로 이동](#말과-전기자전거로-이웃-구역-다녀오기)할 수 있습니다. [접근 거부와 낙마](#말이-적을-보고-멈출-때)를 지원합니다. 동물에 따라 [계단이나 사다리를 이용](#동물을-타고-계단-오르기)할 수 있습니다. 기승자가 [손에 든 무기로 적을 공격](#말-위에서-싸우기)할 수 있습니다. 탑승 중의 차량 이용과 깊은 물 진입은 제외합니다.

## 흡입기를 전달하고 보상 확인하기

**"**로 주민 화면을 열고 **A**와 **.**으로 의뢰를 수락합니다. 첫 명령은 수락 직후를 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a.' --save inhaler-v099.json
cargo run --quiet --locked -- --load inhaler-v099.json --replay '"c.' --save inhaler-v099.json
```

다시 말을 걸어 **C**와 **.**으로 흡입기를 건넵니다. 의뢰인은 다시 소리를 조사하러 다니고 거래에 쓸 수 있는 신용은 150,000센트가 됩니다. 같은 의뢰를 다시 보고해도 보상을 더 받을 수 없습니다.

시드 42에서 의뢰 177개 중 175개는 새 캠페인에서 직접 선택할 수 있습니다. 시작과 목표 지도를 검사했습니다. 각 임무의 모든 대화 분기와 완료 경로는 이 수치에 포함되지 않습니다. 연속 의뢰 중간에서 시작해도 앞 단계의 보상이 생기지 않습니다. 변환한 진행 중 의뢰의 시작 사건도 반복되지 않습니다.

특성이나 장비를 주는 시점은 의뢰마다 다릅니다. 에디에게 점토를 전달하면 소 데이지를, 제시의 사냥을 마치면 말 스티브를 받습니다. 둘 다 지도에 자리를 차지하는 우호적 동물입니다. 주변에 자리가 없으면 의뢰인의 상태와 물품을 그대로 둡니다. [보상 검사](crt-core/src/world/community/field/tests/rewards.rs)에서는 장비와 의뢰인의 약, 동물의 배치와 탑승을 확인합니다. 원본에서 가져온 금 납품은 반복할 수 있습니다. 현금 거래와 임의의 대화 스크립트는 지원하지 않습니다.

## 소총에 양각대 달기

**;**에서 12번 양각대를 골라 **G**로 장착합니다. 장전한 소총을 든 채로 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit ar15 --shelter-item bipod --replay ':w;12g' --save bipod-v100.json
cargo run --quiet --locked -- --load bipod-v100.json --replay '_l'
```

다시 불러와 **_L**로 엎드리면 양각대를 받칠 수 있습니다. 한 발을 쐈을 때의 예상 반동이 750에서 250으로 줄어듭니다. 탄창에 든 .223 탄약 30발은 그대로입니다.

수리 도구(**H**)는 중형 전지 100을 쓰고 성공 기준을 두 배로, 손상 기준을 절반으로 바꿉니다. 총포 도구(**N**)는 25를 쓰고 성공 기준을 세 배로, 손상 기준을 0으로 바꿉니다. 원본은 0~100을 뽑아 기준 이하인지 확인합니다. 장착에 실패했을 때 손상 기준이 0이어도 101번 중 한 번꼴로 총이 손상됩니다. 실패해도 도구에 쓴 전지는 돌아오지 않습니다.

추가 부품 24종과 총기 331종의 조합 7,944개를 대조해 원본과 동일한 913개를 허용했습니다. 기존 80종과 합한 104종 가운데 96종에 호환 총기가 있습니다. 부착 위치와 장착 순서, 탄약과 탄창의 변환, 총기 손상과 거치 상태를 반영합니다. 엎드리거나 주변 지형, 가구 또는 차량 부품을 이용해 거치할 수 있습니다. 보조 총열 발사와 별도 전력 소모식 총기는 이 대조에서 제외합니다.

## 항독제가 다 떨어지기 전에 마비독 확인하기

**]**로 위층에 올라가 **@E**로 효과 목록을 엽니다. 세 번째 효과를 선택하는 도중 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/modifiers/test.sav --seed 42 --replay ']@e3' --save poison-v101.json
cargo run --quiet --locked -- --load poison-v101.json --replay '@..[.@e'
```

처음에는 항독제가 마비독의 속도 감소량을 30에서 18로 줄여 줍니다. 다시 불러온 뒤 목록을 닫고 두 번 기다렸다가 아래층으로 돌아가 한 번 더 기다립니다. 효과는 남은 시간이 0이 된 1초에도 작용합니다. 항독제가 끝나고 아드레날린 후유증이 시작되면 속도가 102에서 60으로, 운반 한도가 53kg에서 37kg으로 떨어집니다.

[효과 규칙](crt-core/src/catalog/status.rs)은 시간제 효과 39종의 힘, 민첩, 지각, 지능과 속도 변화를 읽습니다. [경과 계산](crt-core/src/world/bn_save/modifiers.rs)에서 원본 턴과 신체 부위, 남은 시간, 강도, 특성과 다른 효과가 주는 내성을 반영합니다. 목록을 열거나 다른 항목을 가리키는 동안에는 시간이 흐르지 않습니다.

[복원 검사](crt-core/tests/bn_save/modifiers.rs)는 강도가 줄어드는 경계, 겹치는 후유증과 저장 파일의 변조를 확인합니다. 원본과 대조한 1,890건은 각 강도와 내성에 따른 다섯 수치입니다. 이와 별개로 평균량·하한·상한·발동 확률·체격 반영·기침 피해 여부를 648건 대조합니다. 난수 순서는 CRT의 시드와 저장 상태에 따라 결정됩니다.

## 복합 감염 치료하고 사과 먹기

예제 생존자는 기생충 네 종류에 감염된 상태입니다. 한 턴 기다리면 갈증이 30에서 31로 오릅니다. **;2**로 구충제를 고른 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/parasites/test.sav --seed 42 --replay '.;2' --save parasites-v102.json
cargo run --quiet --locked -- --load parasites-v102.json --replay '!;3!'
```

다시 불러와 **!**로 약을 한 회분 복용합니다. 네 종류가 모두 사라지고 통증은 42가 됩니다. 이어서 3번 사과를 먹으면 위에 95kcal가 들어옵니다.

[기생충 증상](crt-core/src/world/parasites.rs)은 촌충, 혈충, 뇌 기생충과 근육 낭종을 구분합니다. `needs.infestation`에 각 감염 상태와 구역질, 일시적 실명, 기침 억제의 남은 시간이 표시됩니다. 구충제 한 번으로 여러 종류를 치료할 수 있습니다. 촌충과 뇌 기생충을 함께 제거하면 통증이 두 번 발생합니다.

[경과 검사](crt-core/tests/bn_save/parasites.rs)는 오염된 생선 섭취와 열량, 소화 장치와 내성, 혈충의 기침으로 인한 작업 중단, 식중독으로 토해 잠에서 깨는 상황을 확인합니다. 이전 캠페인에서는 저장할 때의 질병 규칙을 유지합니다.

## 칼을 든 채 태권도 기술 고르기

다음 두 줄을 `fighter.sav`에 저장합니다.

```text
# version 30
{"turn":43200,"player":{"name":"Fighter","stamina":8000,"abs_pos":[2,2,0],"str_max":10,"dex_max":10,"int_max":8,"per_max":8,"skills":{"unarmed":5,"melee":6},"weapon":{"typeid":"knife_combat"},"martial_arts_data":{"ma_styles":["style_taekwondo"],"style_selected":"style_taekwondo"}}}
```

**@T**에서 2번 무기 빼앗기를 고릅니다. 다시 불러와 **.**으로 확정합니다.

```sh
cargo run --quiet --locked -- --import-bn fighter.sav --seed 42 --replay '@t2' --save disarm-v103.json
cargo run --quiet --locked -- --load disarm-v103.json --replay '.'
```

선택하는 동안 시간은 흐르지 않습니다. 전투용 칼을 들고 있어도 태권도 자세에서는 맨손으로 공격합니다. 상대가 무장했을 때 기술이 발동하면 빼앗은 무기는 바닥에 떨어집니다.

`tactics.character_techniques`는 생존자의 자세·숙련도·장비에 맞는 기술을 보여 줍니다. `tactics.techniques`는 실제 전투에서 선택할 수 있는 기술입니다. 두꺼비 유파의 일반 막기 반격은 Toad Smack입니다. 원본에서 반격을 고를 때는 아직 치명 여부를 모르므로 이후 치명타가 나와도 Toad Slam으로 바뀌지 않습니다. 디버그 유파는 일반 기술 목록에서 제외합니다.

[기술 조건 검사](crt-core/tests/martial_techniques/conditions.rs)와 별도로 무장 여섯 가지, 맨손 숙련도 0과 5, 대각선 책장 유무를 조합해 원본과 비교했습니다. 캐릭터의 기술·상시 효과 조건 4,776건이 모두 일치했고 1,112건이 참입니다. 개별 공격의 발동 확률까지 대조한 수치는 아닙니다.

## 말에게 먹이를 주고 안장 채우기

사료와 안장을 든 채 동쪽의 말을 마주 봅니다. **_6T**로 사료를 주고 **_6H**로 안장을 채운 뒤 **_6M**으로 올라탑니다. 남쪽으로 내려 북쪽의 말을 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/taming/test.sav --seed 42 --replay '_6t_6h_6m_2d_8' --save taming-v104.json
cargo run --quiet --locked -- --load taming-v104.json --replay 'h_8h_8m'
```

재개하고 **H**로 안장을 벗깁니다. **_8H**로 같은 안장을 다시 채우고 **_8M**으로 말에 올라탑니다. 사료를 다시 줄 필요는 없습니다.

[동물 돌보기](crt-core/src/world/mounts/care.rs)는 실제 사료의 종류와 동물의 식성, 길들이기에 필요한 기술을 검사합니다. 포만감은 하루 동안 유지됩니다. 다시 먹이면 지금부터 하루로 갱신됩니다. 안장을 채우려면 생존 기술 1이 필요합니다. 안장 없이 타려면 생존 기술 4가 필요합니다. 동물의 덩치와 감당할 수 있는 무게도 확인합니다.

안장 표시만 있고 실물 장비가 없는 이전 저장에서는 안장을 새로 만들어 꺼낼 수 없습니다. 착용한 안장과 화물, 떨어뜨린 물건은 같은 번호를 중복해서 사용할 수 없습니다.

## 은행 위치를 저장하고 호위 의뢰 받기

첫 번째 캠페인은 은행에 도착하는 것이 목표입니다. 한 번 기다린 뒤 저장합니다. 다시 열면 계곡 동쪽 `(1,0)`의 은행과 대피소 주민의 의뢰가 따로 남아 있습니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_HEIST_DRIVER --replay '.' --save bank-v105.json
cargo run --quiet --locked -- --load bank-v105.json --replay ''
cargo run --quiet --locked -- --campaign --quest-id MISSION_REACH_FEMA_CAMP --replay '"a.' --save fema-v105.json
```

마지막 명령은 새 캠페인을 시작합니다. **"** 로 대화를 열고 **A**와 **.** 으로 호위 의뢰를 수락하면 주민이 따라옵니다. 재난관리청 캠프 입구와 농장이 동쪽 경로에 차례대로 표시됩니다.

시나리오 목표는 별도 의뢰인 없이 진행합니다. 은행, 애완동물 가게, 주택 개량용품점, 비행장, 저택, 헬기장, 개미굴, 피난민 센터는 현장에 도착해야 합니다. 항생제 목표는 직접 소지한 약 한 회분을 소비합니다. 의뢰인과 이동하는 금고 의뢰는 보고할 때 동행이 끝나고 무기 한 점을 받습니다.

의뢰 경로의 건물은 BN의 해당 구획을 동쪽에 배치합니다. 일기는 대표 주택 여섯 종류 중 한 곳에 있습니다. 원본과 같은 가구나 금고 근처를 우선으로 사용하고, 해당 위치에 갈 수 없으면 중앙 12×12칸에서 접근 가능한 장소를 찾습니다.

## 연기를 들이마신 뒤 기침 시점 확인하기

첫 1초 동안 기침 억제제가 작용합니다. **.** 으로 기다리고 **@E**로 연기의 남은 시간과 발생 가능한 증상을 살핀 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/symptoms/test.sav --seed 36 --replay '.@e' --save smoke-v106.json
cargo run --quiet --locked -- --load smoke-v106.json --replay '@..'
```

다시 불러와 **@** 로 목록을 닫고 **.** 으로 두 번 기다립니다. 이 시드에서는 첫 번째 대기에서 기침하고 지구력이 줄어듭니다. 기침 때문에 0.8초가 더 걸려 경과 시간이 2.8초가 됩니다. 연기는 남은 시간이 0인 1초에도 작용하고 두 번째 대기에서 사라집니다.

[증상 규칙](crt-core/src/catalog/status/symptoms.rs)은 건강 목표치, 건강, 갈증, 피로, 통증, 부위 피해, 실신, 진통, 기침, 구토와 지구력에 적용됩니다. [시간 처리](crt-core/src/world/symptoms.rs)는 마지막 1초를 보낸 뒤 효과를 만료합니다. 내성, 강도와 발동 주기는 BN에서 저장한 시각을 기준으로 계산합니다. `tactics.possible_symptoms`는 현재 강도와 내성에서 발생할 수 있는 증상입니다. `needs.effect_symptoms`에는 진통제 수치와 실제로 느끼는 통증, 최근 실신·통증·피해·심한 기침이 발생한 경과 초가 표시됩니다.

새로 가져온 생존자는 별도의 난수 상태를 저장합니다. 기존 캠페인은 이전 효과 규칙으로 이어집니다. BN이 이미 적용한 최초 투약량은 더하지 않습니다. 구토는 잠을 깨울 수 있고 기침이나 실신은 작업을 중단합니다. 강제 수면은 동물과 차량에서 내린 상태에만 적용합니다. 주민의 건강 경과와 효과별 특수 동작 일부는 지원하지 않습니다.

## 네 발 연사를 선택한 채 저장하기

**:** 로 장전하고 **\*** 로 조준합니다. 동쪽을 고른 뒤 **M**으로 사격 모드를 바꾸고 **+** 로 조준을 유지한 채 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --replay ':*dm+' --save aim-v107.json
cargo run --quiet --locked -- --load aim-v107.json --replay '.'
```

다시 불러와 **.** 으로 발사합니다. 이 예제의 M4A1은 네 발을 발사하고 탄창에 26발이 남습니다. `ranged_report.burst`에서 예정 발수와 실제 발수, 명중 수를 확인할 수 있습니다.

`equipment.ranged`에 총기별 선택 모드와 모드당 발수, 현재 장전량으로 쏠 수 있는 발수가 표시됩니다. 모드 선택은 시간이 들지 않습니다. 부착물을 떼어 선택한 모드가 사라지면 기본 모드로 돌아갑니다. 발사할 때는 매 발마다 같은 표적 지점까지 다시 계산합니다. 앞의 적이 쓰러지면 뒤의 적이 다음 발에 맞을 수 있습니다. 보고서의 탄도는 첫 발의 첫 탄알을 따릅니다.

기본 총기 331종 중 94종에 연사 모드가 있고, 이 중 13종은 기본 모드부터 여러 발을 쏩니다. 부착물 여섯 종류와의 1,986가지 조합 가운데 161개가 호환됩니다. 원본과 각 모드의 발수 786행을 따로 대조했습니다.

## 시제품 회수 의뢰 받기

**"** 로 대화를 열고 **A**와 **.** 으로 로봇 공장 인터폰의 의뢰를 수락합니다. 동쪽 벌판의 위치를 확인하고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_ROBOFAC_INTERCOM_1 --replay '"a.' --save prototype-v108.json
cargo run --quiet --locked -- --load prototype-v108.json --replay ''
```

현장에서 시제품을 쓰러뜨리면 입출력 기록기 한 개가 떨어집니다. 물건을 주워서 의뢰인에게 돌려줘야 합니다.

유물과 일기를 따라가면 오두막 지하실과 교도소가 차례로 열립니다. 지하실 계단 옆 판자를 부수고 잠긴 문을 지나면 탁자에서 해골을 찾을 수 있습니다. 교도소에는 열린 감방, 뼈와 책, 호문쿨루스가 나타납니다. 현장의 혈흔은 빨간 `%`로 표시합니다. 시간이 지나도 번지거나 지워지지 않습니다.

시제품의 입출력 기록기는 사망할 때 한 개만 떨어집니다. 의뢰 수락, 목표 처치, 회수와 제출은 각각 따로 처리합니다. 교도소는 원본 건물의 지정 구획을 사용합니다.

## 데이지를 타고 도시로 가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만든 뒤 에디와 함께 점토를 찾아옵니다. 동쪽 출구에서 데이지에게 안장을 얹고 올라타 도시로 건너갑니다.

```sh
cargo run --quiet --locked -- --import-bn demo/rider.sav --quest-id MISSION_ISHERWOOD_EDDIE_3 --seed 42 --replay '"a."f.adg>>>>>>>>"c._8h_8msd' --save rider-v109.json
cargo run --quiet --locked -- --load rider-v109.json --replay a
```

저장 파일을 불러와 **A**를 누르면 데이지를 탄 채 계곡으로 돌아옵니다.

시드 42에서 점토 1,000개를 제출하면 데이지를 받습니다. **_8H**로 북쪽의 데이지에게 안장을 얹고 **_8M**으로 탑니다. 왕복 후 `mission_pets`와 `monsters`에서 같은 동물의 이름과 출신 지역, 체력, 안장 번호를 확인할 수 있습니다. 이 예제에서는 안장 번호가 17입니다.

## 기계 고장 뒤에 다시 쏘기

시드 899에서 M4A1의 첫 연사는 기계 고장으로 멈춥니다. `gun_event.failure`가 `mechanical`이고 탄창에는 30발이 그대로 남습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 899 --ranged-kit m4a1 --replay ':*dm+.' --save jam-v110.json
cargo run --quiet --locked -- --load jam-v110.json --replay '*d.'
```

재개해서 다시 쏘면 네 발이 나가고 26발이 남습니다.

매 발마다 탄약을 쓰기 전에 오염, 수중 불발, 기계 고장과 재생탄 불발을 판정합니다. 첫 발이 막혀도 방아쇠를 당기는 시간과 반동이 적용됩니다. 약실에 탄피가 걸리면 다음 사격에서 먼저 행동력 50을 써서 빼냅니다. 총기별 오염·흑색화약 잔여물·윤활 상태와 걸린 탄피는 `equipment.ranged.condition`에 표시됩니다. 방수 부착물은 사수가 물에 잠긴 경우에 생기는 불발을 막습니다. 비나 얕은 물에는 이 판정이 없습니다.

원본과 기본 총기 331종의 고장 관련 수치와 호환 여부 2,979개를 별도로 대조했습니다. 난수열은 CRT 저장에 포함됩니다.

## 비행 기록을 분석할 의뢰 받기

의뢰를 수락하면 발밑에 블랙박스가 한 개 놓입니다. 동쪽 연구소와 그다음 목적지를 확인하고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_BLACK_BOX_TRANSCRIPT --replay '"a.' --save recorder-v111.json
cargo run --quiet --locked -- --load recorder-v111.json --replay ''
```

실험실에서 파란 판 위에 블랙박스 한 개를 내려놓습니다. 판에서 두 칸 이내인 단말기 옆에서 **"** 와 **E**로 상태를 보고 **.** 으로 분석을 시도합니다.

보안 단계가 둘입니다. 로그인에 실패하면 45분 동안 잠깁니다. 명령 실행에 실패하면 로그인은 유지됩니다. `mission_analyzer`에는 단말기와 판의 좌표, 해제 단계, 잠금 만료 시각과 마지막 결과가 나옵니다. 경보로 생긴 경비 로봇과 처치 기록도 보존됩니다. 분석에 성공하면 기록기가 판에 남고 발밑에 녹취록이 생깁니다. 이를 보고하면 거래 신용 150,000과 다음 의뢰를 받습니다.

## 사격 뒤에 정비 조건 살펴보기

네 발을 쏘고 소지품에서 M4A1을 찾은 뒤 **L**을 눌러 정비 목록을 엽니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --replay ':*dm+.;/m4a1.l' --save service-v112.json
cargo run --quiet --locked -- --load service-v112.json --replay ''
```

**W/S**로 방식을 고르고 **A/D**로 필요한 기술과 공구, 재료를 확인합니다. `equipment.ranged.maintenance`에서 소요 시간과 작업 가능 여부를 볼 수 있습니다.

**.** 으로 한 번에 최대 10분을 작업합니다. 같은 자리에서 같은 총을 선택해 이어갑니다. 다시 사격하거나 다른 공방 작업으로 바꾸면 정비가 중단됩니다. 세척에 50분, 윤활을 겸하면 55분이 걸립니다. 탄피만 빼는 데에는 1초가 걸리고 소모품은 필요 없습니다. 탄창과 실탄, 부착물과 기존 손상은 유지합니다. `work_report.consumption`에 소모한 재료와 사용한 도구의 번호를 표시합니다.

흑색화약 잔여물이 묻은 M4A1과 윤활이 필요 없는 공기압 산탄총을 포함한 정비 11개 조합을 원본의 완료 처리와 따로 대조했습니다. 소모 부품의 파손은 [소음기 마모](#소음기-마모-확인하기)에서 확인합니다. 모드 전용 정비 방식은 제외합니다.

## 사무실과 은행으로 가는 의뢰 받기

회계 서류를 찾아 달라는 의뢰를 받고 지도의 동쪽 경로를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_RECORD_ACCOUNTING --seed 42 --replay '"a.' --save office-v113.json
cargo run --quiet --locked -- --load office-v113.json --replay ''
```

사무실에서 `record_accounting`을 주워 의뢰인에게 전달합니다. 거래 신용 140,000을 받고 은행 대여 금고 의뢰로 이어집니다.

원본의 사무실 지상 네 구획과 지하 주차장 네 구획을 사용합니다. 건물의 방향과 28개 물품 그룹을 반영합니다. 시드 42의 회수 시험에서는 서류가 84번 물건입니다. 서류 옆과 수령 직후, 보고 직후에 각각 저장할 수 있습니다.

## 목장 감독관에게 안내서 요청하기

자유 상인의 세 번째 의뢰를 수락합니다. 목장과 피난민 센터 차고가 순서대로 표시됩니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_FREE_MERCHANTS_EVAC_3 --replay '"a.' --save ranch-v114.json
cargo run --quiet --locked -- --load ranch-v114.json --replay ''
```

목장 감독관 옆에서 **"** 로 대화를 열고 **I**와 **.** 으로 안내서를 요청합니다. 안내서를 직접 주워 상인에게 전달합니다.

감독관은 수락한 의뢰에만 안내서 한 부를 내줍니다. 목수는 지급할 수 없습니다. 보고하면 안내서가 사라지고 자유 상인 지폐 50장과 거래 신용 50,000을 받습니다. 이미 다녀온 차고에도 문을 여는 윈치 두 개가 설치됩니다. [차고 문을 열고 닫을 수 있습니다](#목장-차고에서-문-열고-닫기). 옥상에 태양광 패널을 설치하려면 별도 의뢰를 수락하세요.

## 원심분리기 구하기

의사가 보급품 투하 지점을 알려 줍니다. 의뢰를 수락하고 첫 세 목적지를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_SCIENCE_REP_1 --replay '"a.' --save supply-v115.json
cargo run --quiet --locked -- --load supply-v115.json --replay ''
```

열린 상자 다섯 개가 있는 벌판에서 수집가를 찾습니다. 대화 메뉴에서 **+**로 설득하거나 **H**로 위협하고 **.** 으로 확정합니다. **B**로 구매하는 방법도 있습니다.

설득과 위협, 거래 모두 수집가가 가진 원심분리기 한 개를 대상으로 합니다. 협상에 실패하면 의견이 변하고 도구는 남습니다. 구매할 때는 대금만 정산합니다. 의사에게 건네면 고급 응급 처치 키트 한 개가 지급되고 다음 연구소 의뢰가 열립니다. [대화 보정](#수집가와-대화하기-전에-저장하기)에는 변이, 이식 장치의 지속 효과와 장비 상태가 반영됩니다.

## 네크로폴리스 원정에 합류하기

군인으로 시작해 대표의 의뢰를 수락합니다. 저장 파일을 열면 동쪽 목적지에 `Necropolis`가 표시됩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --profession soldier --freeform --quest-id MISSION_OLD_GUARD_REP_5 --replay '"a.' --save necropolis-v116.json
cargo run --quiet --locked -- --load necropolis-v116.json --replay ''
```

지하 2층 대장 옆에서 **"** 와 **I**를 누르고 **.** 으로 허가를 요청합니다. 군인과 연방 요원은 신분을 밝힐 수 있고 보안관은 배지를 착용해야 합니다.

시드 42에서는 지상 (29, 10)에서 내려가 지하 1층 (29, 65)의 계단을 찾습니다. 대장과 통신병은 지하 2층 (191, 97)과 (106, 66)에 있습니다. 대장에게 받은 상황 보고서는 대표에게, 통신병에게 받은 주파수 목록은 대장에게 전달합니다. 다음 사냥은 수락한 뒤 쓰러뜨린 `mon_charred_nightmare` 20마리만 셉니다.

통신병이 준 안내서를 읽고 재료와 도구를 갖추면 15분에 걸쳐 중계기를 제작할 수 있습니다. 중계기를 넘긴 뒤에는 대피소의 외부 전원을 차단하고 두 무선국을 차례로 방문합니다. 세 후속 의뢰는 각각 통신병에게 돌아가 보고해야 합니다. [원정 검사](crt-core/src/world/community/field/tests/necropolis.rs)에서 허가, 물품 전달, 실제 처치 수와 저장 상태를 확인합니다.

## 보안 구역의 출입증 받기

과학자의 의뢰를 수락하면 출발 지점에 출입증 세 장이 놓입니다. 이 상태로 저장하고 다시 불러옵니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_TCL_CLEANUP_1 --replay '"a.' --save security-v117.json
cargo run --quiet --locked -- --load security-v117.json --replay ''
```

출입증을 챙겨 동쪽 연구소로 갑니다. 지하로 내려가 의뢰에 지정된 적을 찾아야 합니다.

보급품을 찾는 의사의 연속 의뢰에서는 일반 연구소와 저온 연구소를 거쳐 소형 연구소와 물류 기지로 갑니다. 소형 연구소의 승강기는 지상과 지하 2층을 연결합니다. 현장 감독을 쓰러뜨리면 지도가 한 장 떨어집니다. 의사에게 지도를 건네고 다음 의뢰를 수락해야 물류 기지로 갈 수 있습니다.

물류 기지의 과학자에게 보안 구역 의뢰를 받아도 됩니다. 임무를 마치면 과학자가 넘겨준 문서로 의사에게 보고할 수 있습니다. 봉인된 가구의 문서는 따로 남습니다. [층 이동·제출 검사](crt-core/src/world/community/field/tests/laboratory.rs)는 보고할 때 물건이 한 번만 사라지는지 확인합니다.

## 병원에서 가져올 기록 확인하기

의사의 의뢰를 수락하고 지급품 두 개와 동쪽의 병원 위치를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_ZOMBIE_BLOOD_ANAL --replay '"a.' --save hospital-v118.json
cargo run --quiet --locked -- --load hospital-v118.json --replay ''
```

병원에서 **"** 와 **E**로 현장 메뉴를 엽니다. 단말기 목표를 마치면 기록이 든 USB를 의사에게 돌려줍니다.

의사가 의뢰한 소프트웨어를 건네고 후속 임무로 시작할 수도 있습니다. 병원은 아홉 구획으로 이어집니다. `hospital_analysis`에는 현장 상호작용과 물건 번호가 기록됩니다. [병원 의뢰 검사](crt-core/src/world/community/field/tests/hospital.rs)는 다른 USB로 제출할 수 없고, 기록이 있는 USB만 한 번 반납하며 거래 신용 250,000을 받는지 확인합니다. 이 기능은 게임의 아이템과 임무용 단말기에 한정됩니다.

## 호송대의 기록 회수하기

인터폰에서 의뢰를 받아 동쪽 도로와 본부의 위치를 확인합니다. 지급한 장비와 데이터 카드는 발밑에 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_2 --replay '"a.' --save convoy-v119.json
cargo run --quiet --locked -- --load convoy-v119.json --replay ''
```

두 물건을 챙겨 파손된 차량 세 대가 있는 도로로 갑니다. 시신 위에서 **"** 와 **E**를 누르고 **J/K**로 카드를 고릅니다. **.** 을 누를 때마다 최대 10분간 기록합니다. 도중에 다른 카드로 바꾸면 처음부터 다시 기록합니다.

기본 생존자는 170분이 걸리며 응급 처치 기술과 민첩에 따라 최소 30분까지 단축됩니다. `mission_convoy`에서 지급품 번호와 작업할 카드, 남은 이동점을 확인합니다. 완료한 카드를 놓쳤다면 같은 카드를 다시 찾아야 합니다. 장비와 기록 카드를 반납하면 코인 두 개와 신용 1,000을 받습니다. [호송대 검사](crt-core/src/world/community/field/tests/convoy.rs)는 예비 카드와 지급 카드를 구분하고, 본부를 일찍 방문해도 보고 후 상인 캠프와 주민 네 명이 한 번만 등장하는지 확인합니다.

## 광자 설계도 찾기

호송대 의뢰를 마치고 인터폰에서 다음 의뢰를 받거나 아래 명령으로 설계도 의뢰부터 시작합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_3 --replay '"a.' --save tower-v120.json
cargo run --quiet --locked -- --load tower-v120.json --replay ''
```

동쪽의 무너진 빌딩을 수색합니다. 계단에서 **[** 로 지하 1층에 내려가 설계도를 주운 뒤 **]** 로 올라옵니다. 인터폰에서 보고하면 본부 출입문과 승강기 제어판이 바뀝니다.

빌딩은 층마다 72×48칸입니다. 시드 42의 설계도 `template_photonics`는 지하 1층 (10,22)에 있습니다. 반납하면 코인 네 개와 신용 1,000을 받습니다. [본부 검사](crt-core/src/world/community/field/tests/hub.rs)는 첫 방문 시점과 관계없이 철문 두 칸과 제어판 두 칸이 바뀌는지 확인합니다. 이 의뢰부터 시작하면 호송대 보상인 상인 캠프는 생기지 않습니다. 붕괴 지형에는 통행로를 확보하는 보정이 있으며 연쇄 붕괴와 잔해 전리품 전체를 재현하지 않습니다.

## 물리 연구소 지하 10층에 가기

인터폰에서 네 번째 의뢰를 받으면 동쪽 지하철역을 통해 연구소로 갈 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_4 --replay '"a.' --save epsilon-v121.json
cargo run --quiet --locked -- --load epsilon-v121.json --replay ''
```

지하 2층과 4층에서 방화문 단말기 옆에 서서 **|**, 방향키, **Z**, **.** 순서로 조작합니다. 지하 6층에서 압력판을 밟아 두 번째 승강기를 찾습니다. 지하 10층에서 문서를 회수한 뒤 본부에 보고합니다.

연구소는 지상과 지하 1·2·3·4·6·10층으로 이어집니다. 시드 42에서는 지하 6층 (11,74)의 압력판을 밟으면 (8,85)에 두 번째 승강기가 나타납니다. 지하 10층 (14,101)의 `physics_anomaly_epsilon`을 반납하면 코인 네 개와 신용 1,000을 받습니다. [왕복 검사](crt-core/src/world/community/field/tests/laboratory/anomaly.rs)는 승강기가 생기기 전후에 저장하고 문서를 주운 뒤 재방문해도 다시 생기지 않는지 확인합니다.

## 소음기 마모 확인하기

M4A1을 장전하고 대피소에서 12번 소음기를 주워 장착합니다. 저장을 다시 열고 동쪽으로 한 발 쏩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --shelter-item bottle_suppressor --replay ':w;12g' --save wear-v122.json
cargo run --quiet --locked -- --load wear-v122.json --replay '*d.'
cargo run --quiet --locked -- --ranged --item-info filter_suppressor
```

시드 42에서 첫 발에 소음기가 파손되고 탄창에 29발이 남습니다. `gun_event.attachment`에 파손된 부품의 번호가 나옵니다.

소모되는 소음기 네 종류는 실제 발사된 탄마다 마모될 수 있습니다. 부품이 손상 한도를 넘으면 다음 탄부터 해당 부품의 효과가 사라집니다. 분리·재장착과 BN 저장 변환에서는 물건 번호와 누적 손상을 유지합니다. 깊은 바닷물에서 수영할 때는 소지품 속 철제 물건이 부식될 수 있습니다. 손에 든 물건과 착용품, 방수 장비는 제외합니다.

지도에 처음 놓이는 총기와 탄창은 BN 아이템 그룹과 `place_loot`에 지정된 잔탄, 탄종, 손상, 오염과 윤활 상태를 반영합니다. [부착물과 전리품 검사](crt-core/tests/gun_mods/wear.rs)는 지역을 다시 방문하거나 저장을 재개해도 상태를 다시 뽑지 않는지 확인합니다. 시드별 난수열은 두 엔진에서 다를 수 있습니다.

## 수집가와 대화하기 전에 저장하기

의사의 의뢰를 수락하고 전투용 칼을 든 채 수집가 옆까지 이동합니다. 예제는 **H**로 위협을 선택한 상태에서 멈춥니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_SCIENCE_REP_1 --shelter-item knife_combat --replay-file crates/docs/supply-drop.keys --save talk-v123.json
cargo run --quiet --locked -- --load talk-v123.json --replay '.'
```

재개한 뒤 **.** 으로 확정하면 원심분리기 한 개를 얻습니다. 힘 20에서 기본 점수는 40이며 칼로 5점이 추가됩니다.

선택한 공격의 타격·베기·찌르기 중 하나라도 피해가 12 이상이면 위협 점수에 5를 한 번 더합니다. 손에 든 총은 10, 자극 수치가 20보다 높으면 2를 더하고 취한 상태라면 4를 뺍니다. [수집가 대화 검사](crt-core/src/world/community/field/tests/supply.rs)는 설득 점수가 음수일 때와 음주 효과가 끝난 뒤도 확인합니다. 원본 대화 전반이나 음주 동작을 추가하는 기능은 아닙니다.

## 기억한 계단으로 돌아가기

대피소 지하로 내려가 벽 뒤까지 걷습니다. **M**으로 지도를 연 뒤 **G**로 앞서 본 계단을 선택하고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay 'y[dddddssssmg' --save stairs-v124.json
cargo run --quiet --locked -- --load stairs-v124.json --replay 'm>]'
```

재개한 뒤 **M**으로 지도를 닫고 **>** 로 계단까지 이동합니다. **]** 로 올라오면 길 안내가 해제됩니다.

지상에서는 기존의 동서남북 출구를 선택합니다. 다른 층에서는 현재 보이거나 기억하고 있는 계단과 사다리만 화면 위에서 아래, 왼쪽에서 오른쪽 순으로 가리킵니다. 낭떠러지와 잠수 경로는 제외합니다. 길을 걷는 중 부상이나 함정 때문에 멈출 수 있고 층 이동은 직접 입력해야 합니다. [별도 프로세스 검사](crt/tests/checkpoint/levels.rs)는 가려진 계단을 다시 찾고 지상으로 돌아오는 과정을 확인합니다.

## 보안동 안의 방 탐색하기

의사의 기밀 문서 의뢰를 수락하고 물류 기지의 위치를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_SCIENCE_REP_5 --replay '"a.' --save rooms-v125.json
cargo run --quiet --locked -- --load rooms-v125.json --replay ''
```

시드 42에서 지하 1층에 감방이 있고 지하 2층에는 개 사육장이 있습니다. 다른 시드에서 무기고가 나오면 전용 단말기 옆에서 **|**, 방향키, **Z**, **.** 순서로 문을 여세요.

연구소에서 사용하는 작은 방 13종을 원본 지도에 맞춰 배치합니다. 시드 0에서는 지하 1층 단말기 (13,20)가 무기고 문 (12,19)을 엽니다. 방화문이나 기록용 단말기로는 열 수 없습니다. [방 배치 검사](crt-core/src/world/community/field/tests/laboratory/rooms.rs)는 지역을 다시 방문한 뒤에도 물품 번호와 문서, 혈흔과 잠금 상태를 보존하는지 확인합니다.

## BN에서 마친 사냥을 보고하기

원본에서 이미 처치한 목표를 보고하려면 의뢰인의 지도와 `master.gsav`가 있는 월드에서 `--import-bn-world`로 생존자를 불러옵니다. 아래 명령으로 재버워크 사냥의 보상과 다음 사냥을 먼저 확인할 수 있습니다.

```sh
cargo run --quiet --locked -- --mission-info MISSION_KILL_JABBERWOCK
```

의뢰인 옆에서 **"**로 대화하고 **M**으로 의뢰를 확인합니다. **C**와 **.**으로 보고하면 신용 200,000을 받고 좀비 100마리 사냥을 제안받습니다. 원본에 진행 기록이 없거나 다른 주민이 맡긴 의뢰라면 보고할 수 없습니다.

생존자와 의뢰인의 목록에서 같은 의뢰 번호를 확인하고 원본 처치 누계와 남은 마릿수, 기한과 목표 위치를 검사합니다. 물품 의뢰는 보고할 때 실제 수량을 확인합니다. [사냥 보고 검사](crt/tests/checkpoint/compatibility.rs)는 번호 7의 의뢰를 불러오고 원본을 지운 뒤 다시 보고해도 두 번 지급되지 않는지 확인합니다. `cargo test --locked --release --test checkpoint native_progress_hunt_returns_to_the_giver_after_source_deletion`으로 실행합니다.

## 목장 차고에서 문 열고 닫기

자유 상인의 세 번째 의뢰를 받고 목장 안내서를 전달합니다. 남쪽 도로를 따라 동쪽으로 가다가 북쪽으로 올라가면 (89, 182)에 감독관이 있습니다. 감독관이 내준 198번 안내서를 주워 상인에게 돌려주세요. 피난민 센터 차고의 안쪽 윈치로 문을 연 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --rules 0.209.0 --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_FREE_MERCHANTS_EVAC_3 --replay-file crates/docs/refugee-gate.keys --save gate-v127.json
cargo run --quiet --locked -- --load gate-v127.json --replay '88|6g.'
```

이 키 파일은 0.209.0 규칙에 맞춰 만들었으므로 첫 명령에서 `--rules`로 지정합니다. 새 규칙에서는 전투 결과가 달라져 키가 어긋날 수 있습니다.

재개하면 **8**을 두 번 눌러 밖으로 나가고 **|**, **6**, **G**, **.** 순서로 바깥 윈치를 돌립니다. 안팎의 윈치는 같은 열 칸짜리 문을 움직입니다. 문 아래에 동료나 짐이 없는지 확인하세요.

피난민 센터 전체 지도에서 윈치 좌표는 (41,3)과 (41,1)이며 문은 (31,2)에서 (40,2)까지입니다. 기본 비용은 1,800 이동점이며 작업을 시작할 때의 속도를 반영합니다. 작업 도중 공격을 받으면 중단할 수 있습니다. 문을 닫을 때 사람이나 물건을 옮길 공간이 있는지 확인하고 차량 부품에 가해지는 충격을 처리합니다. 밀려나는 위치와 차량 손상은 CRT의 충돌 규칙을 따릅니다.

## 의뢰가 시작되는 장소와 층 확인하기

다음 명령은 시드 42에서 네 번째 인터폰 의뢰를 시작하고 수락한 뒤, 저장한 상태를 메모리에서 다시 엽니다. 기존 저장 파일은 바뀌지 않습니다.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_INTERCOM_4 --seed 42
```

`missions`에서 의뢰 번호를 찾아 `route`와 `resumed`를 확인합니다. 물리 연구소의 지상과 지하 1·2·3·4·6·10층이 나옵니다. 모든 의뢰의 시작과 복원을 확인하려면 `--audit-missions --seed 42`를 사용하세요.

[시작 검사](crt/src/residents/audit.rs)는 실제 캠페인 준비, 첫 대화와 저장 복원을 거칩니다. 시드 42에서 원본 177개 중 175개를 시작하고 재개합니다. 대피소에서 수락한 163개와 시나리오 9개가 진행 중입니다. 나머지 3개는 현장의 의뢰인을 직접 찾아가야 합니다. `MISSION_NULL`은 연쇄 종료 표식이고 `MISSION_RANCH_NURSE_10`은 폐기된 항목입니다. 이 검사가 확인하는 범위는 시작과 재개까지입니다. 시드나 모드를 바꾸면 경로와 결과도 달라질 수 있습니다.

## 허브 01 본부의 승강기 이용하기

세 번째 인터폰 의뢰의 경로를 확인합니다. 동쪽 첫 구역에는 무너진 빌딩이 있고 그다음에는 본부가 있습니다.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_INTERCOM_3 --seed 42
```

광학 설계도를 찾아 인터폰에 반납한 뒤 본부로 가세요. 켜진 제어판 옆 승강기 바닥에 서서 **[** 로 내려가고 **]** 로 올라갑니다. 지하 2·3·4·6·7층에 차례로 섭니다. 영입한 경비원은 지상까지 따라옵니다.

첫 세 단계의 경로에 본부가 한 곳씩 포함됩니다. 본부의 지상과 지하 5개 층은 원본 지형 56구획으로 구성됩니다. 경비원 26명과 지하 2층 포탑 9기는 허가받은 생존자에게 우호적입니다. 포탑은 공격을 받으면 반격합니다. [본부 왕복 검사](crt-core/src/world/community/field/tests/hub.rs)는 제어판 활성 조건, 전리품과 경비원의 동행을 확인합니다. 차량 운반과 외곽 철도 연결부는 지원하지 않습니다. 기존 저장은 원래 경로를 유지합니다.

## 원본에서 맡은 사냥과 자료 전달 이어가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 한 번 준비합니다. 첫 월드에서는 이미 끝낸 사냥을 보고합니다. 두 번째 월드에서는 단말기에서 의뢰인의 파일을 받습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/hunt/test.sav --seed 42 --replay '"m' --save hunt-v130.json
cargo run --quiet --locked -- --load hunt-v130.json --replay 'c.'
cargo run --quiet --locked -- --import-bn-world demo/workstation/test.sav --seed 42 --replay '"e.' --save usb-v130.json
cargo run --quiet --locked -- --load usb-v130.json --replay '"c.'
```

사냥 보상은 신용 200,000입니다. 두 번째 예제에서 **"**, **E**, **.** 으로 7번 의뢰의 파일을 USB에 저장합니다. 의뢰인에게 제출하면 신용 80,000을 받고 파일만 사라집니다. USB는 계속 사용할 수 있습니다.

[목표 검사](crt-core/tests/bn_world.rs)는 의뢰 번호와 원래 위치로 지정한 개체를 확인합니다. 같은 종의 다른 개체를 잡아도 지정 사냥은 끝나지 않습니다. 구출 대상은 살아 있어야 하며 대화와 영입은 지정된 주민에게만 적용됩니다. 단말기는 좌표와 의뢰가 일치하고 잠금이 풀려 있어야 합니다. 중계기 설치에는 실제 부품 한 개가 듭니다. 필요한 몬스터나 장소가 저장에 없으면 임의로 만들지 않습니다.

## 이웃 구역에서 파일 가져오기

`demo/border`에서 동쪽 구역으로 건너가 자료를 내려받고 저장합니다. 돌아올 때는 서쪽으로 61칸을 걸어 의뢰인 옆에서 제출합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/border/test.sav --seed 42 --replay 'g>d"e.' --save border-v131.json
cargo run --quiet --locked -- --load border-v131.json --replay 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"c.'
```

`bn_import.current_position`은 출발할 때 `[2339,2400,0]`, 저장할 때 `[2400,2400,0]`입니다. 지상에서는 **G**와 **>**로 경계까지 간 뒤 방향키를 한 번 더 눌러 건너세요. 지하에서는 같은 키가 계단을 안내합니다.

[구역 연결](crt-core/src/world/bn_save/nearby/travel.rs)은 출발 구역의 수직 통로를 먼저 확인한 뒤 연결된 이웃 구역을 읽습니다. 동서남북으로 경계를 건너려면 양쪽에 걸을 수 있는 칸이 이어져야 합니다. 착지할 칸에 다른 사람이 서 있거나 차량이 있으면 건널 수 없습니다. 원본 파일은 한 건에 최대 8 MiB, 전체 64 MiB까지 읽습니다. 기존 저장에는 새 구역을 추가하지 않습니다.

## 의사에게 프로그램과 혈액 분석 자료 전달하기

`demo/doctor`의 USB에는 의뢰용 프로그램과 이미 얻어 둔 분석 자료가 있습니다. 프로그램을 건네고 **"**, **N**으로 다음 의뢰를 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/doctor/test.sav --seed 42 --replay '"c."n' --save doctor-v132.json
cargo run --quiet --locked -- --load doctor-v132.json --replay 'a."nc.'
```

첫 의뢰의 번호는 7이고 새 의뢰는 51입니다. 재개한 뒤 **A**, **.**으로 수락하고 두 번째 자료를 건넵니다. 신용은 80,000에서 330,000으로 늘어납니다. 원래 USB와 의사가 지급한 USB, 채혈관이 모두 소지품에 있습니다.

[후속 의뢰 검사](crt-core/tests/bn_world/native_followups.rs)는 저장된 `follow_up`과 `next_mission_id`, 주민의 기존 제안 목록을 대조합니다. 번호가 겹치지 않도록 발급하고 원본의 `MISSION_NULL`에서는 연쇄를 끝냅니다. 혈액 자료에는 의뢰 번호가 없어도 실제 저장 매체가 필요합니다. 의뢰인이나 매체가 없을 때 임의로 만들지 않습니다. 반복 거래에서는 금 400개로 200개씩 두 번 납품하고 세 번째 제출을 거부하는지 확인합니다.

## 말과 전기자전거로 이웃 구역 다녀오기

지상에서는 말에 안장을 얹은 뒤 동쪽으로 건너갑니다. 지하 1층에서는 동료 리버를 태운 전기자전거를 몰아 경계를 넘습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/horse_border/test.sav --seed 42 --replay '_6h_6mg>d' --save horse-v133.json
cargo run --quiet --locked -- --load horse-v133.json --replay 'a'
cargo run --quiet --locked -- --import-bn-world demo/bike_border/test.sav --seed 42 --replay '$b$ewwww............5' --save bike-v133.json
cargo run --quiet --locked -- --load bike-v133.json --replay '5s'
```

재개한 뒤 말은 **A**로 서쪽으로 한 걸음 돌아옵니다. 자전거는 **5**로 제동하고 **S**로 후진합니다. 리버와 짐은 자전거에 그대로 있고 배터리는 234 kJ에서 231 kJ로 줄어듭니다.

경계에서는 동서남북 중 한 방향으로 정렬해야 합니다. 말은 계단을 이용할 수 없습니다. 차량은 앞부분이 진입할 위치와 차폭, 전체 이동 경로를 확인합니다. 고속에서 제동 거리가 경계를 넘을 때 통로가 막혀 있으면 경계 안쪽에서 정지합니다. 원본의 [운전자와 동승자](#주행-중인-자전거에서-이어-하기)를 확인할 수 있으면 시동과 속도도 읽습니다. 승객, 화물과 배터리를 함께 저장합니다. [예제 검사](scripts/import-smoke.py)는 말의 안장 번호와 체력, 자전거의 승객과 짐을 대조합니다.

## 후속 의뢰 확인과 교역 계약서 전달

목장 감독의 첫 의뢰를 조회하면 `missions` 안의 `chain`에 1번부터 17번까지 표시됩니다. 무전기 의뢰에는 기지로 돌아가는 `MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB`가 자동으로 이어집니다.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_RANCH_FOREMAN_1 --seed 42
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_MERC_1_RADIO --seed 42
cargo run --quiet --locked -- --campaign --rules 0.209.0 --seed 42 --quest-id MISSION_SCRAPPER_SET_TRADE_ROUTE --replay-file crates/docs/scrap-trade.keys --save trade-v134.json
```

마지막 명령은 폐품업자의 의뢰를 받고 피난민 센터 상인에게 계약서를 받아 돌아오는 키 입력을 재생합니다. 돌아온 뒤 `npcs[0].completed`에 의뢰가 한 번 기록되고 `credit`은 10,000입니다. 직접 플레이할 때는 상인과 대화를 열고 **I**, **.**으로 계약서를 받은 뒤 바닥에서 주워 가세요. 의뢰인 옆에서 **"**, **C**, **.**으로 제출합니다. 이 키 입력도 0.209.0 규칙으로 재생합니다.

[의뢰 연결](crt-core/src/world/community/chains.rs)은 종료 표식을 제외하고 반복 제안은 한 번만 표시합니다. `--audit-missions`는 시드 42에서 시작·재개할 수 있는 175개 의뢰의 연결을 확인합니다. [납품 검사](crt-core/src/world/community/field/tests/chains.rs)는 물품·기술·경과일 조건을 미리 갖춘 108건의 수락과 보고, 중복 보상 차단 및 다음 제안을 확인합니다. 이 검사에는 모든 물품을 직접 구하는 과정은 포함되지 않습니다.

활성 의뢰가 지정한 대화 상대는 같은 층에서 시야가 닿으면 최대 24칸까지 말을 걸 수 있습니다. [정찰탑 검사](crt-core/src/world/community/field/tests/cage.rs)는 두 경사로를 올라간 뒤 창을 통해 대화합니다. 거래와 영입, 의뢰 수락과 보고는 가까이에서만 가능합니다.

## 계단을 오르내리며 맞춤 옷 확인하기

`python3 crates/scripts/demo-worlds.py demo`로 예제 폴더를 한 번 만드세요. `demo/fitted`의 지상과 지하에는 같은 자리에 크기가 다른 후드티가 있습니다. **[**로 내려가 저장하고 **]**로 다시 올라옵니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/fitted/test.sav --seed 42 --replay '[' --save fitted-v135.json
cargo run --quiet --locked -- --load fitted-v135.json --replay ']'
```

`item_instances`에서 지하의 2번 후드티는 `undersize`, 지상의 1번은 `oversize`입니다. `npc_items`에서 경비원 테일러의 3번 바지는 두 층 모두 `alterations.fitted`가 참입니다.

[원본 장비 검사](crt-core/tests/bn_world/native_records.rs)는 주민의 옷과 차량에 실은 옷, 다른 층의 물건을 별개로 복원합니다. 총기의 기존 부착물, 장전 상태, 발사 방식과 오염도도 해당 물건에 남습니다. 장비를 지닌 주민이 있어도 생존자보다 먼저 불러오는 지도에서 같은 규칙으로 검사합니다.

실제 BN에서 만든 의사 의뢰 저장 네 건은 각각 25개 구역, 별도 항생제 의뢰 월드는 50개 구역에서 확인했습니다. 예제로 생성하는 `demo/doctor`의 임무 번호는 실물 원본과 다릅니다. BN의 의뢰 평가액과 이미 정산된 거래 잔액은 별도입니다. CRT에서 **C**로 보고하면 의뢰 평가액을 신용으로 더합니다.

## 주행 중인 자전거에서 이어 하기

`demo/driver`의 생존자는 시속 18km로 이동 중입니다. 키를 누르기 전에 저장한 뒤 **5**로 제동하세요. `demo/passenger`에서는 정지한 자전거의 같은 자리에 앉아 있지만 운전 권한이 없습니다. **$**, **B**로 내리세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/driver/test.sav --seed 42 --replay '' --save driver-v136.json
cargo run --quiet --locked -- --load driver-v136.json --replay '5'
cargo run --quiet --locked -- --import-bn-world demo/passenger/test.sav --seed 42 --replay '' --save passenger-v136.json
cargo run --quiet --locked -- --load passenger-v136.json --replay '$b'
```

첫 예제에서 속도는 3에서 1로 줄고 동쪽으로 한 칸 이동합니다. 리버는 옆 좌석에 남고 짐과 배터리 250,000J가 그대로입니다. 두 번째 예제에서 `passenger_only`는 하차 후 사라집니다.

[탑승 검사](crt-core/tests/bn_world/boarding.rs)는 BN의 인물 번호, 절대 위치, 좌석 점유 표시, 잠금과 조작 장치를 확인합니다. `bn_import.world.boarding`은 가져온 순간의 기록이고 `boarded_vehicle`과 `passengers`는 현재 상태입니다. 초당 178.816cm를 한 칸으로 환산해 반올림하고 전진은 최대 네 칸, 후진은 두 칸으로 제한합니다.

첫 운전석과 같은 차량의 정상 좌석에 탄 우호적인 추종자를 복원합니다. 저장된 연결이 일치하지 않으면 경고하고 안전하게 설 수 있는 칸을 찾습니다. NPC 운전, 원격 조작, 미끄러짐과 순항 제어는 지원하지 않습니다. 이전 CRT 저장에서 이미 사라진 탑승 정보는 원본에서 다시 가져와야 합니다.

## 의뢰인을 골라 강가까지 다녀오기

`--quest-giver`로 피난민을 고르면 강가에서 부들 줄기 20개를 구해 오는 임무로 시작합니다. 첫 명령은 수락부터 보고까지 키 입력 88개를 재생합니다. 두 번째 명령에서는 과학자에게 대피소에 준비한 원심분리기를 건네고 다음 의뢰를 수락합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --skill survival:2 --quest-giver NPC_homeless_survivor --replay-file crates/docs/jelly-return.keys --save jelly-v137.json
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item microcentrifuge --quest-giver science_rep --replay '"a."c."a.' --save scientist-v137.json
```

첫 임무를 마치면 `community_recipes`에 `cattail_jelly`가 추가됩니다. 과학자의 경로는 `quest_route`에서 볼 수 있습니다. 들판 다음에 연구소가 나옵니다.

[의뢰인 선택 검사](crt/src/tests/campaign/community/giver_routes.rs)는 임무 ID와 의뢰인으로 시작한 과학자의 후속 의뢰, 연구소 지하 5층, 사냥터와 부들 채집을 대조합니다. 별도 시작 건물을 지정하지 않으면 의뢰인의 첫 임무를 기준으로 지도를 준비합니다. 같은 임무를 주는 두 주민 중 누구를 골랐는지도 유지합니다. 이미 저장한 캠페인의 지도는 바꾸지 않습니다.

## 수납 공간 없이 의뢰 수락하기

`demo/empty_pockets`의 생존자는 물건을 넣을 주머니가 없습니다. 의사의 의뢰를 수락하기 직전에 저장한 뒤 **.**으로 확정하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/empty_pockets/test.sav --seed 42 --replay '"a' --save tube-v138.json
cargo run --quiet --locked -- --load tube-v138.json --replay '.'
```

`load.storage_ml`은 0입니다. `item_instances`에 있는 채혈관과 USB의 위치가 모두 생존자의 위치와 같습니다. 가죽 재킷을 입은 `demo/doctor`에서는 두 물건을 소지품에 넣습니다. 짐이 넘치면 기존 물건을 유지하고 새 물건을 내려놓습니다. 원본은 기존 물건도 무작위로 내려놓을 수 있습니다.

[지급품 검사](crt-core/tests/bn_world/native_followups.rs)는 수납 여유가 0ml인 경우와 채혈관 한 개 분량인 250ml인 경우를 구분합니다. 새 임무를 수락할 때만 원본 순서대로 지급합니다. 넘친 물건은 탑승한 칸의 짐칸, 발밑, 인접한 빈칸 순으로 놓습니다. 어디에도 놓을 수 없으면 첫 물건 지급까지 취소합니다. 이 규칙은 원본에서 가져온 번호가 있는 의뢰의 일반 지급품에 적용합니다.

BN에서 직접 저장한 의사 의뢰를 비교했습니다. USB 세 개를 소지한 원본에서 후속 의뢰를 수락하자 네 개가 됐고 채혈관은 한 개였습니다. 수납 공간이 없는 별도 생존자는 짐을 정리한 뒤 두 물건이 모두 발밑에 있었습니다. 이전 CRT 저장은 기존 물건 위치와 지급 방식을 유지합니다.

## 같은 보고에서 보상을 받거나 거절하기

흡입기를 건넬 준비가 되면 **U**로 무보수 보고를 선택합니다. 아래 예제는 확정 직전에 저장합니다. 같은 파일에서 **.**으로 확정하거나 **C**로 바꾼 뒤 **.**을 누르세요.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --seed 42 --replay '"a."u' --save help-v139.json
cargo run --quiet --locked -- --load help-v139.json --replay '.'
cargo run --quiet --locked -- --load help-v139.json --replay 'c.'
```

두 경우 모두 흡입기를 건네고 의뢰인이 회복합니다. 무보수로 도우면 신용은 0이고 `volunteer_opinions`에 신뢰가 9 오른 것으로 나옵니다. **C**를 선택하면 150,000센트를 받습니다. 일반 보상이 있는 의뢰에서만 **U**가 나타납니다. 이미 받은 신용과 별도로 지급하는 물품은 유지합니다.

무보수 응답은 [BN의 성공 대화](../data/json/npcs/TALK_COMMON_MISSION.json)에서 읽습니다. [지급 처리](crt-core/src/world/community/events/payment.rs)는 평가액을 달러로 바꿔 제곱근을 구한 뒤 소수부에 비례한 확률로 올림합니다. 이 값의 4분의 1과 3분의 1을 정수로 나눠 각각 신뢰와 평가에 더합니다. 두려움과 분노는 1씩 줄어듭니다. `volunteer_opinions`는 무보수 선택으로 생긴 변화만 기록합니다. 원본을 가져올 때 읽은 의견은 `native_contact`에 남습니다.

[보고 검사](crt/src/tests/campaign/community/payment.rs)는 확인 직전의 선택을 다시 열어 두 경로를 비교합니다. 의사의 두 번째 의뢰에서 보수를 거절하면 이전의 신용 80,000과 채혈관, USB 두 개가 남습니다. 기존 규칙으로 시작한 캠페인은 원래의 정산을 유지합니다.

## 거절한 의뢰를 다시 수락하기

카를로스에게 말을 걸고 **O**로 제안을 거절한 상태를 저장합니다. **M**으로 다시 의뢰를 보고 **A**와 **.**으로 수락합니다. 모루를 건넨 뒤 다시 말을 걸고 **L**을 누르면 직전 의뢰의 답변을 읽을 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --shelter-item anvil --seed 42 --replay '"o' --save reply-v140.json
cargo run --quiet --locked -- --load reply-v140.json --replay 'ma."c."l'
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --seed 42 --replay '"a."u."l' --save helped-v140.json
```

제안을 거절해도 시간은 지나지 않습니다. **X**로 진행 중인 의뢰를 포기하면 실패로 기록됩니다. **J/K**로 긴 답변을 스크롤하고 **M**으로 다음 의뢰를 확인하세요. 메뉴는 한국어와 영어를 지원하며 대사는 BN 데이터에 있는 언어로 나옵니다.

[대화 검사](crt/src/tests/campaign/community/mission_dialogue.rs)는 제안·수락·진행·포기와 보고 뒤의 실제 응답을 확인합니다. `community.dialogue`의 `topic`과 `text`로 현재 단계를 읽습니다. 후속 제안으로 교체된 직후에도 성공 대사는 직전 의뢰에서 가져옵니다. 무보수로 보고한 뒤에도 **L**로 성공 응답을 볼 수 있습니다.

BN 임무 정의 177개 중 163개에 대사 9종이 들어 있습니다. 1,467개 원문을 대조했고, 발급 가능한 의뢰 166개 중 대사가 있는 것은 162개입니다. 대사가 없는 경우 첫 소개에서 원본 설명을 사용할 수 있습니다. `--mission-info ID`는 거짓 성공 보고에 쓰이는 `success_lie`도 보여 줍니다. 새 캠페인에서는 [미완료 사냥 의뢰](#사냥을-마쳤다고-거짓말하기)에 이 답변을 사용합니다. 기존 캠페인의 줄 순서와 커서는 유지합니다.

## 사냥을 마쳤다고 거짓말하기

사냥 의뢰를 수락한 뒤 목표를 채우기 전에 의뢰인에게 말을 거세요. **!**를 누르면 성공률과 발각 시 잃는 신뢰가 표시됩니다. **M**은 보고하지 않고 의뢰로 돌아갑니다. **.** 또는 **Enter**로 확정합니다. 대화를 다시 열고 **L**을 누르면 방금 들은 대답을 읽을 수 있습니다.

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 의뢰를 받기 전에 잡은 좀비가 16마리라서 전체 115마리 중 이번 의뢰에 해당하는 수는 99마리입니다. 성공률은 50%입니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/unfinished_hunt/test.sav --seed 1 --replay '"!' --save claim-v171.json
cargo run --quiet --locked -- --load claim-v171.json --replay '."l' --save believed-v171.json
cargo run --quiet --locked -- --import-bn-world demo/unfinished_hunt/test.sav --seed 42 --replay '"!."l' --save caught-v171.json
```

첫 줄은 판정 직전에 저장합니다. 둘째 줄에서 의뢰인이 보고를 믿어 거래 신용이 97에서 250,097로 늘고 화술 연습량이 5 오릅니다. 셋째 줄에서는 거짓말이 들켜 신용은 97로 유지되고 화술 연습량이 7 오릅니다. 두 경우 모두 실제 처치 수는 그대로입니다. 발각된 의뢰는 다시 보고할 수 없습니다.

[판정 규칙](crt-core/src/world/community/events/claims.rs)은 원본 대화에서 난이도와 신뢰 보정을 읽습니다. 양쪽의 지능과 지각, 화술 레벨의 세 배를 각각 합산한 뒤 그 차이를 반영합니다. 기본 데이터에서는 난이도 10, 신뢰 1당 8점이며 변이와 지속형 이식 장치의 보정도 더합니다. 최종 확률은 0%에서 100% 사이입니다. CRT의 난수열은 BN과 다릅니다. `community.claim_chance`에서 판정 전 확률을, `community_report.claim`에서 의뢰 ID, 시각, 확률, 결과와 집중도 보정 전 연습량을 확인합니다.

[저장 검사](crt/tests/checkpoint/mission_claims.rs)는 판정 직전 원본을 치우고 두 결과를 각각 재개합니다. 발각되면 신뢰가 5, 가치 평가가 1 내려가고 분노가 5 올라갑니다. 분노가 `20 + 공포 − 공격성`에 도달하면 대화가 즉시 끝납니다. 이전 버전의 저장에서 새 판정을 시작할 수 없습니다.

## 산장에서 추적자 영입하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 사냥꾼에게 말을 걸어 추적자를 찾는 의뢰를 수락합니다. 산장이 있는 오버맵 칸에 별표가 나타납니다. 이 예제에서는 사냥꾼이 왼쪽에, 새로 만난 추적자가 오른쪽에 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tracker/test.sav --seed 317 --replay '"a."m' --save cabin-v172.json
cargo run --quiet --locked -- --load cabin-v172.json --replay '""]a."c."]c."n' --save recruited-v172.json
```

첫 명령은 산장 표시를 확인한 상태로 저장합니다. 둘째 명령은 대화를 닫고 다시 열어 **]**로 추적자를 고른 뒤 배지 의뢰를 수락합니다. 이때 추적자가 동료가 됩니다. 사냥꾼에게 영입을 보고한 다음 추적자에게 배지 한 개를 건네세요. 예제에 포함된 배지를 먼저 건넬 필요는 없습니다. 마지막 **N**은 사냥꾼의 다음 의뢰를 보여 줍니다.

[산장 탐색](crt-core/src/world/bn_save/nearby/journal/targets.rs)은 저장된 지상 산장 중 가장 가까운 곳을 고릅니다. 산장의 네 회전 방향을 인식하며, 현지 좌표 (11, 11)을 포함하는 12×12 지도가 필요합니다. 이미 동행 중인 다른 추적자는 목표로 인정하지 않습니다. `community.tracker_target`은 산장 오버맵 좌표를 표시합니다. 시야 밖의 추적자 이름과 정확한 생성 위치는 숨깁니다.

[모집 기록](crt-core/src/world/community/events/tracker.rs)은 원래 의뢰 번호와 새 동료, 그 동료가 제안한 배지 의뢰를 연결합니다. 예제의 의뢰 번호는 각각 3, 4, 5이고 총비용은 400 이동력입니다. 모집과 배지 전달 모두 즉시 지급되는 거래 신용은 없습니다. [재개 시험](crt/tests/checkpoint/native_tracker.rs)은 원본을 제거한 뒤 이른 보고를 거부하고 정상 경로가 같은 저장을 만드는지 확인합니다. 이전 규칙으로 시작한 저장의 미수락 모집 의뢰는 계속 읽기 전용입니다.

## 호드 우두머리 찾기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `tracker_road`에는 산장에서 동쪽으로 이어지는 길과 숲이 있습니다. 추적자를 영입하고 배지를 전달하면 사냥꾼이 다음 의뢰를 제안합니다. 이 의뢰를 수락하면 지도에 숲의 오버맵 좌표와 현재 위치가 함께 표시됩니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tracker_road/test.sav --seed 317 --replay '"a."]a."c."]c."na."nm' --save forest-v173.json
cargo run --quiet --locked -- --import-bn-world demo/horde/test.sav --seed 317 --replay 'd"m' --save decoy-v173.json
cargo run --quiet --locked -- --load decoy-v173.json --replay '"s"mc.' --save reported-v173.json
```

첫 명령에서 목적지는 (111, 100)이고 현재 위치는 (100, 100)입니다. 나머지 두 명령은 이미 숲에 도착한 별도의 예제입니다. 바로 옆에 이름이 같은 `Demonic Soul` 두 마리가 있습니다. 동쪽의 미끼를 처치하고 대화를 열면 여전히 0/1로 표시됩니다. 마지막 명령은 대화를 닫고 남쪽의 지정 표적을 처치한 뒤 사냥꾼에게 보고합니다.

[현장 선정](crt-core/src/world/bn_save/nearby/journal/targets.rs)은 BN 데이터의 거리 범위 10~60에 있는 지상 숲 중 네 사분면이 모두 저장된 곳을 사용합니다. [의뢰 수락](crt-core/src/world/community/events/horde.rs) 시 우두머리와 호위 무리를 배치합니다. `community.horde_target`과 `community.horde_name`은 수색 중에 표시됩니다. 완료 여부는 의뢰 번호와 원래 개체로 확인합니다. [CLI 시험](crt/tests/checkpoint/native_horde.rs)은 미끼 처치 직후 원본을 삭제하고 조기 보고 거부와 실제 표적 처치 이후의 저장을 확인합니다.

[BN의 미배치 개체](crt-core/src/world/bn_save/nearby/spawns.rs)는 12×12 지도에 남은 `spawns` 항목에서 한 번만 생성합니다. 지정한 칸이 차 있으면 세 칸 이내의 빈 곳을 찾습니다. 원본 표본에서는 수락 직후 57마리가 기록되어 있었고 현장에는 이름이 같은 미끼를 포함해 58마리가 있었습니다. CRT는 이미 활성화된 개체의 저장된 종류와 체력을 읽습니다. 미배치 개체는 기록된 종류로 시작합니다. 첫 방문 때 BN이 경과 일수에 따라 적용하는 진화와 무작위 배치는 달라질 수 있습니다.

## 늑대 사냥과 동물 구조

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 세 예제 모두 의뢰인 옆에서 시작합니다. 첫 명령은 늑대 네 마리가 있는 숲에서 의뢰 기록을 엽니다. 목표는 한 마리입니다. 두 번째 명령은 대화를 닫고 동쪽 늑대를 처치한 뒤 보고하고 다음 의뢰를 표시합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/wolves/test.sav --seed 317 --replay '"m' --save wolves-v174.json
cargo run --quiet --locked -- --load wolves-v174.json --replay '"d"mc."n' --save saddle-v174.json
cargo run --quiet --locked -- --import-bn-world demo/cats/test.sav --seed 317 --replay '"mc.' --save cats-v174.json
cargo run --quiet --locked -- --import-bn-world demo/dog/test.sav --seed 317 --replay '"mu.' --save dog-v174.json
```

세 번째 명령은 고양이들이 살아 있는 동안 클레어에게 보고하고 약초 치료 기록을 받습니다. 마지막 명령은 개를 찾은 뒤 보상을 사양합니다. 개 호루라기는 계속 가지고 있습니다. 같은 종류의 다른 동물이 있어도 지정된 동물이 죽으면 구조 의뢰는 실패합니다.

[개체 판정](crt-core/src/world/community/native/animals.rs)에는 원래 의뢰 번호와 배치 위치가 필요합니다. 제시의 늑대와 폴립은 무리 중 한 마리만 처치해도 보고할 수 있습니다. [회귀 시험](crt-core/src/world/community/field/tests/claims/animals.rs)은 같은 종류의 미끼와 실제 지정 개체를 따로 처치해 성공과 실패를 구분합니다. 구조 대상은 보고하는 현재 구역에 살아 있어야 합니다. 원본 개체가 이미 의뢰인과 함께 있는 예제에서는 운반이 필요하지 않습니다.

실제 BN 저장 16개에서 지연 배치, 현장 도착, 미끼, 늑대 처치와 보고를 비교했습니다. 원본에 차량 통로 위에서 활동 중인 개체가 있으면 [차량 상태](crt-core/src/world/vehicles/save.rs)와 위치가 일치하고 통로가 온전한 경우에만 원래 자리에 복구합니다. [CLI 시험](crt/tests/checkpoint/native_animals.rs)은 처치 후 원본을 삭제하고 다음 의뢰 번호와 안장 개수까지 비교합니다.

## 고양이를 닭장에 담아 데려오기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 의뢰를 수락하면 클레어가 닭장을 줍니다. 첫 명령은 산장까지 갑니다. 첫 시도에서 고양이가 달아나면 다시 시도해 남동쪽 고양이를 잡고 저장합니다. 두 번째 명령은 원래 의뢰인에게 돌아가 방생하고 보고합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_road/test.sav --seed 42 --replay-file crates/docs/retry-cat.keys --save cage-v175.json
cargo run --quiet --locked -- --load cage-v175.json --replay-file crates/docs/bring-cat.keys --save claire-v175.json
cargo run --quiet --locked -- --import-bn-world demo/wolves_road/test.sav --seed 42 --replay '"a."m' --save pack-v175.json
```

산장에 다섯 마리가 남고 클레어 옆에 한 마리가 나타납니다. 직접 진행할 때는 고양이 곁에서 **"**로 대화를 열고 **E**로 포획을 선택한 뒤 **Enter**로 확정하세요. 고양이가 달아나면 다시 시도하세요. 돌아온 뒤 같은 키로 고양이를 꺼내야 보고할 수 있습니다. 마지막 명령은 별도의 예제에서 제시의 첫 사냥을 수락해 숲의 좌표를 표시합니다.

[현장 선택 시험](crt-core/tests/bn_world/native_packs.rs)은 첫 사냥과 산장의 거리 8~20, 두 번째 사냥의 거리 15~20, 정확한 지형과 네 구획을 검사합니다. 두 사냥이 같은 숲을 쓰더라도 [무리별 배치](crt-core/src/world/community/events/horde/packs.rs)와 의뢰 번호는 독립적입니다. 늑대 한 마리를 처치해 보고하면 안장과 다음 의뢰를 받습니다. 폴립 한 마리를 처치해 보고하면 제시가 말 Steve를 줍니다. 주변 세 칸 안에 말이 들어설 자리가 없으면 임무만 완료됩니다.

[고양이 운반](crt-core/src/world/community/events/horde/packs/carrier.rs)은 이 버전에서 새로 수락한 의뢰로 생성된 고양이 한 마리와 실제 닭장의 번호를 함께 추적합니다. 의뢰를 받기 전에 저장된 월드는 수락 후 산장에 한 번만 무리가 생깁니다. BN에서 이미 수락한 무리는 원래 개체를 현장에서 확인해 보고할 수 있습니다. [재시도 입력](docs/retry-cat.keys)과 [귀환 입력](docs/bring-cat.keys)을 나눠 재개해도 56,900 행동점에 같은 결과가 나옵니다.

## 도시에서 의뢰 대상 찾기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 각각 **"**로 대화를 열고 **A**와 **Enter**로 의뢰를 수락한 뒤 **"**와 **M**으로 목표를 확인합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/city_dog/test.sav --seed 42 --replay '"a."m' --save dog-v176.json
cargo run --quiet --locked -- --import-bn-world demo/city_mother/test.sav --seed 42 --replay '"a."m' --save mother-v176.json
cargo run --quiet --locked -- --import-bn-world demo/city_center/test.sav --seed 42 --replay '"a."m' --save center-v176.json
```

유실견을 찾을 때는 개 호루라기를 받습니다. 어머니를 찾아 달라는 의뢰에는 표적의 이름이 표시됩니다. 시드 42에서는 Mavis입니다. 두 의뢰의 목적지는 모두 `[116, 100, 0]`입니다. 세 번째 예제에서는 도시 안에 저장된 주택이 없어 도심 `[113, 100, 0]`이 표시됩니다.

[도시 선택](crt-core/src/world/bn_save/nearby/journal/cities.rs)은 생존자의 서브맵과 도시 중심 사이의 반올림한 거리에서 도시 크기의 12배를 뺀 값을 비교합니다. 예제에서는 중심이 더 먼 큰 도시가 선택됩니다. 지상 지형이 `house` 또는 `house_`로 시작하는 주택을 찾으며 `houseboat`는 제외합니다. [경계 시험](crt-core/tests/bn_world/native_city.rs)은 음수 좌표와 불완전한 집, 새 규칙이 없는 이전 저장을 확인합니다.

[도시 의뢰](crt-core/src/world/community/events/horde/packs/city.rs)는 수락 시점에 목표를 공개합니다. 새 표적의 이름은 BN의 여성 이름 목록에서 게임 시드로 뽑습니다. 언어를 바꿔도 이름은 같고, 이미 수락한 의뢰는 진화한 좀비의 원래 이름을 유지합니다. 원본과 난수 추첨 순서는 다를 수 있습니다.

## 유실견과 함께 돌아오기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 유실견 의뢰를 받고 집까지 걸어가서 개가 다가오기를 기다립니다. **;**로 소지품을 열고 호루라기 번호 **2**와 **A**를 눌러 개가 적을 쫓지 않게 한 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/city_dog/test.sav --seed 42 --replay-file crates/docs/find-dog.keys --save dog-trip-v177.json
cargo run --quiet --locked -- --load dog-trip-v177.json --replay-file crates/docs/lead-dog.keys --save dog-home-v177.json
```

두 번째 명령은 같은 개와 함께 세 구역 경계를 지나 의뢰인에게 돌아가 보고합니다. 개는 생존자를 보면 따라옵니다. 호루라기는 시간을 쓰지 않으며 다시 불면 공격을 허용합니다. 구역을 나설 때 개가 멀리 떨어져 있거나 움직일 수 없으면 먼저 돌아가서 기다려 주세요.

[호루라기와 이동](crt-core/src/world/dogs.rs)은 현재 구역의 우호적인 동물 중 BN의 `DOGFOOD`나 `DOG_WHISTLE` 표식이 있는 개체에 적용됩니다. 시야 밖에서도 명령이 바뀝니다. 물속에 잠겨 있을 때는 사용할 수 없습니다. [구역 이동](crt-core/src/world/community/events/horde/packs/city/escort.rs)은 의뢰에 지정된 개가 도보 출구에서 두 칸 이내이고 다음 지도의 진입 공간이 있을 때만 가능합니다. 위협 선택은 기존 우호적 소환수와 같은 여덟 칸 범위를 사용합니다.

[원본 월드 읽기](crt-core/src/world/bn_save/nearby/actors.rs)는 `monster_map`의 휴면 개체를 활성 개체 뒤에 연결합니다. [채광 계산](crt-core/src/world/bn_save/nearby/daylight.rs)은 위층이 계단으로 연결되지 않아도 그 층과 위쪽 층들의 바닥·천막을 읽어 3×3 범위의 열린 하늘을 검사합니다. 위층 기록이 없으면 지형의 지붕 정보를 사용합니다. 이미 가져온 실외 판정은 저장 시점에 고정됩니다.

[실제 BN 저장](crt-core/tests/bn_world/native_dogs.rs)과 같은 형식으로 음수 좌표와 서브맵 경계, 파손된 기록, 수중 사용과 재개를 검증합니다. BN에서 만든 비 오는 정오 예제는 동쪽으로 384칸 이동한 뒤 여덟 턴을 기다리면 17칸 떨어진 개가 접근합니다. 서쪽으로 384칸 돌아와 보고하면 77,800 행동점이 걸리고 체력은 30으로 유지됩니다. 위의 안내 예제는 별도 월드로 83,418 행동점이 걸립니다.

## 이미 받은 고양이 의뢰 이어가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 클레어가 이미 닭장을 건넸고 산장에 고양이가 한 마리 있습니다. 첫 명령은 동쪽으로 273칸, 남쪽으로 10칸 걸어가서 그 고양이를 잡은 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_assigned/test.sav --seed 42 --replay-file crates/docs/cage-cat.keys --save cat-v178.json
cargo run --quiet --locked -- --load cat-v178.json --replay-file crates/docs/bring-cat.keys --save claire-v178.json
```

두 번째 명령은 북쪽과 서쪽으로 돌아와 방생하고 보고합니다. 클레어가 약초책을 주고 닭장은 소지품에 남습니다. 이동 중 닭장을 내려놓았다면 같은 물건을 다시 주워야 합니다.

[원본 고양이](crt-core/src/world/community/events/horde/packs/carrier.rs)는 현재 지도에 있거나 `monster_map`에 저장된 개체, 서브맵의 `spawns`에서 배치한 개체 모두에 같은 의뢰 번호를 적용합니다. [포획 입력](docs/cage-cat.keys)을 재생한 뒤에는 현장에 고양이가 남지 않습니다. [귀환 입력](docs/bring-cat.keys)으로 돌아오면 닭장 2번이 비고 같은 고양이 한 마리가 클레어 옆에 나타납니다. 두 입력을 합쳐 56,700 행동점이 듭니다.

BN에서 여섯 마리와 함께 저장한 예제에서는 한 마리만 데려오며 나머지 다섯 마리는 원래 구역에 남습니다. 저장 시점의 체력, 소지품, 공격 대기 시간과 원래 위치를 보존합니다. 방향을 고르지 않으면 포획 대상과 방생 위치는 자동으로 정해집니다.

## 강아지 두 마리와 자정 맞이하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 자정 1초 전, 체력이 3인 강아지 두 마리 앞에서 시작합니다. 둘 다 우호적이고 배부르지만 두 번째 강아지만 반려동물입니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/puppies/test.sav --seed 42 --replay '' --save pup-v179.json
cargo run --quiet --locked -- --load pup-v179.json --replay . --save dog-v179.json
```

첫 명령은 시간을 보내지 않고 저장합니다. 두 번째 명령으로 한 턴을 기다리면 반려동물이 체력 11인 성견이 됩니다. 첫 번째 강아지는 그대로입니다. `monsters`에서 두 마리의 `id`, `hp`와 `evolution`을 비교할 수 있습니다.

[원본 월드 설정](crt-core/src/world/bn_save/evolution.rs)에서 진화 속도와 반복 횟수, 강제 진화 여부, 동물 성장 배율과 계절 길이를 읽습니다. [개체별 진화](crt-core/src/world/bn_save/evolution/growth.rs)는 동물의 성장일과 몬스터의 진화일을 구분합니다. 시계 보정값이 365일이어도 강아지는 실제 달력의 137일째에 자랍니다. 성장 배율이 125%이면 기본 기간 42일은 53일로 늘고 포만 효과가 지속되는 동안에는 37일로 줄어듭니다. 현재 체력은 새 최대 체력에 맞춰 내림하므로 3/8이 11/30이 됩니다.

[구역 재개](crt-core/src/world/lifecycle/native.rs)에서는 휴면 중 지난 기한을 따라 여러 번 진화할 수 있습니다. 같은 종이 다시 뽑혀도 다음 기한을 누적합니다. 처음 불러올 때 체력이 0으로 줄어든 개체도 원래 슬롯을 보존합니다. 난수는 원래 위치와 기한을 바탕으로 개체별로 계산하므로 BN의 전역 난수 순서와 다를 수 있습니다. [회귀 시험](crt-core/tests/bn_world/evolution.rs)은 설정이 없을 때와 진화를 끈 경우, 첫 활성화와 자정, 저장 직후의 중복 처리를 확인합니다.

## 이미 잡은 고양이 데려오기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 클레어의 고양이가 이미 닭장 안에 있습니다. 아래 명령으로 산장 앞에서 저장한 뒤 클레어에게 돌아갑니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_caged/test.sav --seed 42 --replay '' --save held-v180.json
cargo run --quiet --locked -- --load held-v180.json --replay-file crates/docs/bring-cat.keys --save home-v180.json
```

첫 번째 결과의 `item_instances`에서 2번 닭장의 `caged_cat`을 보세요. 고양이의 체력은 12이며 닭장을 합쳐 4.25kg입니다. 두 번째 결과에서는 고양이가 클레어 옆에 있고 빈 닭장은 250g입니다. 고양이와 닭장의 부피를 따로 더하지 않습니다.

[원본 닭장 읽기](crt-core/src/world/bn_save/cages.rs)는 생존자의 최상위 소지품에 있는 `chicken_cage`와 그 안의 `item_vars.contained_json`을 연결합니다. 현재 지원하는 대상은 진행 중인 클레어의 고양이 구조 의뢰와 연결된 살아 있는 `mon_cat`입니다. 불러올 때 원래 위치, 임무 번호나 체력이 잘못됐거나 같은 개체가 지도에 남아 있으면 거부합니다.

[운반과 방생](crt-core/src/world/community/events/horde/packs/carrier/contained.rs)은 물건 번호를 따라갑니다. 표시용 무게 대신 몸무게와 실제 장비 무게를 사용합니다. 원본과 같이 밧줄과 전지는 장비 무게에서 제외합니다. 방패를 든 채 한 손으로 잡은 닭장이 너무 무거워질 때는 다른 빈 닭장을 찾습니다. 예제에서 돌아와 보고하기까지 28,400 행동점이 듭니다.

[파손과 소모 검사](crt-core/src/world/community/field/tests/claims/animals/carriers/payload.rs)는 제작과 납품에서 빈 닭장을 먼저 고릅니다. CRT에서는 가득 찬 닭장이 무기로 쓰이다가 부서지면 추가 시간을 쓰지 않고 같은 고양이가 인접한 빈칸으로 나옵니다. 주위가 전부 막혀 있으면 나올 곳이 생길 때까지 닭장을 최대 손상 상태로 유지합니다.

## 고양이를 놓을 칸 고르기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 고양이를 데리고 산장에서 돌아온 뒤 서쪽에 놓으려 합니다. 그 칸에 클레어가 있어 고양이가 닭장에 남습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_caged/test.sav --seed 42 --replay-file crates/docs/blocked-cat.keys --save blocked-v181.json
cargo run --quiet --locked -- --load blocked-v181.json --replay '"el."c.' --save home-v181.json
```

두 번째 명령의 `"el.`은 동쪽 빈칸에 고양이를 놓고 `"c.`은 클레어에게 보고합니다. 직접 진행할 때는 **"**와 **E**를 누르고 **H**(서쪽), **L**(동쪽), **N**(남동쪽) 등으로 방향을 고른 뒤 **Enter**로 확정하세요. 잡으려던 고양이가 달아나면 한 턴이 지납니다. 방생할 칸이 막혔을 때는 시간이 지나지 않습니다.

[포획 판정](crt-core/src/world/community/events/horde/packs/carrier/capture.rs)은 우호 여부와 현재 체력 비율을 사용합니다. 체력이 가득 찬 야생 고양이는 성공 확률이 10분의 1입니다. 성공, 방생, 막힌 칸 확인은 시간을 쓰지 않고 도망쳤을 때만 100 행동점이 듭니다. 동물의 원래 슬롯과 시각 및 포획 이력으로 난수를 따로 계산하므로 같은 시드의 BN과 시도 횟수가 다를 수 있습니다.

[서쪽 칸이 막힌 예제](docs/blocked-cat.keys)는 28,300 행동점에서 저장합니다. 동쪽에 놓고 보고하면 총 28,400 행동점입니다. `cat_report`의 `outcome`은 `blocked`, `escaped`, `captured`, `released` 중 하나입니다. v0.180.0 및 이전 저장은 기존 자동 배치와 행동 비용을 유지합니다.

## 위층에서 개 호루라기 불기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령에서 **]**로 위층에 올라가 `;2a`로 개 호루라기를 불고 네 턴 기다립니다. 아래층의 구조견과 반려견은 화면에 보이지 않아도 소리를 듣습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/dog_stairs/test.sav --seed 42 --replay '];2a....' --save upstairs-v182.json
cargo run --quiet --locked -- --load upstairs-v182.json --replay '["u.'
```

저장을 다시 열어 **[**로 내려가면 두 마리 모두 주인을 따라오며 먼저 공격하지 않습니다. `"u.`로 구조한 개를 돌려주면 의뢰가 끝납니다. 계단 위에 있던 개는 주변의 빈칸으로 비켜납니다. 비킬 곳이 없으면 제자리에서 시간이 흐르지 않습니다.

[동물의 이동 조건](crt-core/src/world/dogs/followers.rs)은 호루라기로 바꾸는 전투 명령과 독립적입니다. 예제에서 위층에 저장할 때 500 행동점, 돌아와 보고하면 700 행동점입니다. 원래 체력이 10과 20인 개가 모두 남고 의뢰 번호 7이 완료됩니다. `stairs.animals_staying`은 현재 층에서 보이는 동물 수입니다.

`demo/dog_waiting`에서는 두 턴이 지나면 기다리던 개만 따라옵니다. `demo/dog_landing`에서는 계단 위의 개가 북서쪽으로 비켜납니다. `demo/dog_blocked`처럼 사방이 막히면 CRT는 계단 이동을 거절합니다. 이 경우 원본에서 관찰된 오류와 개체 겹침을 피합니다.

## 밧줄을 골라 개 이끌기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 **_**로 이동 메뉴를 열고 **6**으로 동쪽의 주니퍼를 고릅니다. **]**로 두 번째 밧줄을 고른 뒤 **J**로 채웁니다. `_6k`로 개를 묶고 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/dog_leash/test.sav --seed 42 --replay '_6]j_6k' --save tied-v183.json
cargo run --quiet --locked -- --load tied-v183.json --replay '_6e_6e_6j'
```

두 번째 명령은 `_6e`로 묶인 개를 풀어 이끌고, 같은 키로 이끌기를 멈춘 뒤 `_6j`로 줄을 회수합니다. 매번 같은 밧줄이 돌아옵니다. **K**로 묶거나 풀어도 줄은 개에게 남습니다. 옆에 있는 다른 개는 우호적이지만 반려견이 아니어서 목줄 메뉴가 열리지 않습니다.

[목줄](crt-core/src/world/dogs/leash.rs)은 `TIE_UP`이 있는 밧줄만 사용합니다. 뭉쳐 저장된 짧은 밧줄은 하나씩 구분합니다. 긴 밧줄 `rope_30`이나 짧은 끈은 이 조건을 만족하지 않습니다. 원본의 `tied_item`은 가방에 든 여분과 별개입니다. `demo/dog_tied`는 묶인 채 시작하며 `demo/dog_no_rope`에서는 사용할 줄이 없습니다.

예제에서 플라스틱 밧줄 번호는 3입니다. 같은 층에서 이끌면 네 칸을 초과할 때 접근 비용이 추가로 줄고, 이동 후 여덟 칸을 초과하면 줄을 손에서 놓습니다. 줄은 개에게 남습니다. 줄을 채워도 직접 이끌지 않으면 층을 바꿀 때 동물이 출발 층에 남습니다.

## 이름을 입력하다가 저장하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령에서 **_**, **6**, **N**으로 동쪽 개의 이름 입력란을 열고 ‘온’까지 입력한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_orders/test.sav --seed 42 --replay '_6n온' --save name-v184.json
cargo run --quiet --locked -- --load name-v184.json --replay '빛._4o'
```

불러와서 ‘빛’을 입력하고 **Enter**로 확정하면 이름이 ‘온빛’으로 바뀝니다. 이어서 `_4o`로 서쪽의 스카우트 드론만 전투를 멈추게 합니다. 같은 명령으로 전투를 재개합니다. 개들은 개별 전투 명령 대신 호루라기에 반응합니다.

[이름과 전투 명령](crt-core/src/world/dogs/orders.rs)은 원본 의뢰의 이름과 대상 번호를 보존합니다. 이름은 20표시칸 안에서 최대 256바이트까지 받습니다. 한글 음절은 열 자까지 입력할 수 있습니다. **Backspace**로 한 글자를 지울 수 있고 **Esc**나 빈 입력은 기존 이름을 유지합니다. 입력 중에는 **Q**와 **R**도 글자입니다. 리플레이에서는 마침표로 입력을 확정합니다.

명령을 받는 조건은 `CAN_BE_ORDERED`입니다. `demo/pet_docile`에서 스카우트는 처음부터 적을 무시하며 `_4o`를 누르면 다시 전투에 참여합니다. 남쪽의 에코 드론은 어느 경우에도 원래 명령을 유지합니다.

## 개에게 가방 달아 주기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **_**와 **6**으로 동쪽 개를 고른 뒤 **A**를 누르세요. **[**과 **]**로 착용 중인 배낭과 소지한 가방을 둘러볼 수 있습니다. 첫 명령은 세 번째 가방인 핸드백을 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_bag/test.sav --seed 42 --replay '_6a[' --save purse-v185.json
cargo run --quiet --locked -- --load purse-v185.json --replay '._6a.'
```

두 번째 명령은 선택한 핸드백을 개에게 달고 다시 벗깁니다. 장착과 해제에 각각 200행동점이 들고 같은 핸드백이 주인의 발밑에 놓입니다. 가방에 물건이 있으면 먼저 비우는 데 200행동점이 더 듭니다. 목줄은 그대로 남습니다.

[가방 장비](crt-core/src/world/dogs/bags.rs)는 원본의 `storage_item`, `inv`, `armor_item`, `tack_item`, `tied_item`과 배터리를 구분합니다. `demo/pet_packed`에서는 `_6a]`로 두 번째 물건을 확인할 수 있습니다. 이 3 L 허리 가방에는 돌과 밧줄이 들어 있습니다. 두 물건의 부피는 610 mL이고 가방을 포함한 무게는 988 g입니다. 목줄과 배터리는 적재 무게에 포함되지 않습니다.

`has_bag` 효과만 남은 옛 저장 파일에는 실물 가방을 만들지 않습니다. 원본 장비를 해제한 뒤 다시 달면 같은 물건 번호를 유지하고 사망할 때에는 남아 있는 물건만 떨어집니다.

## 반려견에게 짐 맡기기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **_**, **6**, **A**로 동쪽 개의 가방을 여세요. **S**로 넣기, **T**로 꺼내기, **D**로 전부 내려놓기를 고릅니다. **[**과 **]**로 물건을 골라 **Enter**로 확정하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_stash/test.sav --seed 42 --replay '_6as._6as._6at]' --save stash-v186.json
cargo run --quiet --locked -- --load stash-v186.json --replay '._6as._6ad.'
```

첫 명령은 돌과 밧줄을 맡기고 두 번째 물건을 선택한 채 저장합니다. 다음 명령은 밧줄만 꺼내 다시 넣고 두 물건을 모두 발밑에 내려놓습니다. 가방과 목줄은 개에게 남습니다.

[짐을 맡기는 동작](crt-core/src/world/dogs/bags/storage.rs)은 한 번에 선택한 물건 한 묶음을 옮깁니다. 빈 부피와 남은 적재 무게를 함께 확인합니다. 예제에서 돌은 112행동점, 밧줄은 118행동점이 들어 처음 저장할 때까지 230행동점을 씁니다. 하나를 꺼내는 데는 시간이 들지 않습니다. 밧줄을 다시 넣고 가방을 비우면 총 548행동점이 됩니다.

`demo/pet_full`의 가방에는 돌 열두 개가 들어 있습니다. `_6at[.`로 마지막 돌만 꺼내면 부피가 3,000 mL에서 2,750 mL로 줄고 나머지 열한 개의 순서가 유지됩니다. 여러 종류를 한꺼번에 고르거나 [한 묶음에서 일부만 맡기려면](#반려견에게-물건을-나눠-맡기기) 가방 화면에서 **M**을 누르세요.

## 목줄을 잡고 위층으로 가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 시더의 목줄을 잡고 **]**로 올라갑니다. 네 턴 기다리고 서쪽으로 한 칸 움직인 뒤 다시 네 턴을 기다립니다. 이때 시더는 아직 아래층에 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/led_up/test.sav --seed 42 --replay ']....h....' --save led-v187.json
cargo run --quiet --locked -- --load led-v187.json --replay 'h'
```

저장한 게임을 열어 **H**로 한 칸 더 서쪽으로 가면 시더가 위층 계단에 나타납니다. `demo/led_down`에서 `[hh`로 내려가는 길도 확인할 수 있습니다. `demo/led_loose`에서는 `_6e`로 줄을 놓은 뒤 `]hh`를 누르면 시더가 아래층에 남습니다.

[반려동물의 계단 이동](crt-core/src/world/dogs/stairs.rs)은 출발 층에서 계단까지 가는 길과 도착 층의 빈자리를 확인합니다. 원본 예제의 반려견은 자신의 이동력을 사용하며 주인과 동시에 층을 바꾸지 않습니다. 예제에서 처음 저장할 때는 1,000행동점, 도착을 확인할 때는 1,100행동점이 지납니다.

원본의 무작위 배회는 아직 흉내 내지 않습니다. BN에서 동물이 기다리다가 옆으로 움직이면 도착 시점이 달라질 수 있습니다. v0.186.0까지의 저장을 불러오면 이전 층의 동물이 따라오지 않습니다.

## 반려견에게 갑옷 입히기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 시더는 동쪽에 있습니다. **_**와 **6**으로 시더를 선택하고 **I**로 방어구 목록을 엽니다. **]**로 두 번째 갑옷을 고른 상태에서 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_armor/test.sav --seed 42 --replay '_6i]' --save suit-v188.json
cargo run --quiet --locked -- --load suit-v188.json --replay '.' --save fitted-v188.json
cargo run --quiet --locked -- --load fitted-v188.json --replay '_6i.'
```

첫 번째로 불러올 때 **.**으로 가죽 갑옷을 입힙니다. 두 번째로 불러와 `_6i.`를 누르면 갑옷이 시더의 발밑에 놓입니다. 가방 속 돌과 목줄은 그대로입니다. `demo/pet_burdened`에서는 남은 하중이 갑옷 무게와 같아 입힐 수 없습니다.

[동물 방어구](crt-core/src/world/dogs/armor.rs)는 체형, 부피와 남은 하중을 확인합니다. 예제의 반려견이 든 짐은 772g에서 3,772g으로 늘어납니다. 가죽 갑옷은 타격·절단·총탄 피해를 각각 8, 찌르기 피해를 6 줄입니다. 산성과 열 피해는 줄이지 못합니다. 장착과 탈거에는 각각 200행동점이 듭니다.

BN 저장에 장비만 있으면 착용 효과가 복구됩니다. 옛 저장에 효과만 남아 있으면 슬롯이 차 있어도 방어력은 없으며 떨어뜨릴 장비도 없습니다. v0.187.0까지의 플레이 기록은 원래 규칙으로 재개합니다.

## 반려동물에게 먹이 주기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `_6w`로 동쪽에 있는 시더에게 줄 먹이를 고릅니다. **[**를 눌러 목록의 끝으로 가면 개 사료 두 개 중 4번이 선택됩니다. 첫 명령은 먹이를 건네기 전에 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_meal/test.sav --seed 42 --replay '_6w[' --save meal-v189.json
cargo run --quiet --locked -- --load meal-v189.json --replay '._6w'
```

저장한 게임을 열어 **.**으로 건네고 `_6w`로 목록을 다시 열면 3번 개 사료와 고양이 사료가 남아 있습니다. 다시 **]**와 **.**을 누르면 배부른 시더에게 더 줄지 묻습니다. **N**은 거절하고 **.**은 한 번 더 줍니다. 먹이 선택 중에 **Esc**를 누르면 시간을 쓰지 않고 돌아갑니다.

[먹이 주기](crt-core/src/world/dogs/feeding.rs)는 BN의 사료 분류, 길들이기에 필요한 특성·기술과 먹이 한 회분을 확인합니다. 맞지 않는 사료를 건네거나 다시 먹일지 묻는 단계에서 거절하면 100행동점을 쓰고 사료가 남습니다. `demo/pet_diet`와 `demo/pet_fed`에서 각각 확인할 수 있습니다. 개로 위장한 괴물은 손을 물거나 먹이를 빼앗을 수 있습니다.

포만 효과는 최대 24시간입니다. 교감에 성공하면 친밀도가 한 단계 오르고 효과 시간이 8시간 늘어납니다. 효과가 남아 있을 때 다시 오를 확률은 3분의 1입니다. 친밀도가 10에 도달하면 생존자의 원본 번호를 기록합니다. 이미 다른 생존자와 유대가 맺어진 동물은 그 번호를 유지합니다. 난수 순서는 원본과 다를 수 있습니다. 주민과 환각에 먹이를 주는 행동은 지원하지 않습니다.

## 반려견과 놀기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `_6y`로 동쪽에 있는 시더에게 놀자고 합니다. **X**로 10초만 놀고 같은 메뉴를 다시 열어 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_play/test.sav --seed 42 --replay '_6yx_6y' --save play-v190.json
cargo run --quiet --locked -- --load play-v190.json --replay '._6y'
```

첫 명령이 끝나면 시더의 친밀도가 1이 되고 사기는 그대로입니다. 불러온 뒤 **.**을 누르면 남은 시간만큼 놀고 사기가 오릅니다. `demo/pet_playing`과 `demo/pet_paused`에서는 각각 진행 중이거나 중단해 둔 놀이를 `_6y.`로 마칠 수 있습니다.

[놀이](crt-core/src/world/dogs/play.rs)는 BN에서 `CANPLAY`가 있는 반려동물과 할 수 있습니다. 시작할 때 교감을 시도하고 완료할 때 사기가 3~10 오릅니다. 같은 종류의 사기 보너스는 최대 10이고 25분이 지나면 줄어들기 시작해 5시간 뒤 사라집니다. 이 예제에서는 10초 뒤 작업량이 11,500 남고, 마치면 총 125초가 지나 사기가 8 오릅니다.

[원본 활동 가져오기](crt-core/src/world/bn_save/nearby/pet_play.rs)는 진행 중인 활동이나 보류 목록의 첫 번째 활동에서 함께 놀던 동물의 좌표를 찾습니다. 같은 개체를 여러 번 가리키는 재개 기록도 한 건으로 처리합니다. 동물을 찾을 수 없거나 작업량을 해석할 수 없으면 경고를 남기고 활동을 제외합니다. 놀이 시간과 사기 보너스의 난수 순서는 BN과 다를 수 있습니다.

## 반려동물 훈련하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 동쪽에 있는 시더는 배가 부른 상태입니다. `_6+`를 입력해 훈련 조건을 확인하세요. **X**를 누르면 최대 10초간 훈련하고 멈춥니다. 아래 첫 명령은 그때 훈련 화면을 다시 열고 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_train/test.sav --seed 42 --replay '_6+x_6+' --save train-v191.json
cargo run --quiet --locked -- --load train-v191.json --replay '._6+'
```

이어서 **.**이나 **Enter**를 누르면 남은 훈련을 마칩니다. 이 예제에서 시더는 훈련 1레벨에 도달합니다. 현재 체력은 30이고 최대 체력은 36입니다. 원래 월드에서 중단한 훈련은 `demo/pet_lesson`에서, 유대를 맺은 개의 마지막 단계는 `demo/pet_bonded`에서 `_6+.`로 마칠 수 있습니다.

[훈련](crt-core/src/world/dogs/training.rs)을 시작하거나 다시 맡기려면 동물이 배불러야 하고, 훈련 가능한 레벨과 생존자의 기술을 확인해야 합니다. 시더는 생존술 3 이상이 필요합니다. 기본 작업량은 360,000입니다. 속도가 바뀌면 한 시간보다 더 걸릴 수 있습니다. 기술 조건을 충족한 채 마치면 성공 여부와 관계없이 포만 효과가 사라지고 교감을 시도합니다. 유대를 맺은 당사자가 가르칠 때는 성공 판정에 쓰는 기술 점수가 두 배입니다. BN과 난수 순서는 다를 수 있습니다.

훈련은 최대 체력과 명중·회피에 영향을 줍니다. 개의 최대 체력은 30에서 36, 43, 51로 늘어납니다. 말은 1레벨에 최대 체력이 90에서 108로 늘고 `COMBAT_MOUNT`를 얻습니다. [원본의 개체별 플래그](crt-core/src/world/bn_save/monsters/flags.rs)는 BN 저장 형식 30에 맞춰 숫자 148개를 이름으로 변환합니다.

## 말이 적을 보고 멈출 때

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 윌로가 동쪽의 적을 보고 있습니다. **L**로 다가가면 윌로가 멈추지만 **H**로 물러날 수 있습니다. **_**를 눌러 말이 거부하는 방향과 적 한 명당 가장 높은 낙마 확률을 확인하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_refusal/test.sav --seed 42 --replay 'l' --save balk-v192.json
cargo run --quiet --locked -- --load balk-v192.json --replay 'h'
cargo run --quiet --locked -- --import-bn-world demo/mount_trained/test.sav --seed 42 --replay 'l'
cargo run --quiet --locked -- --import-bn-world demo/mount_spooked/test.sav --seed 42 --replay '.....' --save fall-v192.json
cargo run --quiet --locked -- --load fall-v192.json --replay '.'
```

세 번째 명령에서는 전투 훈련을 받은 윌로가 동쪽으로 한 칸 갑니다. 마지막 두 명령은 안장 없이 다섯 번 기다린 뒤 저장하고 한 번 더 기다립니다. 이 시드에서는 기승자가 오른발을 다치고 말 옆에 떨어집니다.

[기승 중 공포](crt-core/src/world/mounts/fear.rs)는 `PLAYER_CLOSE`에 겁을 내는 동물에 적용합니다. 보이는 적이 15칸 이내에 있으면 거리를 좁히는 걸음을 거부합니다. 10칸 이내에서는 매초 적마다 크기, 안장, 동물 공감, 힘과 민첩, 생존술과 운전 기술을 반영해 낙마를 판정합니다. `COMBAT_MOUNT`가 있으면 두 반응 모두 일어나지 않습니다.

거부 비용은 20행동점입니다. 예제에서 기승 속도는 300이므로 7행동점이 지납니다. 안장 없는 예제의 낙마 피해는 17이고 하차와 일어서기 시도에 250행동점이 추가됩니다. 난수 순서가 BN과 달라 낙마 시점과 피해는 달라질 수 있습니다. 주위에 내릴 수 있는 칸이 없으면 같은 칸에 두 개체가 겹치지 않도록 기승을 유지합니다.

## 동물을 타고 계단 오르기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **]**로 위층에 갔다가 **[**로 돌아옵니다. 작은 생존자가 타고 있는 핍은 계단을 오르내릴 수 있는 개입니다. 이동 화면 **M**에서 타고 있는 동물이 이 통로를 이용할 수 있는지 확인하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_stairs/test.sav --seed 42 --replay ']' --save ride-v193.json
cargo run --quiet --locked -- --load ride-v193.json --replay '['
cargo run --quiet --locked -- --import-bn-world demo/mount_ladder/test.sav --seed 42 --replay ']['
cargo run --quiet --locked -- --import-bn-world demo/mount_push/test.sav --seed 42 --replay ']n' --save push-v193.json
cargo run --quiet --locked -- --load push-v193.json --replay ']y'
cargo run --quiet --locked -- --import-bn-world demo/mount_aligned/test.sav --seed 42 --replay ']'
```

네 번째 명령에서는 위아래 계단이 한 칸 어긋나 있고 좀비가 위쪽 계단을 막고 있습니다. **N**이나 **Esc**로 취소하면 제자리에 머뭅니다. 다시 **]**를 누르고 **Y**로 동의하면 핍과 함께 좀비 옆으로 빠져나갑니다. 좀비는 계단에 남습니다. 마지막 명령처럼 두 계단의 위치가 일치하면 **]** 한 번으로 바로 옆 칸에 도착합니다.

[층 이동 조건](crt-core/src/world/mounts/travel.rs)은 출발하는 칸을 기준으로 확인합니다. 계단에는 `MOUNTABLE_STAIRS`, 사다리처럼 `DIFFICULT_Z`가 있는 칸에는 `MOUNTABLE_LADDER`가 필요합니다. 나는 동물은 두 통로를 모두 이용합니다. 예제의 말은 두 곳 모두에서 내려야 하고 개는 사다리 앞에서 내려야 합니다. 세 번째 명령에서는 벌을 탄 채 사다리를 왕복합니다. 통로가 비어 있으면 BN에서 측정한 대로 별도 행동점을 쓰지 않습니다.

[적이 막은 계단](crt-core/src/world/bn_save/nearby/floors/push.rs)에서는 안전한 인접 칸을 먼저 찾습니다. 층마다 계단 좌표가 다르면 통과 여부를 묻습니다. 동의할 때 시간, 기승한 동물, 상대와 양쪽 계단 및 착지 위치를 다시 확인합니다. 확인 대화창을 연 채 저장해도 동의는 기록되지 않습니다. 통과 비용은 20행동점이고 예제의 속도 150에서는 14행동점이 지납니다.

## 반려견에게 물건을 나눠 맡기기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `_6am`으로 동쪽 반려견의 가방에서 여러 물건을 고릅니다. **[**과 **]**로 물건을 바꾸고 숫자로 수량을 입력하세요. **Backspace**는 마지막 숫자를 지웁니다. **X**나 공백으로 한 묶음 전체를 선택하거나 해제합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_multi/test.sav --seed 42 --replay '_6am2]1' --save pack-v194.json
cargo run --quiet --locked -- --load pack-v194.json --replay '2]x.'
cargo run --quiet --locked -- --import-bn-world demo/pet_limited/test.sav --seed 42 --replay '_6am2]x.'
```

첫 명령은 붕대 두 개를 고르고 탄약 수량에 첫 자리 **1**을 입력한 채 저장합니다. 이어서 **2**를 눌러 12발로 만들고, 다음 줄의 돌도 골라 **.**이나 **Enter**로 맡깁니다. 마지막 예제에서는 밧줄이 들어갈 자리가 없어 붕대만 옮깁니다. 확정 전에 **A**나 **Esc**를 누르면 짐을 옮기지 않고 가방 화면으로 돌아갑니다.

[가방에 넣을 물품](crt-core/src/world/dogs/bags/stash.rs)은 선택한 순서대로 남은 부피와 허용 무게를 확인합니다. 넘치는 항목을 건너뛰고 다음 물건을 계속 검사합니다. 실제로 옮길 때에는 손에 든 무기를 먼저 처리하고, 소지품과 착용 장비를 BN 순서에 맞춰 정렬합니다. 벗은 가방에 함께 담을 수 있는 소지품에는 추가 비용이 들지 않습니다.

첫 예제에서 옮긴 물건의 부피는 366 mL이고 317행동점이 듭니다. 마지막 예제에서는 250 mL의 빈 공간에 붕대 두 개가 들어갑니다. 부피는 56 mL, 무게는 140 g이고 102행동점이 듭니다. [나눈 묶음](crt-core/src/world/items/vehicle.rs)에서 남은 물건은 기존 번호를 유지합니다. 동물에게 맡긴 분량은 새 번호를 받고 원래 묶음의 부패 상태를 이어받습니다.

## 맡기던 짐 이어서 옮기기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. BN에서 저장할 때 돌, 탄약 일곱 발과 밧줄을 아직 가방에 넣지 못했습니다. **_**로 남은 물건과 행동력을 확인하세요. **X**로 한 턴을 진행하거나 **Y**, **Enter**, **.** 중 하나로 끝까지 옮길 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_pending/test.sav --seed 42 --replay '_x_' --save pending-v195.json
cargo run --quiet --locked -- --load pending-v195.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/pet_cancel/test.sav --seed 42 --replay '_n'
cargo run --quiet --locked -- --import-bn-world demo/pet_spill/test.sav --seed 42 --replay '_y'
```

첫 명령은 돌만 옮기고 남은 작업을 연 채 저장합니다. 이어서 탄약과 밧줄을 옮기면 주인에게 43발이 남습니다. **Esc**는 창만 닫고, 세 번째 명령의 **N**은 남은 작업을 취소합니다. 마지막 예제에서는 가방이 이미 가득 차서 못 넣은 물건이 개가 서 있는 칸에 놓입니다.

[원본 작업 가져오기](crt-core/src/world/bn_save/nearby/pet_stash.rs)는 생존자의 현재 `ACT_STASH`가 같은 층의 인접한 반려동물과 실물 가방을 가리키는지 확인합니다. 원본 물건의 참조 번호로 묶음을 찾고, 저장된 분량과 처리 순서를 따릅니다. 물건을 찾지 못하거나 가져오는 과정에서 묶음 형태가 바뀌면 경고와 함께 해당 작업만 제외합니다. 대기 목록에 남은 작업은 재개하지 않습니다.

[작업 진행](crt-core/src/world/dogs/bags/activity.rs)은 원본 행동력 잔액을 이어받습니다. 잔액이 양수이면 새 턴을 기다리지 않고 시작합니다. 예제에서는 −8로 시작해 첫 턴에 100을 받고 돌을 옮기는 데 112를 써서 −20이 됩니다. 이미 꺼낸 장비에 딸린 무료 물품은 잔액이 소진된 턴에 함께 처리합니다. 새로 선택할 때는 들어갈 수 없는 물건을 미리 건너뜁니다. 이미 시작한 작업에서는 옮길 때마다 가방을 다시 확인하고, 들어가지 않는 분량만 동물 발밑에 둡니다.

## 말 위에서 싸우기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 윌로를 탄 채 **L**로 동쪽 좀비를 공격합니다. **?**로 전투 기록을 열고 저장한 뒤 다시 열어 한 번 더 공격하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_strike/test.sav --seed 42 --replay 'l?' --save strike-v196.json
cargo run --quiet --locked -- --load strike-v196.json --replay '?l'
cargo run --quiet --locked -- --import-bn-world demo/mount_guard/test.sav --seed 42 --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/foot_guard/test.sav --seed 42 --replay '.?'
```

두 번 공격하면 좀비의 체력이 80에서 73으로, 다시 61로 줄어듭니다. 윌로는 제자리에 있고 체력은 90입니다. 마지막 두 명령에서는 같은 적의 공격을 말 위에서 한 번, 땅에서 한 번 받습니다. 적의 명중 굴림은 35입니다. 말 위에서는 회피 굴림이 20이라 피해 11을 받고, 걸을 때는 40이라 피합니다. **_**를 누르면 기승에 따른 회피 보정과 적용 시점을 볼 수 있습니다.

[기승 전투](crt-core/tests/bn_world/mounts/combat.rs)에서는 기수의 무기와 지구력으로 공격하고 경과 시간은 동물의 속도로 계산합니다. BN의 맨손 공격 예제에서는 행동점 56과 지구력 50을 씁니다. 속도 100에서는 56행동점, 속도 300인 말을 타면 19행동점이 지납니다. 기수가 있는 칸을 공격한 적은 기수를 노립니다. 아래 예제에서 말을 직접 겨냥했을 때의 피해와 탑승형 로봇의 공격도 확인할 수 있습니다.

기승하면 다음 턴에 회피가 4 줄고, 내리면 다음 턴에 원래대로 돌아옵니다. 낙마할 때도 직전의 회피로 피해를 계산합니다. [BN 저장 읽기](crt-core/src/world/bn_save/nearby/rider.rs)는 회피 보정의 합계와 행동력, 동물의 위치와 상태를 함께 확인합니다. 장비나 특성 등 다른 보정이 섞이거나 후보가 여럿이면 현재 탑승 상태를 기준으로 삼습니다. 원본에는 보정의 출처가 없어 같은 합계와 대기 시간이 우연히 겹친 경우까지 구별할 수는 없습니다. CRT 저장은 이번 턴의 보정을 따로 보존합니다.

## 반려동물 한 칸 밀어내기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만든 뒤 **_**와 **6**으로 동쪽의 시더를 선택하세요.
**>**를 누르면 시더가 동쪽으로 한 칸 밀려납니다. 생존자는 제자리에 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/push_dog/test.sav --seed 42 --replay '_6' --save push-v197.json
cargo run --quiet --locked -- --load push-v197.json --replay '>'
cargo run --quiet --locked -- --import-bn-world demo/push_wall/test.sav --seed 42 --replay '_6>'
```

마지막 예제에서는 벽에 막혀 시더가 움직이지 않습니다. 생존자는 두 경우 모두 30행동점을 씁니다.
`push_occupied`에서는 다른 개가 길을 막고, `push_tied`에서는 밀어낸 개에게 밧줄이 그대로 남습니다.
우호적인 드론은 `push_drone`에서 `_3>`로 남동쪽으로 밀 수 있습니다.

개는 바닥에 불이나 전기 불꽃이 남아 있으면 그 칸으로 밀리지 않습니다. BN 저장에서 불러온 전기 불꽃은 마법 모드 없이도 작동합니다. 강도 1이고 경과 시간이 0인 불꽃은 2초 뒤 사라지며 그때 다시 밀 수 있습니다.

[밀기](crt-core/src/world/dogs/push.rs)는 동물이 실제로 이동해야 이동 비용을 차감합니다. 지상에서는 출발지와 도착지의 이동 비용을 함께 계산합니다. 같은 층을 나는 드론은 대각선으로 밀어도 100행동점을 씁니다. 시야에 있는 동물이 아직 갚지 못한 이동 비용은 `move_debt_hundredths`에 행동점의 100분의 1 단위로 표시합니다. 다음 행동까지 지난 시간과 동물의 속도만큼 줄어듭니다.

[BN 저장 변환](crt-core/src/world/bn_save/monsters.rs)은 우호적 개체의 음수 행동력에 양수인 분수 잔량을 더한 뒤 남은 비용을 기록합니다. v0.196.0까지의 저장은 원래 명령과 이동 규칙을 유지합니다. 이 기능은 가져온 BN 월드에서 쓸 수 있습니다.

## 말이 공격받을 때

`horse_melee`와 `horse_acid`에서 거대 민달팽이 두 마리가 말을 겨냥합니다. **.** 으로 기다린 뒤 **?** 로 전투 기록을 열어 조준 대상과 화살표 오른쪽의 실제 방어자를 비교하세요.
`horse_melee`에서 첫 공격은 기수가 맞고 두 번째 공격에는 말의 체력이 1 줄어듭니다.
`horse_acid`에서는 투사체 경로와 표적 크기, 탄도 오차를 확인하세요. 빗나간 산성액도 떨어진 곳에 웅덩이를 만듭니다.
`horse_sap`에서는 비올란테가 뱉은 수액이 헐크 한 마리를 지나 말 옆의 헐크를 느리게 합니다. `horse_bile`에서는 부머가 사선 전체에 담즙을 뿌립니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/horse_melee/test.sav --seed 42 --replay '.' --save horse-v199.json
cargo run --quiet --locked -- --load horse-v199.json --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/horse_acid/test.sav --seed 42 --replay '..?'
cargo run --quiet --locked -- --import-bn-world demo/horse_sap/test.sav --seed 42 --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/horse_bile/test.sav --seed 42 --replay '.?'
```

## 착유와 털 깎기

`milk`에서 **_**와 **6**으로 동쪽의 양을 선택하세요. **,** 로 착유를 열고 **[** 와 **]** 로 용기를 고릅니다. **X**로 10초씩 진행하거나 **.** 으로 끝낼 수 있습니다.
작업 도중에는 **_**로 돌아와 **N**으로 취소하거나 계속하세요. 아래 예제에서는 두 번째 병에 생우유 2회분을 받고 양에게 3회분이 남습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/milk/test.sav --seed 42 --replay '_6,]x' --save milk-v199.json
cargo run --quiet --locked -- --load milk-v199.json --replay '_.'
cargo run --quiet --locked -- --import-bn-world demo/shear/test.sav --seed 42 --replay '_x_.'
```

새로 털을 깎으려면 양을 선택한 뒤 **X**와 **.** 을 누르세요. 마지막 예제는 BN에서 하던 털 깎기를 이어 갑니다. 전동 가위의 전력이 75에서 50으로 줄고 발밑에 양털 22개가 놓입니다.
겨울에는 새로 털을 깎을 수 없고 깎은 뒤에는 한 계절을 기다려야 합니다. 작업 때문에 임시로 묶은 줄만 풀립니다.

용기가 없어도 **_**, **6**, **,** 로 착유를 열 수 있습니다. **E**로 한 번 마시거나 **G**로 바닥에 부으세요.
**1–9**로 위치를 고릅니다. **5**는 발밑입니다. 처음에는 전량이 선택됩니다. **]** 를 두 번 누르면 2회분이 됩니다. **.** 으로 확정하세요.
수량을 고르다가 저장할 수 있습니다. **Esc**로 용기 목록에 돌아가거나 **N**으로 진행 중인 작업을 취소할 수 있습니다. 취소하면 젖은 양에게 남습니다.
바닥에 부으면 주울 수 없는 우유 웅덩이가 생깁니다. 욕조처럼 액체를 담을 수 있는 곳에 부으면 그 자리에 우유가 남습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/milk_drink/test.sav --seed 42 --replay '_6,x_e'
cargo run --quiet --locked -- --import-bn-world demo/milk_pour/test.sav --seed 42 --replay '_6,g2]]' --save pour-v199.json
cargo run --quiet --locked -- --load pour-v199.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/milk_spill/test.sav --seed 42 --replay '_6,._g5.'
```

## 탑승형 로봇 조종

v0.200.0부터는 정지한 기체와 작업 로봇도 깨울 수 있습니다. 로봇을 선택하고 **-** 로 보안 카드 메뉴를 연 뒤 **.** 으로 카드를 긁으세요. 군용 플래그가 있는 로봇(전투·정찰 기체와 운반 로봇)에는 군용 ID 카드, 그 밖의 로봇(운반형 기체와 청소 로봇)에는 산업용 ID 카드가 필요합니다. 동물이나 기체에 탄 채로도 카드를 긁을 수 있습니다. 카드 한 장을 쓰고 100행동점이 지납니다. 기체는 조종사를 기다리고 다른 로봇은 생존자를 따라옵니다. 카드가 없으면 필요한 카드 이름만 알려 주고 시간은 지나지 않습니다.
우호적인 로봇을 선택하고 **-** 로 배터리 메뉴를 여세요. **.** 으로 장착하거나 분리합니다. 내장 무기가 있는 기체는 손을 비운 뒤 **M**으로 탑승하세요.
걷기는 전력 2, 웅크려 이동하면 1, 달리면 3을 씁니다. **_**와 내릴 방향을 누르고 **D**로 하차하세요. 분리한 배터리는 생존자의 발밑에 놓입니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mech_card/test.sav --seed 42 --replay '_6-._6-._6m'
cargo run --quiet --locked -- --import-bn-world demo/bot_card/test.sav --seed 42 --replay '_2-._6-.4444....'
cargo run --quiet --locked -- --import-bn-world demo/mech/test.sav --seed 42 --replay '_6-._6ml' --save pilot-v199.json
cargo run --quiet --locked -- --load pilot-v199.json --replay '_4d_6-.'
cargo run --quiet --locked -- --import-bn-world demo/mech_burst/test.sav --seed 42 --replay '_6-._6m*m6.'
```

마지막 예제는 **\*** 로 조준하고 **M**으로 자동 사격을 고른 뒤 동쪽으로 발사합니다. 전투형의 레이저는 한 발에 전력 50을 써서 149로 두 발을 쏘고 49가 남습니다.
정찰형과 전투형은 기체를 조준한 공격에서 조종사를 보호합니다. 운반형은 조종석이 열려 있어 조종사도 맞을 수 있습니다.

**_**로 다음 충전 시각과 충전량을 확인하세요. 원자 전지는 12분마다 200씩, 최대 100,000까지 충전됩니다. `mech_charge`에서 한 턴 기다리면 99,701에서 99,901이 되고 다음에는 99만 충전됩니다.
시드 42에서 **L** 을 네 번 누르면 네 번째에 운반형의 유압 공격이 발동해 전력 5를 씁니다. **?** 로 격벽이나 다른 생물과 부딪힌 뒤의 착지 위치와 피해를 확인하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mech_charge/test.sav --seed 42 --replay '._'
cargo run --quiet --locked -- --import-bn-world demo/mech_wall/test.sav --seed 42 --replay 'llll?'
cargo run --quiet --locked -- --import-bn-world demo/mech_collision/test.sav --seed 42 --replay 'llll?'
```

[기승 중 피격](crt-core/src/world/combat/mounted.rs)은 같은 칸의 기수를 우선합니다. 생존자를 무시하고 탑승한 동물에 적대적인 몬스터가 직접 공격하면 근접 공격은 동물의 회피 뒤, 투사체는 빗나감 판정 뒤 각 대상의 회피 전에 기수에게 전이될 수 있습니다. 확률은 `1 / max(2, 동물 크기 단계 − 기수 크기 단계)`입니다. 전투 기록의 `aimed_mount`에 원래 대상을 남깁니다. [투사체 경로](crt-core/src/world/combat/projectile.rs)는 조준 시 오차를 한 번 정하고 실제 사선을 따라갑니다. 원래 표적을 지나칠 때 다시 명중 판정을 하지 않습니다. 중간 생물이 맞으면 그 생물에서 멈춥니다. 부머는 사선 전체에 담즙을 남깁니다.

전투 기록의 `trajectory`는 시작 위치, 조준 위치, 시도한 칸과 도착 위치를 구분합니다. `SPIT_SAP`은 고정된 비올란테도 발사할 수 있습니다. 피해에 따라 수액이 묻고 속도가 25 감소합니다. 생존자의 민첩은 3 감소합니다. `ACID_ACCURATE`는 공격 정의가 있는 데이터에서만 사용합니다. 기본 데이터에서는 이 공격을 쓰는 몬스터가 없습니다. BN과 난수열이 다르며 회전 차량 모서리의 경로 보정과 사선상의 NPC 피해는 재현하지 않습니다.

[가축 작업](crt-core/src/world/mounts/husbandry.rs)은 BN의 절대 좌표로 동물을 찾고 `ACT_SHEAR.targets[0]`의 참조를 실제 도구에 연결합니다. 착유는 남은 양을 2로 나눈 정수만큼의 분이 걸립니다. 젖은 마지막 보충 시각에서 하루를 넘긴 뒤 다시 차고, 잘 먹은 동물의 생산량은 기본량의 130%를 올림합니다. 털 깎기는 30분을 가위 품질로 나눈 정수만큼 걸립니다. 조명과 생존 기술이 진행 속도에 영향을 줍니다. 마시는 데 250행동점, 용기에 담거나 땅에 붓는 데 100행동점이 듭니다. 병을 지정해 시작한 작업은 재개 후에도 그 병을 사용합니다.
[바닥에 부은 우유](crt-core/src/world/environment/fields/spill.rs)는 부피를 1L 단위로 올림한 만큼 `fd_milk` 강도를 더합니다. 연결된 웅덩이의 강도를 먼저 높이고 빈 칸으로 넓힙니다. 한 칸당 강도는 최대 3이고 한 번의 확산은 최대 90칸입니다. `LIQUIDCONT`가 있는 욕조에서는 액체가 실물로 남습니다. v0.199.0부터 가져온 BN 월드에서도 욕조, 변기, 저장 탱크와 주유기처럼 `LIQUIDCONT`가 있는 칸의 액체는 용기 없이 저장된 부패량과 함께 남습니다. CRT가 새로 만든 지도의 변기 물과 같은 형태입니다. 다른 바닥의 액체와 임무 표시가 붙은 액체는 이전처럼 기본 용기에 담습니다. BN의 조수 보너스는 적용하지 않습니다.

[탑승형 로봇](crt-core/src/world/mounts/mechs.rs)은 우호적인 기체를 대상으로 합니다. v0.200.0부터는 BN처럼 `pet` 효과도 있어야 배터리를 다루고 탈 수 있습니다. 효과 없이 우호적인 기체에는 보안 카드 메뉴가 열리고, 이미 조종 중인 기체는 내릴 때까지 그대로 조종합니다. 이전 저장은 우호 여부만 봅니다. 장착된 전지의 실물 번호와 잔량, 내장 무기의 사격 모드를 저장합니다. 내장 무기는 따로 꺼내거나 재장전할 수 없습니다. 일반 근접 공격에는 전력 2, 운반형의 유압 공격에는 5가 듭니다. 투척은 기체의 힘으로 사거리와 피해를 정하고 지구력 대신 전력 3을 씁니다. [유압 공격](crt-core/src/world/combat/fling.rs)은 밀려난 생물의 무게와 크기를 사용해 장애물을 부숩니다. 살아남은 생물 앞에서 멈추고 충돌로 잃은 속도를 빼고 착지 피해를 계산합니다. CRT에서 이동할 수 있는 같은 층의 칸만 처리합니다.

[전지 충전](crt-core/src/world/items/batteries.rs)은 BN의 절대 시각과 `last_relic_process`를 사용합니다. 처리된 적이 없는 전지의 첫 충전량은 소지 이력에 따라 달라집니다. 기체와 배터리가 다른 층에 있어도 각 전지는 한 번씩만 처리합니다. v0.198.0까지의 저장은 당시의 명령, 전투와 전지 규칙을 유지합니다.

[보안 카드](crt-core/src/world/mounts/robots.rs)는 인접한 `RIDEABLE_MECH` 또는 `CARD_OVERRIDE` 로봇 중 `pet` 효과가 없고 적대적이지 않은 대상에만 쓸 수 있습니다. 탑승 중에도 쓸 수 있습니다. `MILITARY_MECH` 플래그가 있으면 `id_military`, 그 밖에는 `id_industrial`을 요구합니다. 성공하면 100행동점이 지나고 카드 한 장을 쓰며 로봇은 영구 `pet` 효과와 함께 우호적으로 바뀝니다. 배터리는 필요 없고 기체는 조종사가 탈 때까지 움직이지 않습니다. 적대적인 로봇에는 카드 메뉴가 없습니다.
바뀐 소속은 BN 원본 기록이 아니라 몬스터별 실행 상태에 원본과 다를 때만 저장합니다. 우호 여부와 `pet` 효과를 읽는 모든 규칙이 이 값을 먼저 확인하고, 이 값이 있는 로봇은 무리에 다시 합류하지 않습니다. 이후 결제 로봇의 만료처럼 가져온 우호 관계를 해제하는 규칙도 같은 값을 씁니다. 저장을 불러올 때 이 값이 원본과 같거나, 우호 여부와 `pet` 효과가 어긋나거나, 로봇이 아닌 몬스터에 붙어 있으면 거부합니다.
[BN 원본 저장 대조](scripts/native-save-smoke.py)의 `robot_card` 사례는 군용 카드로 정찰 기체를, 산업용 카드로 청소 로봇을 깨웁니다. 카드가 없을 때의 거절, 100행동점, 남은 카드 수, `friendly`, `pet` 효과(신체 부위 키 `12`, 즉 `num_bp`, 길이 1초)와 이후의 배터리 장착과 탑승을 비교합니다.
v0.200.0부터 가져온 BN 월드는 `pet` 효과의 누적 길이를 보존합니다. 1초짜리 영구 효과는 이전처럼 기록하지 않습니다. 이전 저장에는 이 값과 보안 카드 메뉴가 없고, 이 값이 있으면 불러오기를 거부합니다.

BN과 의도적으로 다른 점이 있습니다. 같은 카드가 여러 장이면 든 카드를 먼저, 그다음 가장 작은 물품 번호를 씁니다. 예·아니요 확인 창은 없으며 메뉴에서 **.** 으로 확정하는 것이 확인입니다. 따라오는 로봇은 기존 동물 동행 규칙을 따르므로 생존자를 볼 수 있어야 움직입니다. 어두운 실내에서는 야간 시야가 1칸인 청소 로봇이 멈춥니다. 운반 로봇은 카드로 깨워도 탈 수 없습니다. CRT의 동물 탑승이 `ELECTRONIC` 몬스터를 제외하기 때문입니다. 탑승에 드는 BN의 100행동점은 탑승한 뒤의 기체 속도로 환산합니다. 속도 150인 정찰 기체는 67행동점이 지납니다. BN에서는 조종사가 다음 턴까지 기다리므로 100행동점이 지납니다.

## 식료품 로봇의 친선 관계

식료품 로봇(`mon_grocerybot`, `mon_grocerybot_busted`)을 선택하고 **-** 로 친선 관계 메뉴를 여세요. 현금 카드 10센트로 1분을 삽니다. 처음에는 살 수 있는 최대 분이 들어 있고, 숫자를 누르면 그 값을 지우고 새로 입력합니다. Backspace로 한 자리를 지우고 **.** 으로 결제합니다. 결제에는 시간이 들지 않습니다. 현금이 없으면 연장할 수 없다고만 알려 주고, 0분은 아무 말 없이 취소합니다. 탄 채로도 결제할 수 있습니다.
산 시간이 끝나면 로봇은 다음 차례에 중립으로 돌아갑니다. 가방 속 물건은 로봇의 칸에 떨어지고 가방, 방어구, 목줄과 이름은 그대로 남습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/grocery_pay/test.sav --seed 42 --replay '_6-15._6-.'
cargo run --quiet --locked -- --import-bn-world demo/grocery_expire/test.sav --seed 42 --replay '...............................'
```

첫 예제는 $17.34 중 15분에 $1.50을 내고, 남은 $15.84로 158분을 더 삽니다. 두 번째 예제는 30초 남은 로봇이 31번째 대기에서 망치와 돌을 제 칸에 떨어뜨리고 중립이 됩니다. 가방은 로봇에 남습니다.

[결제](crt-core/src/world/mounts/robots.rs)는 BN `monexamine::pay_bot`처럼 `PAY_BOT` 몬스터라면 `pet` 효과, 태도와 탑승 여부와 관계없이 열립니다. 들고 있는 모든 현금 카드의 충전량(센트)을 합하고 최대 분은 그 합을 10으로 나눈 몫입니다. 입력한 값은 최대에서 잘립니다. N분을 사면 N×10센트를 쓰고, 영구 `pet` 효과의 누적 길이와 줄어드는 `paid` 효과에 각각 N분을 더하며 로봇을 우호적으로 바꿉니다. 메뉴와 결과에 보이는 친선 시간은 BN처럼 줄지 않는 `pet` 누적 길이입니다. 비운 카드도 충전량 0으로 남습니다. 결제한 소속은 보안 카드와 같은 몬스터별 실행 상태에 `paid`가 끝나는 경과 시각과 함께 저장합니다. 이동 시간 0에 결제하고 저장해도 다시 불러올 수 있습니다.
[만료](crt-core/src/world/mounts/robots.rs)는 BN `mattack::check_money_left`처럼 로봇 자신의 차례에 확인합니다. `paid`가 끝나는 마지막 이동까지는 우호적이고, 그 뒤 첫 차례에 우호 관계와 `pet` 효과를 잃습니다. BN은 이동력이 양수일 때만 특수 공격을 실행하므로, 밀기 비용을 아직 갚는 로봇은 빚을 다 갚은 뒤의 차례에 확인합니다. 원래 가방 내용물(`inv`)만 로봇의 칸에 떨어지고, 떨어진 물건이 있을 때만 has_bag 상태가 사라집니다. 가방 물품 자체는 BN처럼 로봇에 남습니다. 방어구, 목줄, 이름도 남고, 이런 장비를 가진 만료된 로봇의 저장도 그대로 불러옵니다.
[BN 원본 저장 대조](scripts/native-save-smoke.py)의 `pay_bot` 사례는 BN의 실제 몬스터 차례 순서로 이 경계를 확인합니다. BN은 차례마다 `process_turn`에서 `paid`를 1초 줄이고, 0이 된 효과는 다음 차례의 같은 단계에서 지웁니다. 그 차례의 행동에서 `PAID_BOT`이 바로 우호 관계를 끝내고 대기 시간을 1턴으로 되돌립니다. 그래서 남은 시간이 0인 `paid`가 있는 저장은 아직 우호적이고, 한 차례 뒤에 중립이 됩니다. CRT는 다른 몬스터 효과처럼 남은 시간이 0인 `paid`를 가져오지 않습니다. BN도 그 효과를 로봇의 다음 차례에 `PAID_BOT` 확인 전에 지우므로 두 엔진 모두 그 차례에 우호 관계를 끝냅니다. 두 장의 현금 카드는 BN도 소지 순서대로 먼저 든 카드부터 비웁니다.
v0.200.0부터 가져온 BN 월드는 식료품 로봇의 남은 `paid` 시간과 `PAID_BOT` 공격의 대기 시간과 사용 여부를 보존합니다. 대기 시간이 남아 있으면 그 턴 수만큼 첫 확인이 늦어지고, 꺼진 공격은 우호 관계를 끝내지 않습니다. `PAID_BOT`은 두 식료품 로봇에만 있고 둘 다 `PAY_BOT`이므로 CRT는 이 플래그로 공격을 대신 판별하며 대기 시간은 기본 주기인 1턴에서 자릅니다. 이전 저장에는 이 값과 결제 메뉴가 없고, 이 값이 있으면 불러오기를 거부합니다.

BN과 의도적으로 다른 점이 있습니다. 현금은 든 카드를 먼저, 그다음 가장 작은 물품 번호의 카드부터 씁니다. BN의 금액 입력 창에는 최대값이 미리 들어 있고 숫자가 그 뒤에 붙지만, CRT에서는 첫 숫자가 미리 넣은 값을 바꿉니다. 재생 기록에는 실제로 산 분을 숫자로 남깁니다. has_bag 상태를 잃은 가방에 BN은 새 가방을 달면서 기존 가방을 없애지만, CRT는 다시 결제한 뒤 기존 가방을 떼어 생존자의 발밑에 놓는 동작만 제공합니다. BN은 불러올 때 `storage_item`을 다시 달면서 has_bag 효과도 되살리므로, 저장 후 다시 불러온 BN 로봇은 새로 결제하면 그 가방에 다시 물건을 넣을 수 있습니다. CRT의 저장과 재개는 상태를 그대로 보존하므로 has_bag을 잃은 가방은 떼어 낼 때까지 보관함으로 쓸 수 없습니다. 다만 그런 BN 저장을 가져오면 CRT도 BN처럼 has_bag을 되살립니다. 다른 층에 남은 로봇의 `paid` 시간도 전체 시각에 따라 줄고 돌아온 뒤 첫 차례에 만료됩니다. BN은 불러오지 않은 로봇의 효과를 줄이지 않습니다. 남은 시간이 1분 미만일 때와 만료될 때의 대사, 해킹된 로봇의 3시간 대사, 가방을 쏟았다는 메시지는 표시하지 않습니다. 누적 `pet` 길이는 저장 형식의 한도(약 136년) 안에서만 살 수 있습니다.

## 우호 로봇 끄기

우호 로봇을 선택하고 **-** 로 끄기 메뉴를 여세요. 패널은 로봇 자리에 남을 물품, 각 장비가 놓일 곳, 떨어질 탄약과 드는 행동력을 보여 줍니다. **.** 으로 끕니다. 배터리를 단 애완 기계는 배터리 줄을 먼저 보여 주므로 **]** 로 끄기 줄까지 내려가세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/bot_off/test.sav --seed 42 --replay '_6-._2-.'
```

동쪽의 우호 경량 터렛은 100 행동력에 `bot_turret_light`가 되고 9mm 탄 90발 한 묶음이 같은 칸에 떨어집니다. 남쪽의 애완 청소 로봇은 500 행동력에 꺼집니다. 가방 속 돌과 가방은 생존자의 발밑에, 목줄은 소지품에, `bot_hazmatbot`은 로봇 자리에 남습니다.

[끄기](crt-core/src/world/mounts/robots/shutdown.rs)는 BN `monexamine::deactivate_pet`을 따릅니다. `pet` 효과가 있는 로봇(애완 메뉴)이나 `pet` 없이 우호적인 로봇(우호 메뉴)에 `revert_to_itype`이 있고 `PAY_BOT`이 아니면 열립니다. `pet` 없는 `RIDEABLE_MECH`, `CARD_OVERRIDE` 로봇은 BN처럼 보안 카드 메뉴가 대신 열리므로 끌 수 없습니다. 탄 채로는 끌 수 없습니다. 순서와 위치는 BN과 같습니다. 가방 내용물이 있으면 생존자의 칸에 쏟고(200), 가방을 생존자의 칸에 내리고(200), 방어구를 로봇의 칸에 벗기고(200), 묶인 줄을 풀어 목줄과 마구를 소지품에 넣고, 기계 배터리를 생존자의 칸에 놓습니다. 그다음 원래 물품과 탄약을 로봇의 칸에 놓고 100 행동력을 더 씁니다. 탄약은 `INTERIOR_AMMO`가 없을 때만 떨어지며, 충전량으로 세는 탄은 한 묶음으로, 드론 같은 도구 탄약은 개수만큼 따로 놓입니다. 로봇은 시체, 전리품, 처치 기록 없이 사라집니다. 생애 기록에는 끈 로봇을 따로 표시해, 저장을 다시 불러올 때 처치 수와 일치 검사를 통과합니다. 이 표시는 v0.200.0부터 `revert_to_itype`이 있고 `PAY_BOT`이 아닌 로봇에만 허용합니다.
v0.200.0부터 가져온 BN 월드는 `revert_to_itype`이 있고 `INTERIOR_AMMO`가 없는 로봇의 `ammo` 맵을 보존합니다. 숫자 하나로 된 옛 형식은 BN처럼 `starting_ammo` 비율로 나눕니다. 모르는 탄약은 경고와 함께 빠지고, 0 이하 항목은 건너뜁니다. 맵을 생성할 때 배치한 로봇은 `starting_ammo`를 그대로 씁니다. 이전 저장에는 이 값과 끄기 메뉴가 없고, 이 값이 있으면 불러오기를 거부합니다.

[BN 원본 저장 대조](scripts/native-save-smoke.py)의 `robot_off` 사례는 가방 내용물, 가방, 방어구, 목줄과 마구를 단 운반 로봇(700), 배터리를 단 운반형 기체, 탄약 맵이 있는 우호 터렛과 `INTERIOR_AMMO` 수류탄 드론(각 100)을 끕니다. 칸마다 놓인 물품, 소지품, 쓴 행동점과 로봇이 사라졌는지 비교합니다. BN은 체력이 가득 찬 로봇의 물품에 손상을 주지 않고, `pet` 효과가 있던 로봇의 물품에만 `SPAWN_FRIENDLY`를 붙입니다.

CRT에서는 별도 확인 창 없이 **.** 으로 끄기를 확정합니다. 소지품에 들어가지 않는 목줄과 마구는 발밑에 놓습니다. BN처럼 가방 없이 `inv`에만 들어 있던 물건은 로봇과 함께 사라집니다. 탑승형 기체 이외의 로봇에서 배터리 물품을 가져오는 기능과 Lua `on_examine` 훅은 지원하지 않습니다. 의뢰 대상, 현장 작업 대상, 거점 터렛, 주문으로 소환한 생물과 임무 중인 반려동물은 끌 수 없습니다.

## 로봇 배치와 탄약 관리

v0.201.0부터 새로 가져온 BN 월드에서 **,** 로 주변 물건을 열거나 **`;`** 로 소지품을 여세요. 비활성 로봇을 고르고 **A** 를 누른 뒤 방향키로 인접한 빈칸을 선택합니다. 자동 배치 드론은 방향을 묻지 않습니다. 자리가 막혀 있으면 시간도 물품도 쓰지 않습니다. 방향을 고르다가 **P** 로 저장하고 이어서 놓을 수 있습니다.

**로봇이 적대로 깨어날 수 있습니다.** 로봇은 우호 판정 전에 소지한 호환 탄약을 가져갑니다. 남겨 둘 탄은 미리 바닥에 내려놓으세요. 반려 로봇은 끌 때 우호 표시와 이름을 남깁니다. 다른 로봇은 다시 놓을 때마다 프로그래밍 판정을 받을 수 있습니다.

우호 터렛은 **_** 와 방향키로 선택한 뒤 **-** 로 메뉴를 여세요. 끄기에서 **]** 로 재장전이나 탄약 빼기로 이동하고 **.** 으로 확정합니다. 한 번에 100행동점이 들고, 이미 가득 찬 무기에 장전을 시도하면 시간이 지나지 않습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/bot_deploy/test.sav --seed 42 --replay '_6-.,/bot_turret_light.a6'
cargo run --quiet --locked -- --import-bn-world demo/bot_hauler/test.sav --seed 42 --replay '_6-.,/bot_haulerbot.a2'
cargo run --quiet --locked -- --import-bn-world demo/bot_drone/test.sav --seed 42 --replay ';/bot_grenade_hack.a'
cargo run --quiet --locked -- --import-bn-world demo/bot_reload/test.sav --seed 42 --replay '_6-]._6-[.'
```

손상된 경량 터렛은 체력 14/30으로 돌아옵니다. 소지한 80발만 장전하고 바닥의 90발은 그대로 둡니다. 360 kg인 운반 로봇 Bolt는 동쪽 바닥에서 집어 들지 않고 남쪽에 놓습니다. 수류탄 드론은 60행동점을 들여 유일하게 빈 동쪽 칸에 놓입니다. 마지막 예제에서는 40발이 든 터렛에 50발을 더 채운 뒤 90발 전부를 소지품으로 돌려받습니다. 기존 캠페인은 이전 로봇 조작 규칙을 유지합니다.

[배치 규칙](crt-core/src/world/lifecycle/deployment.rs)은 [비활성 로봇 41종](../data/json/items/corpses/inactive_bots.json)의 `place_monster`와 대응하는 `revert_to_itype`을 확인합니다. 8종은 빈 이웃 칸 중 하나를 고르고, 5종은 우호로 깨어날 때 `pet` 효과를 얻습니다. `ALLOWS_REMOTE_USE`가 있으면 발밑과 접근 가능한 이웃 칸의 물품을 직접 쓸 수 있습니다. 꺼진 물품의 손상도와 `item_label`을 보존하고 반려 로봇에만 `SPAWN_FRIENDLY`를 붙입니다. 체력은 `max(1, 최대 체력 × (4001 − 손상도) / 4001)`에서 소수점 아래를 버립니다. 체력 15/30에서 끈 경량 터렛의 손상도는 2,001입니다.

`SPAWN_HOSTILE`이 우선하고, 그 표시가 없으면 `SPAWN_FRIENDLY`가 우호를 보장합니다. 두 표시가 모두 없으면 0부터 지능까지의 난수에 지정된 기술 레벨의 합을 더합니다. 결과가 0부터 난이도의 두 배까지 뽑은 값 이상이면 우호입니다. 양 끝값을 포함합니다. CRT는 자체 난수열을 쓰며 미리보기와 취소, 이름 변경으로 판정이 달라지지 않습니다. 활성화에 성공하면 Lua의 `on_creature_spawn`과 `on_monster_spawn`을 한 번씩 실행합니다. 저장에는 사용한 물품 번호와 배치 당시의 위치, 시간, 능력치와 물품 상태를 남깁니다. 다른 층으로 이동하거나 다시 끈 기체도 같은 생성 기록으로 추적합니다.

[장전과 회수](crt-core/src/world/mounts/robots/ammo.rs)는 `DROPS_AMMO`와 `starting_ammo`가 있는 우호 로봇에 적용합니다. 의뢰 대상 로봇도 장전할 수 있습니다. 배치할 때는 외부 탄약 칸을 비우고 호환되는 소지 탄을 한도까지 채웁니다. `INTERIOR_AMMO`의 내장 탄은 꺼낼 수 없고 배치하면 기체의 초기 수량으로 돌아옵니다. `--replay`에서 방향을 고르는 중에는 `robot_deployment`, 외부 탄은 `robot_ammo`, 내장 탄은 `robot_payload`로 확인합니다.

[바닥에 놓는 규칙](crt-core/src/world/items/overflow.rs)은 남은 부피와 물품 4,096개 한도, `NOITEM`과 `DESTROY_ITEM`을 확인합니다. 자리가 없으면 동쪽부터 시계 방향으로 두 칸 안에서 닿는 자리를 찾습니다. 같은 칸의 같은 탄은 합칩니다. 10 L 화분 위에서 30 L 터렛을 끄면 터렛만 남쪽으로 옮겨가고 90발은 화분의 10발과 합쳐집니다.

[BN 원본 저장 대조](scripts/native-save-smoke.py)는 `robot_deploy` 12단계, `robot_reload` 6단계, `robot_off_full` 4단계에서 원본 월드를 지운 뒤에도 같은 결과가 나오는지 검사합니다. 적대 터렛이 100발 중 90발을 가져가는 사례도 포함합니다. 탄약 목록은 ID 순서로 정렬하며 낱발 묶음과 개별 물품만 셉니다. 같은 탄이 여러 묶음으로 남을 수 있어 소지 탄은 발수로 비교합니다.

아직 던진 물품의 작동, 활성 상태, `RADIO_MOD`, `place_monster_override`, 배양조와 `revert_to_itype`이 없는 로봇의 장전은 지원하지 않습니다. 넘친 물품을 차량이나 아래층에 놓는 동작과 `on_drop` 훅도 빠져 있습니다.

## 터렛의 조준과 사격

v0.202.0부터 새 캠페인과 새로 가져온 BN 월드에서는 터렛과 무장한 몬스터가 사격합니다. **적이 조준 중! 엄폐하세요**가 보이면 벽 뒤로 이동하세요. 이 경고는 보이는 적이 현재 위치를 조준할 때만 나옵니다. 조준 없이 쏘는 적도 있습니다. **?**로 최근 전투에서 사용한 총과 탄종, 탄착점과 피해를 확인하세요. 이전 저장은 당시의 사격 규칙을 유지합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/turret_hostile/test.sav --seed 317 --replay '.' --save aiming-v202.json
cargo run --quiet --locked -- --load aiming-v202.json --replay '..?'
cargo run --quiet --locked -- --import-bn-world demo/turret_friend/test.sav --seed 317 --replay '...?'
cargo run --quiet --locked -- --import-bn-world demo/turret_screen/test.sav --seed 317 --replay '...8..?'
```

첫 두 명령은 적 터렛이 조준할 때 저장하고, 두 턴을 더 기다려 마지막 한 발을 확인합니다. 세 번째 명령에서는 우호 터렛이 헐크에게 네 발을 쏘고 86발을 남깁니다. 마지막 예제에서는 생존자가 사선을 가려 세 턴 동안 쏘지 않습니다. **8**로 북쪽으로 비켜서면 터렛이 조준을 시작합니다.

### 몬스터 총기 규칙과 원본 대조

[총기 정의](crt-core/src/catalog/monsters/guns/fire.rs)는 상속을 적용한 뒤 공격별 사거리, 발사 모드, 조준 조건, 사수 능력, 탄종별 탄도와 소리를 한 번 계산합니다. 현재 데이터에서 시작 탄약으로 비폭발 단일 실탄을 발사할 수 있는 몬스터는 27종입니다. 경량 터렛의 9 mm FMJ는 1~16칸에서 최대 4발, 17~32칸에서 1발입니다. 같은 공격의 사거리가 겹치면 유효한 선언 중 앞선 것을 씁니다. 지원하지 않는 모드는 건너뜁니다.

[표적 선택과 발사](crt-core/src/world/monster_guns/action.rs)는 별개입니다. 우호 사수는 시야와 사선이 모두 열린 가까운 적을 고릅니다. 생존자와 우호·중립 개체는 바로 옆에서도 보호하고, NPC를 관통해 쏘지 않습니다. 사격 중 목표가 사라지면 남은 발사를 멈춥니다. 탄약이 없으면 새로 조준하거나 소리를 내지 않습니다. 장전, 탄약 회수와 기체 끄기는 사격 후 실제 남은 탄을 공유합니다. 연사 중에는 탄종을 바꾸지 않습니다.

[원본 저장 13단계](scripts/native-save-smoke.py)에서 경량 터렛은 첫 턴에 조준 비용 200행동점을 쓰고, 둘째 턴에 미지급 100행동점을 갚습니다. 셋째 턴에 사격 비용 150행동점을 써서 50행동점이 남습니다. CRT는 짧은 행동을 나눠 입력해도 같은 세계 시간에 사격합니다. 원본에서 발사 후 `targeted`가 −4초이면 이미 풀린 조준입니다. BN의 9 mm FMJ 한 발은 30~31 피해를 줍니다. CRT는 방어를 계산한 뒤 반올림해 이 예제에서 매번 31 피해를 줍니다. 피격 부위와 출혈 지속 시간은 달라질 수 있습니다.

보이는 사수의 `gun_attacks`에는 공격 ID, 총기, 탄종, 가능한 발수, 활성 여부, 남은 재사용 대기 시간과 조준 시간이 나옵니다. 시간 단위는 행동점이고 100행동점이 1초입니다. `move_debt_hundredths`는 사수가 갚아야 할 행동점의 100분의 1 단위입니다. `combat_report.attacks[].trajectory.gun`에서 각 발의 총기와 탄종을 확인합니다. 현재 규칙에는 산탄 다중 투사체, 폭발탄, 빔, 화살과 투척물, 특수 효과 탄환의 부가 효과, 차량과 NPC를 직접 겨냥하는 공격이 포함되지 않습니다.

## EMP와 스크램블러

v0.203.0부터 새 캠페인과 새로 가져온 BN 월드에서 **`;`** 로 소지품을 열고 수류탄을 고른 뒤 **@** 로 조준하고 **.** 으로 던지세요. **EMP**는 로봇을 꺼서 회수하거나 전기 피해를 줍니다. 생존자의 생체 전력과 바닥에 놓인 전기 도구도 방전될 수 있습니다. **스크램블러**는 전자 장치를 갖춘 적을 잠시 아군으로 만듭니다. 두 수류탄의 신관은 3초, 반경은 4칸입니다.

**임시 우호** 옆의 시간이 끝나면 원래 태도로 돌아갑니다. 임시 아군은 보이는 적과 싸울 수 있지만 소유권은 생기지 않습니다. 그동안 장전하거나 해체할 수 없습니다. 남은 시간이 적으면 엄폐할 곳을 먼저 찾으세요.

```sh
cargo run --quiet --locked -- --ranged --item-info EMPbomb
cargo run --quiet --locked -- --import-bn-world demo/pulse_emp/test.sav --seed 2 --replay ';2@7...' --save emp-v203.json
cargo run --quiet --locked -- --load emp-v203.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/pulse_scramble/test.sav --seed 317 --replay ';2@7....'
cargo run --quiet --locked -- --import-bn-world demo/pulse_expiry/test.sav --seed 317 --replay '.' --save ally-v203.json
cargo run --quiet --locked -- --load ally-v203.json --replay '.'
```

첫 명령의 `pulse`에서 EMP 폭탄의 전자기파 반경 10칸과 폭압 반경 7칸을 확인하세요. 다음 두 명령은 EMP 수류탄이 터지기 0.19초 전에 저장하고, 재개하면 손상도 2,001의 경량 터렛과 9 mm 탄약 17발이 바닥에 놓입니다. 네 번째 명령은 스크램블러가 작동한 뒤 18.17초의 우호 시간이 남습니다. 마지막 두 명령은 우호 시간이 1초 남은 원본 터렛을 불러와 조준 경고가 나타날 때까지 기다립니다.

### 전자기파와 임시 우호 규칙

[도구 정의](crt-core/src/catalog/ranged/pulses.rs)에서 비활성 도구와 작동형을 상속 처리 뒤 연결합니다. `grenade_emp`와 `scrambler`는 `target_charges`를 읽습니다. 시간을 직접 정하는 `EMPbomb`은 한 번에 던지는 조작에 맞춰 작동형의 최대 시간인 10초를 씁니다. 작동 중인 BN 폭발물은 저장에 남은 신관 시간으로 가져옵니다. 들고 있으면 생존자의 현재 위치에서 터지고, 던져도 시간이 이어집니다. 차량, 동물, 다른 사람 또는 다른 층에 있는 동안에는 신관이 멈춥니다. `power`로 위력을 적은 옛 폭탄도 점화된 상태로 가져오면 터집니다. BN은 `dynamite_act`와 `dynamite_bomb_act`를 불러올 때 남은 충전량을 버려 다음 턴에 터뜨리지만, CRT는 파일에 적힌 시간을 지킵니다. 충전량이 없는 다이너마이트는 BN에서 두 번 터지고 CRT에서는 한 번만 터집니다.

[전자기파](crt-core/src/world/ranged/pulse.rs)는 폭압과 별도로 거리를 재며, 사이에 통과할 수 없는 장애물이 있으면 차단됩니다. 아주 작은 전자 로봇은 1/6, 작은 로봇은 1/3의 확률로 꺼질 수 있습니다. [수동 정지](crt-core/src/world/mounts/robots/shutdown.rs)와 동일한 손상도와 잔탄을 쓰고 장비는 기체 위치에 놓습니다. 탑승 중이거나 임무가 추적하는 기체는 물건으로 바꾸지 않습니다. 정지하지 않은 전자 개체에는 10면체 주사위 10개를 굴린 만큼 전기 피해를 줍니다. 살아남으면 1/6 확률로 임시 우호가 됩니다.

생체 전력은 보유량 중 최대 1,000 kJ까지를 기준으로 1/3을 넘는 정수 kJ부터 해당 양까지 잃습니다. 1 kJ 미만의 나머지는 유지됩니다. 바닥의 일체형 배터리 도구는 방전되고 소지품, 분리형 전지와 벽 뒤의 도구는 유지됩니다. 전자기파 난수는 투척 오차와 분리해 저장합니다.

BN의 양수 `friendly`는 남은 초로, 음수는 지속적인 우호 관계로 읽습니다. [임시 아군](crt-core/src/world/allies.rs)은 근처의 보이는 적에게 접근해 싸우고, 무장한 사수는 아군 사선을 보호합니다. 임시 아군이 올린 처치는 생존자의 개인 처치에 포함하지 않습니다. 우호 상태가 바뀌면 조준, 붙잡기와 이전 추적 목표를 지웁니다. 탄약, 재사용 대기 시간과 이미 지출한 행동 비용은 유지합니다.

[BN 저장 대조](scripts/native-save-smoke.py)의 `robot_pulses`는 11단계입니다. 원본과 CRT에서 손상도 2,001의 기체와 17발이 같은 칸에 남았습니다. 같은 50 kJ에서 시작해 BN은 33 kJ, 예제 시드 2는 7 kJ가 남았습니다. BN에서 포착한 우호 7초와 24초는 각각 700과 2,400행동점으로 가져옵니다. 보이는 아군은 `temporary_friendship_moves`에 남은 시간을 표시합니다.

BN에서는 공격 드론이 한 턴에 우호 시간을 여러 번 소모하기도 합니다. CRT는 이동 속도나 명령 수와 관계없이 1초에 100행동점씩 줄이고, 다른 층에서도 시간이 흐릅니다. 새 교란은 5~50초 동안 지속되며 기존 우호 시간을 줄이지 않습니다. 정식 계약이나 반려 관계도 그대로 유지합니다. [검사](crt-core/tests/bn_world/mounts/companions/pulses.rs)는 투척과 만료 직전의 재개, 두 층 사이의 이동, 권한과 난수 상태를 확인합니다.

## 로봇 잔해와 사망 지점의 위험

v0.204.0부터 새 캠페인과 새로 가져온 BN 월드에서는 파괴한 로봇의 잔해와 남은 탄약을 회수할 수 있습니다. **,** 로 주변 물건을 열어 잔해의 손상도와 탄창별 잔탄을 확인하세요. 잔해는 다시 배치할 수 없습니다. 로봇을 재사용하려면 우호 로봇을 끄거나 EMP로 정지시켜야 합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/wreck_magazines/test.sav --seed 317 --replay 'd' --save wreck-v204.json
cargo run --quiet --locked -- --load wreck-v204.json --replay 'd'
cargo run --quiet --locked -- --import-bn-world demo/acid_remains/test.sav --seed 317 --replay 'dd#'
cargo run --quiet --locked -- --import-bn-world demo/smoke_burst/test.sav --seed 317 --replay 'd#'
cargo run --quiet --locked -- --import-bn-world demo/pulse_emp/test.sav --seed 317 --replay ';2@7....'
```

첫 명령으로 동쪽의 보안 로봇을 쓰러뜨리면 손상도 125인 잔해와 탄창 세 개가 남습니다. 두 번째 명령은 같은 칸으로 걸어가 자동으로 줍습니다. `item_instances`에서 잔해의 `wreck_damage`와 세 탄창의 `rounds`가 각각 30, 30, 1로 유지되는지 보세요. 잔해만 100 kg이므로 수동 습득에서는 운반 한도에 주의하세요.

세 번째 예제에서는 산성 좀비를 처치한 뒤 시체가 있는 칸으로 들어가 양발이 산에 노출됩니다. 네 번째 예제의 연기 좀비는 시체를 남기지 않습니다. 공격한 자리까지 연기가 번집니다. 두 예제 모두 **#** 으로 현재 칸의 위험을 확인합니다. 마지막 예제의 EMP는 터렛을 파괴해 손상도 3,166의 잔해와 17발을 남깁니다. 같은 장면에서 시드 2를 쓰면 터렛이 꺼져 재사용할 수 있습니다.

### 사망 처리와 원본 대조

[사망 처리](crt-core/src/world/death.rs)는 방어구를 통과한 피해량과 실제로 잃은 HP를 분리합니다. 처치 기록과 피해 표시에는 남아 있던 HP까지만 계산합니다. [잔해](crt-core/src/world/death/salvage.rs)의 손상도는 초과 피해에 2,500을 곱해 원래 최대 HP로 나눈 몫입니다. 잔해별 최대 손상도를 넘지 않습니다. 최대 HP가 30인 경량 터렛에 초과 피해 7을 주면 583입니다. 공격 전 HP가 1이어도 계산 기준은 30입니다.

기본 JSON과 JSONC의 상속을 푼 뒤 `BROKEN` 또는 `BROKEN_AMMO`가 있는 45종에 대응하는 잔해가 있습니다. `DROPS_AMMO`가 있고 `INTERIOR_AMMO`가 없을 때만 남은 탄약을 회수합니다. 사격 규칙과 맞는 분리형 탄창이 있으면 용량별로 나누고, 나머지는 낱탄 또는 개별 도구로 놓습니다. [배치](crt-core/src/world/items/overflow.rs)는 칸의 적재 한도와 넘친 물건의 이동 경로를 확인합니다. 장비와 탄약을 놓는 도중 내부 오류가 나면 같은 처치로 놓은 물건과 발급한 물품 번호까지 되돌립니다.

[사망 규칙](crt-core/src/catalog/lifecycle/death.rs)에서 `NORMAL`과 필드가 함께 있으면 목록의 순서와 관계없이 시체도 생깁니다. `NO_CORPSE`는 시체를 남기지 않습니다. `ACID`는 사망 칸에 강도 3의 산을 놓습니다. [구름](crt-core/src/world/death/clouds.rs)은 사망 시점과 개체 번호로 전용 난수를 만들어 통과 가능한 가까운 칸부터 퍼집니다. 벽, 닫힌 가구와 차량 장애물, 두 장벽이 만나는 대각선 틈을 통과하지 않습니다. 한 칸의 강도는 3까지입니다. 도달할 공간이 부족하면 남은 양은 버립니다.

| 사망 규칙 | 새로 더할 강도의 합 | 가장 긴 확산 경로 |
| --- | ---: | ---: |
| `GAS`, `SMOKEBURST` | 150~175 | 8칸 |
| `FUNGALBURST` | 60~100 | 8칸 |
| `BOOMER` | 14~16 | 3칸 |
| `BOOMER_GLOW` | 28~32 | 4칸 |

대각선 한 걸음은 1.4칸입니다. BN에서 이미 생성된 필드는 각 칸의 위치, 강도와 나이를 보존합니다. CRT에서 새로 생기는 구름은 전투와 기상 난수를 소비하지 않도록 독립적으로 계산하므로 외곽의 모양과 총량이 달라질 수 있습니다. 이후에는 기존 대기 시뮬레이션이 노출, 확산과 소멸을 맡습니다.

[BN 원본 저장](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/tests/rusty_twilight/salvage_test.cpp)과 [재개 검사](scripts/native-save-smoke.py)에서 `robot_salvage` 7단계와 `death_fields` 10단계를 확인했습니다. BN의 EMP는 손상도 4,000, 예제의 EMP는 3,166을 남겼습니다. 양쪽 모두 17발을 회수했습니다. 동일한 초과 피해를 직접 주면 잔해 손상도도 일치합니다. v0.203.0까지의 저장은 원래 시체 규칙을 유지합니다.

## 한 마리를 쓰러뜨린 뒤 여러 마리가 나타날 때

v0.205.0부터 새 캠페인과 새로 가져온 BN 월드에서 지렁이와 블롭은 죽을 때 분열합니다. **@** 로 전술 화면을 열고 **J** 로 다음 개체의 체력과 속도를 확인하세요. 빈칸이 부족하면 나타나는 수가 줄어듭니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/split_worm/test.sav --seed 317 --replay 'd@j'
cargo run --quiet --locked -- --import-bn-world demo/split_blob/test.sav --seed 317 --replay 'dd' --save split-v205.json
cargo run --quiet --locked -- --load split-v205.json --replay 'd@'
cargo run --quiet --locked -- --import-bn-world demo/split_truce/test.sav --seed 317 --replay 'd........' --save truce-v205.json
cargo run --quiet --locked -- --load truce-v205.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/roach_nest/test.sav --seed 317 --replay 'd@'
```

* 지렁이를 한 번 공격하면 체력 20, 속도 80인 개체 두 마리가 남습니다. 첫 명령은 그중 두 번째 개체를 선택합니다.
* 큰 블롭은 체력과 속도가 58인 두 조각으로 나뉩니다. 두 번째 공격으로 한쪽 체력이 24가 된 상태에서 저장합니다. 다시 불러와 한 번 더 공격하면 다친 쪽만 분열합니다. 체력 58인 한 마리와 24인 두 마리, 점액 조각 두 개가 남습니다.
* 임시 아군 블롭의 두 조각은 우호 시간이 0.27초씩 남은 상태로 저장됩니다. 한 번 더 기다리면 둘 다 적으로 돌아섭니다.
* 마지막 예제에서는 임신한 거대 바퀴벌레가 죽은 자리에 시체가 남고, 체력 10인 약충 세 마리가 나타납니다.

### 분열과 새 개체의 저장

기본 JSON과 JSONC에서 상속을 푼 몬스터 10종이 [분열 또는 새 개체 생성](crt-core/src/world/lifecycle/offspring.rs)을 사용합니다. 사망한 자리를 먼저 쓰고, 주변 여덟 칸 중 지형과 수심이 맞는 빈칸을 고릅니다. 남은 자리가 부족하면 그만큼만 생깁니다.

| 사망 규칙 | 생성되는 개체 | 시체와 물품 |
| --- | --- | --- |
| `WORM` | `mon_halfworm` 최대 2마리 | 시체 없음 |
| `RATKING` | `mon_sewer_rat` 최대 7마리 | 시체 없음 |
| `PREG_ROACH` | `mon_giant_cockroach_nymph` 1~3마리 | `NORMAL`로 어미의 시체도 남음 |
| `BLOBSPLIT`, `BRAINBLOB` | 속도에 따라 블롭 또는 작은 블롭 최대 2마리 | 점액 조각 1개, 완전히 녹으면 3개 |

블롭은 죽기 전의 기본 속도에서 30~50을 한 번 뺍니다. 두 조각은 그 값을 각각 속도와 최대 체력으로 씁니다. 50 미만이면 작은 블롭입니다. 값이 0 이하이면 곧 사라질 개체를 만들지 않고 점액 조각 세 개를 바로 놓습니다. 이때 추가 처치는 기록되지 않습니다. 블롭은 영구 우호나 임시 우호의 종료 시각을 물려받습니다. 이 규칙으로 반려동물 소유권이 생기지는 않습니다.

[생애 기록](crt-core/src/world/lifecycle.rs)에 부모의 생성 번호, 사망 시각과 위치, 분열에 사용한 값과 생성된 칸을 기록합니다. 저장을 열 때는 이 정보와 시드, 데이터 정의에서 개체별 능력치와 전리품을 다시 계산한 다음 [구역 이동](crt-core/tests/migration.rs)을 반영합니다. 범위 공격은 시작할 때의 대상에게 한 번씩만 적용됩니다. 긴 행동 도중 태어난 개체는 태어난 시각 이후부터 행동점을 얻습니다.

[BN 원본 저장](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/tests/rusty_twilight/offspring_test.cpp) 16개에서 처치 전후를 비교했습니다. 원본 폴더를 지운 뒤에도 [여덟 장면의 마지막 일격](scripts/native-save-smoke.py)을 재개합니다. BN에서 갈라진 작은 블롭은 종의 기본 체력 40보다 큰 체력 48과 속도 48을 가질 수 있습니다. [가져오기와 복원](crt-core/tests/bn_world/native_spawns.rs)에서 이 개체의 체력 상한은 48입니다. 새로 분열할 때 쓰는 난수는 별도라서 BN과 조각의 크기와 자리가 달라질 수 있습니다.

v0.204.0까지의 저장은 기존 사망 규칙을 유지합니다. v0.209.0부터 새로 가져온 월드에서는 바닥에 놓인 BN 시체도 [종류, 부패와 부활 시각](crt-core/src/world/lifecycle/imported.rs)을 유지합니다. 그전에 가져온 월드에서는 일반 물품입니다. 뇌 블롭 사망 시 다른 블롭의 지배를 해제하는 동작, 균류의 포자 방출과 지형 변화는 남아 있습니다.

v0.208.0부터 새 캠페인과 새로 가져온 BN 월드에서는 [부머의 담즙 폭발](crt-core/src/world/death/clouds/bile.rs)이 옆의 생존자를 실명시키고 몬스터를 비틀거리게 합니다. 거대한 부머는 옆의 주민도 실명시키고 빛나는 점액을 묻힙니다. 몬스터에게 이 효과를 저장하는 것, 담즙과 점액으로 인한 구토, 수건과 안약으로 닦아 내는 동작은 남아 있습니다.

## 죽는 몬스터가 폭발하거나 불을 낼 때

v0.206.0부터 새 캠페인과 새로 가져온 BN 월드에서 일부 몬스터는 죽을 때 폭발하거나 불을 번지게 합니다. 멀리서 쏘거나 벽을 사이에 두세요. 가장 가까운 몬스터에게 불이 붙었으면 옆 정보 칸에 `불붙음`이 나옵니다. 터미널 지도는 불붙은 몬스터를 빨간 배경으로 표시합니다. 색을 끄면 오른쪽에 ▲를 붙이며, 이 표시는 76열 이상에서만 보입니다. 타일 창은 몬스터 위에 작은 불꽃을 그립니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/blast_chain/test.sav --seed 317 --replay 'd'
cargo run --quiet --locked -- --import-bn-world demo/blast_wall/test.sav --seed 317 --replay 'dd' --save breach-v206.json
cargo run --quiet --locked -- --load breach-v206.json --replay 'dw'
cargo run --quiet --locked -- --import-bn-world demo/fuel_fire/test.sav --seed 317 --replay 'd#'
cargo run --quiet --locked -- --import-bn-world demo/fuel_spark/test.sav --seed 317 --replay 'd'
cargo run --quiet --locked -- --import-bn-world demo/burning_zombie/test.sav --seed 317 --replay '..' --save burning-v206.json
cargo run --quiet --locked -- --load burning-v206.json --replay '...'
```

* 첫 방호복 로봇을 쓰러뜨리면 뒤에 있는 두 번째 로봇도 터집니다. 첫 폭발이 여섯 부위에 피해를 주고, 두 번째 폭발이 다시 여섯 부위에 피해를 줍니다. 옆에 있던 군인 좀비는 체력 62, 더 멀리 있던 좀비는 65가 남습니다. 처치 수는 둘이 아니라 하나입니다.
* 두 번째 공격에 소형 전차가 파괴됩니다. 폭발이 옆 벽 한 칸을 뚫고 반대편 좀비의 체력을 25 줄입니다. 저장을 불러와 잔해가 있는 칸으로 간 다음 뚫린 곳으로 나가 보세요.
* 휘발유 좀비는 이미 불타고 있어 폭발하면서 주변 칸에 불을 퍼뜨립니다. **#** 으로 현재 칸의 불을 확인합니다.
* 다음 휘발유 좀비는 불이 붙지 않은 상태입니다. 죽을 때 불길에 휩싸이지만 폭발하지 않습니다. 시드가 다르면 불이 붙지 않고 끝날 수도 있습니다.
* 마지막 좀비는 불에서 나온 뒤에도 계속 탑니다. 저장할 때 체력이 67이고, 3초 뒤 불이 꺼질 때 50입니다. 불에 타 죽은 몬스터는 처치 수에 넣지 않습니다.

### 사망 시 폭발과 화재의 규칙

[폭발](crt-core/src/world/death/bursts.rs)은 죽은 몬스터의 전리품과 소지품을 놓은 뒤에 일어납니다. 새 캠페인에서는 BN처럼 전차의 잔해와 남은 포탄을 그 폭발 뒤에 놓습니다. 바닥이나 차량에 놓인 EMP 폭발물이 죽인 때에는 폭발보다 먼저 놓습니다. 네 가지 사망 함수를 처리합니다.

| 사망 함수 | 몬스터 | 결과 |
| --- | --- | --- |
| `EXPLODE` | `mon_hazmatbot` | 피해 30, 반경 3 |
| `EXPLODE` | `mon_spawn_raptor_unstable` | 피해 10, 반경 2 |
| `EXPLODE` | `mon_uafv_xm246e1` | 피해 50, 반경 3. 잔해와 남은 포탄도 남김 |
| `FOCUSEDBEAM` | `mon_turret_searchlight` | 피해 20, 반경 2 |
| `CONFLAGRATION` | `mon_gas_zombie` | 불타고 있으면 화재 83단계, 아니면 절반 확률로 1단계 |
| `FIREBALL` | `mon_zombie_flamer` | 불타고 있으면 절반 확률로 화재 15단계를 남기고 시체는 사라짐. 아니면 시체만 남음 |

폭압은 거리에 따라 줄어듭니다. 방호복 로봇은 1칸에서 30, 2칸과 3칸에서 15입니다. 전차는 각각 50과 25입니다. 아주 작은 몬스터는 0.5배, 작은 몬스터는 0.8배, 큰 몬스터는 1.5배, 거대한 몬스터는 2배를 받습니다. 몬스터의 타격 방어는 전부 적용합니다. 타격 방어가 11인 군인 좀비는 30 중 19를 받습니다. 생존자는 여섯 부위에 한 번씩 피해를 받습니다. 몸통과 머리는 50~100%, 팔다리는 75~125%이고, 방어구는 각각 방어의 50%와 40%만 막습니다. 단단한 벽은 바로 뒤를 가립니다. 폭발은 중심과 바로 옆 칸에 강도 3의 연기를 남기고, 그 바깥 칸에는 여덟 번에 한 번꼴로 남깁니다.

소리의 크기는 피해에 90을 더한 값이고 191을 넘지 않습니다. 새 캠페인에서는 투척 폭발물과 폭발탄에도 몬스터의 방어를 전부 적용하지만, 소리는 종전의 150을 유지합니다. v0.205.0까지 시작한 캠페인은 몬스터 방어의 40%만 적용하는 예전 계산을 씁니다.

폭발에 휘말린 몬스터도 폭발하면 [대기열](crt-core/src/world/ranged/explosion.rs)에 들어갑니다. 진행 중인 폭발의 모든 피해를 먼저 처리하고, 죽은 순서대로 다음 폭발을 하나씩 처리합니다. 앞에서 죽은 몬스터는 다음 폭발의 대상이 아닙니다. 다만 새 캠페인에서 폭발 도중에 전차가 죽으면, 대기열을 먼저 모두 처리하고 잔해와 포탄을 놓은 다음 진행 중인 폭발을 이어 갑니다. 그래서 남은 폭압이 포탄을 터뜨릴 수 있습니다. 생존자가 폭발로 죽으면 연사의 남은 탄이나 무술의 추가 타격은 나가지 않습니다. 대기열에 있던 폭발은 계속됩니다.

사망 시 폭발은 [길을 막은 벽과 가구를 부숩니다](crt-core/src/world/settlement.rs). 폭압이 BN `bash`의 `str_min` 이상이면 뚫립니다. 일반 벽 `t_wall`은 40이므로 전차가 바로 옆에 있을 때만 부서집니다. 뚫린 칸 너머의 대상은 같은 폭발에 노출됩니다. 투척 폭발물과 폭발탄은 아직 벽을 부수지 못합니다.

웨이브 2에서는 벽이 무너지면 위층의 물건과 시체가 아래로 떨어집니다. BN 저장에서 가져온 시체는 떨어지지 않으며, 시체가 남아 있는 동안에는 그 칸의 바닥도 뚫리지 않습니다.

[휘발유와 화염 몬스터의 불](crt-core/src/world/death/clouds.rs)은 중심에서 한 겹씩 고르게 퍼집니다. 넓은 곳에서는 얇게 깔리고 벽 사이에서는 칸마다 강해집니다. 화염 좀비가 남긴 15단계는 BN 측정처럼 가운데 강도 3과 주변 열두 칸의 강도 1로 나뉩니다.

[몬스터에게 붙은 불](crt-core/src/world/death/burning.rs)은 강도 2 이상의 불에서 옮고 자리를 떠나도 이어집니다. 4초짜리 불은 붙는 순간 한 번, 그 뒤 매초 한 번씩 다섯 번, 모두 여섯 번 피해를 줍니다. BN이 남은 시간 0에서 한 번 더 태우고 효과를 지우기 때문입니다. 가져온 불은 저장된 초보다 한 번 더 탑니다. 살로 된 몬스터는 한 번에 5~10, 식물은 10~20을 잃고 열 방어가 이를 줄입니다. 방어가 피해를 모두 막으면 꺼지지만, 붙는 순간의 첫 피해를 막은 것만으로는 꺼지지 않습니다. 남은 시간은 50초까지 쌓입니다. 액체이거나 불에 강한 몬스터에게는 붙지 않습니다.

폭발과 불에 죽은 몬스터는 누구의 처치로도 세지 않습니다. 종류별 처치 수를 세는 의뢰에도 더하지 않습니다. 정해진 개체를 없애는 의뢰는 그 개체가 이렇게 죽어도 진행되고 [저장도 다시 열립니다](crt-core/src/world/community/field/tests.rs). 출혈로 죽은 몬스터는 여전히 생존자의 처치입니다. v0.205.0까지 시작한 캠페인에서는 종전대로 필드에서 죽은 몬스터를 생존자의 처치로 셉니다.

직전 행동에서 생존자가 본 [휘발유와 화염 몬스터의 죽음](crt-core/src/world/death/flames.rs)은 화면에 한 줄로 알립니다. 여럿이면 가장 위험한 결과를 먼저 쓰고 나머지 수를 붙입니다. `--replay` 결과의 `flame_deaths`에는 `fizzled`, `ignited`, `exploded` 중 하나가 나옵니다. 보이는 몬스터의 `burning_moves`는 불이 꺼질 때까지 남은 행동점이고 100이 1초입니다.

BN과 다르게 둔 점은 다음과 같습니다.

* BN은 폭발 도중 죽은 몬스터의 폭발을 그 자리에서 먼저 처리합니다. CRT는 진행 중인 폭발이 끝난 뒤에 처리합니다. 측정한 연쇄 폭발에서는 두 순서의 피해 합계가 같아, 순서가 결과를 바꾸는 장면은 아직 대조하지 못했습니다.
* BN은 약해지는 힘으로 같은 칸을 여러 번 때리고 난수를 더합니다. CRT는 폭발마다 한 번, `str_min`과 비교합니다.
* BN의 `conflagration`은 아홉 칸에서 불을 퍼뜨려 겹치는 정도에 따라 총량이 달라집니다. CRT는 [BN 측정](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/tests/rusty_twilight/detonation_test.cpp)에서 나온 83단계로 고정합니다. 놓을 칸이 모자라면 남은 양은 버립니다.
* BN의 `focused_beam`에는 조준한 방향으로 `fd_dazzling`을 놓는 코드가 있습니다. 측정에서는 조준값을 담은 `processor`가 먼저 떨어져 광선이 생기지 않았습니다. CRT는 광선을 만들지 않고 그 칸의 `processor`를 없앱니다.
* BN은 보이지 않는 휘발유 좀비가 죽어도 불이 붙거나 꺼졌다는 문장을 냅니다. CRT는 본 것만 알립니다. BN이 소리로만 알리는 폭발도 보였다면 같은 줄에 적습니다.

부서진 가구와 물품이 직접 적힌 지형은 잔해를 남깁니다. `t_wall`처럼 물품 그룹 `wall_bash_results`를 쓰는 벽은 아직 바닥만 남기고 잔해를 놓지 않습니다. 사망 시 폭발이 바닥 물품과 차량을 부수거나, 주민을 다치게 하거나, 생물을 날려 보내는 효과도 없습니다. 몬스터에게 불을 붙이는 것은 아직 불 필드뿐입니다. BN에서는 소이탄과 열 피해도 불을 붙이고, `VOLATILE` 몬스터 3종은 총이나 전기에 맞아도 불이 붙습니다. BN과 달리 불타는 몬스터가 주변을 밝히지도 않습니다.

지형을 바꾸는 주문을 쓴 칸을 나중에 부수면 v0.205.0까지는 저장을 다시 열지 못했습니다. v0.206.0은 [이런 저장](crt-core/src/world/death/tests/breach.rs)도 엽니다.

[BN 원본 저장](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/tests/rusty_twilight/detonation_test.cpp)과 [재개 검사](scripts/native-save-smoke.py)는 폭발, 방어구, 연쇄 폭발, 탐조등, 사망 시 화재와 불타는 몬스터의 여섯 시나리오를 다룹니다. [폭발](crt-core/src/world/death/tests/bursts.rs), [벽 붕괴](crt-core/src/world/death/tests/breach.rs)와 [불](crt-core/src/world/death/tests/burning.rs)의 회귀 검사는 생존자가 폭발로 죽은 저장까지 다시 엽니다. v0.205.0까지의 저장은 폭발과 새 불 규칙 없이 기존 사망 규칙을 유지합니다.

## 원래 월드에서 농가 방문 의뢰 이어가기

두 의뢰의 목적지를 확인해 보세요. 농가 방문은 현재 지형이 `farm_2`여야 합니다. 배리의 귀환은 저장된 낙농장 좌표까지의 거리가 오버맵 한 칸 이내여야 합니다.

```sh
cargo run --quiet --locked -- --mission-info MISSION_REACH_FARM_HOUSE
cargo run --quiet --locked -- --mission-info MISSION_ISHERWOOD_BARRY_1
```

의뢰가 진행 중인 BN 월드를 가져오면 대화 메뉴에서 **N**으로 의뢰를 바꿀 수 있습니다. `community.native_objective`는 이동이 더 필요할 때 `travel`, 현재 위치에서 조건을 충족하면 `ready`입니다. 해당 범위를 벗어나면 다시 이동해야 합니다. 의뢰인이 가까이 있을 때 **C**와 **.**으로 보고합니다.

[원본 이동 판정](crt-core/tests/bn_world/native_progress.rs)은 저장된 서브맵만 목적지 후보로 삼습니다. 목표가 있는 구역을 새로 생성하거나 거기까지의 통행을 보장하지 않습니다. [프로세스 간 검사](crt/tests/checkpoint/compatibility.rs)에서는 첫 저장 뒤 원본 폴더를 지웁니다. 농가에 들어갔다가 벗어나면 보고가 거절되며 같은 파일에 덮어쓰려던 저장도 바뀌지 않습니다.

실제 BN의 출발·도착·이탈·완료 네 저장에서 주인공의 절대 위치와 두 의뢰의 번호, 진행 상태를 비교했습니다. 원본에서 독립한 주민은 `solo_` 뒤의 이름이 그 주민과 일치하고 원본 세력 기록에 알려진 평판이 있을 때만 복원합니다. 이전 버전으로 시작한 두 저장에서는 종전의 방문 판정을 유지했습니다.

## 상인에게 돌아가 뒤편 창고 열기

상인의 첫 의뢰를 수락하고 동쪽 창고의 적을 쓰러뜨린 뒤 대피소로 돌아와 보고합니다. 시드 42의 이동과 전투를 담은 입력 파일을 사용합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-giver evac_merchant --replay-file crates/docs/back-bay.keys --save bay-v142.json
```

마지막 적을 쓰러뜨려도 잠긴 금속문은 남아 있습니다. 상인에게 보고하면 문 두 칸이 바닥으로 바뀌고 신용 50,000과 교역권 25장을 받습니다. 이 예제에서는 교역권이 발밑에 놓입니다. 상인은 다음 의뢰를 제안합니다.

[창고 회귀 검사](crt/src/tests/campaign/community/back_bay.rs)는 `evac_center_9`에서 24마리를 처치하고 복귀합니다. 보고 직전과 직후에 각각 저장을 다시 엽니다. [완료 처리](crt-core/src/world/community/back_bay.rs)는 원본 `end.update_mapgen` 사각형의 양 끝 (0, 23)과 (1, 23)을 포함하며 그 옆의 벽은 유지합니다. 이전 규칙으로 시작한 캠페인에는 이 변경을 소급하지 않습니다.

## 의사가 내린 두 의뢰의 평판 비교하기

`python3 crates/scripts/demo-worlds.py demo`로 예제 폴더를 한 번 만듭니다. 의료용 소프트웨어를 전달해 신용 80,000을 받은 뒤 의사의 두 번째 의뢰를 수락합니다. 보상 선택 직전의 같은 저장에서 무보수 보고와 유급 보고를 비교하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/doctor/test.sav --seed 42 --replay '"c."na."nu' --save favor-v143.json
cargo run --quiet --locked -- --load favor-v143.json --replay '.'
cargo run --quiet --locked -- --load favor-v143.json --replay 'c.'
```

두 경우 모두 `mission_opinions`에 기록된 의사의 평가는 17, 분노는 −2입니다. `reputation`에서 소속 세력의 호감과 존중은 각각 9, 힘은 10입니다. 무보수로 보고하면 첫 의뢰의 신용만 남고, 유급으로 보고하면 신용이 330,000이 됩니다.

[평판 계산](crt-core/src/world/community/events/standing.rs)은 BN의 `mission_success`를 따릅니다. 달러 단위 평가액의 제곱근을 소수부에 비례한 확률로 반올림해 호의 수치를 정합니다. 의뢰인 평가는 1에 호의의 5분의 1을 더한 만큼 오르고 분노는 1 떨어집니다. 소속 세력의 호감·존중·힘은 1에 호의의 10분의 1을 더한 값만큼 오르며 한 번에 최대 10입니다. 각 나눗셈의 나머지는 버립니다. `volunteer_opinions`와 `native_contact`에는 무보수로 인한 추가 변화와 가져온 원래 의견이 따로 남습니다.

BN에서 의사의 두 의뢰와 농가·낙농장 방문 두 건을 비교했습니다. 배리가 떠날 때 직전 소속이 성공 점수를 받고, 새 독립 세력은 원본 `no_faction`의 기본값에서 시작합니다. 이전 캠페인은 원래의 정산을 유지합니다.

## 카를로스에게 배울 기술 살펴보기

주민과 대화 중에 **Y**로 기술 목록을 엽니다. **K**로 첫 줄에서 마지막 줄로 이동한 뒤 저장합니다. 재개 후 **J**로 첫 줄에 돌아가거나 **.**으로 목록을 닫으세요.

```sh
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --seed 42 --replay '"yk' --save tutor-v144.json
cargo run --quiet --locked -- --load tutor-v144.json --replay 'j'
cargo run --quiet --locked -- --load tutor-v144.json --replay '.'
```

시드 42에서 카를로스가 가르칠 수 있는 기술은 17개입니다. `community.teachable_skills`에는 학생과 교사의 현재 레벨이 나오고 `selected_skill`은 선택한 기술을 나타냅니다. 목록을 보는 동안 시간과 경험치, 신용은 변하지 않습니다.

[교습 목록](crt-core/src/world/community/teachers.rs)은 문맥에 따라 달라지는 `weapon`을 제외한 27개 기술에서 교사의 레벨이 더 높은 것만 보여 줍니다. 새 주민은 BN 직업 99개에 있는 324개 규칙과 흥정 보너스를 사용합니다. 별도 난수열을 사용하므로 같은 시드의 BN과 생성 결과가 다를 수 있습니다. 이미 저장된 주민의 레벨은 다시 추첨하지 않습니다.

원본 BN의 SQLite 월드 네 개에서 교사와 학생의 기술 번호와 레벨을 비교했습니다. 시드 42와 43에서 자연 생성한 주민은 각각 23개, 레벨을 지정한 교사는 각각 21개와 20개가 일치했습니다. CRT는 문자열 ID 순으로 정렬하고 BN은 내부 정수 ID 순으로 정렬합니다. [화면 검사](crt/src/tests/campaign/community/teacher_skills.rs)는 두 언어와 두 터미널 크기에서 첫 행과 마지막 행을 확인합니다.

## 삽을 전달하고 캠프의 화장실 찾아가기

다섯 번째 캠프 의뢰에서 시작합니다. 대피소의 삽을 건네고 저장한 뒤, 동쪽 캠프에 가서 남쪽 한 칸을 조사합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_BUILD_CAMP_5 --shelter-item shovel --replay '"a."c.' --save camp-v145.json
cargo run --quiet --locked -- --load camp-v145.json --replay 'aeddvag>>>>>>>>d888888666|2'
```

신용 2,500을 받고 숯 훈연기를 구해 달라는 다음 제안을 받습니다. `homestead`에 화장실의 닫힌 문(3, 7)이 표시됩니다. 이 단계부터 시작하면 앞선 의뢰의 방책은 생기지 않습니다.

[캠프 공사](crt-core/src/world/community/camp_upgrades.rs)는 여섯 차례의 납품 중 다섯 번 지도를 바꿉니다. 1·2단계에는 널빤지로 벽을 세우고 3단계에는 밧줄로 문과 도르래를 설치합니다. 4단계의 톱 또는 수리 도구는 지도에 영향을 주지 않습니다. 원본 의뢰의 `bow_saw`는 기본 물품에 정의되어 있지 않아 `saw`나 `misc_repairkit`을 구하면 됩니다. 5단계에는 화장실을, 6단계에는 훈연대와 가마를 짓습니다.

[현장 검사](crt-core/src/world/community/field/tests/camp_upgrades.rs)에서 공사할 칸이 막힌 경우 물품과 보상이 그대로 남는지 확인합니다. 첫 방문 전, 머무는 동안, 떠난 뒤에도 완료한 작업만 반영하며 문을 다시 열거나 닫은 기록을 복원합니다.

## 농가에서 화술 수업 이어가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만듭니다. 농가에 도착한 뒤 **"**로 대화를 열고 **Y**로 수업 목록을 봅니다. **J**로 화술을 고르고 **Z**와 **.**으로 의뢰 보상을 수업으로 받습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/farm_lesson/test.sav --seed 42 --replay 'a"yjz.' --save speech-v146.json
cargo run --quiet --locked -- --load speech-v146.json --replay '"z."nc.'
```

첫 30초에 `mission_lessons`의 진행량은 3,000이고 아직 경험치는 없습니다. 다시 대화해 **Z**와 **.**으로 남은 25초를 마치면 화술이 1레벨이 됩니다. 다시 대화를 열고 **N**, **C**, **.**으로 배리의 의뢰를 골라 보고합니다. 이때 신용 20,000을 받습니다.

[수업](crt-core/src/world/community/events/lesson.rs)은 완료한 의뢰와 교습 진행량을 따로 기록합니다. 기본 시간은 60초에 학생 레벨의 30배를 더한 뒤 교사 레벨을 뺀 값입니다. 속도·지능·근접전 레벨에 따라 초당 진행량이 달라집니다. 공격으로 중단된 마지막 틱은 다시 수행해야 합니다. 수업을 마쳐야 현재 레벨에 1을 더한 값의 100배만큼 연습치를 받습니다.

[완료 검사](crt-core/tests/skill_lesson.rs)와 BN의 `ACT_TRAIN` 실측을 비교했습니다. CRT는 매번 최대 30초씩 진행하며 마지막 틱도 1초로 셉니다. 원본에서 같은 턴에 남은 행동 점수와 과거 최고 레벨에 따른 복구 배율은 반영하지 않습니다.

## 납품한 모루를 농장에서 확인하기

카를로스에게 모루 하나를 건넵니다. 오두막을 지나 동쪽 두 번째 지역인 말 농장에서 동쪽 한 칸을 조사한 채로 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c.aeddvag>>>>>>>>d>>>>>>>>d66666|6' --save anvil-v147.json
cargo run --quiet --locked -- --load anvil-v147.json --replay ''
```

두 결과의 `homestead`에서 (6, 12)의 흙바닥 `t_dirtfloor`와 모루 `f_anvil`을 확인할 수 있습니다. 농장을 처음 방문하기 전에 전달해도 모루가 설치됩니다.

[농장 공사](crt-core/src/world/community/farm.rs)는 카를로스에게 철제 또는 청동 모루 하나를, 에디에게 돌 120개를 전달하면 해당 현장을 바꿉니다. 에디의 창고에는 숯가마, 돌 화덕과 점토 가마를 놓은 뒤 중첩 도면을 적용합니다. 작업 구역이 막혀 있으면 보고를 거절하고 물품을 남겨 둡니다.

크리스의 의뢰에서는 정찰탑 2층에서 배리와 대화한 뒤 돌아와 보고하면 오두막을 수리합니다. 수리한 오두막을 처음 방문할 때 보급품과 말이 생기고 차량을 켠 경우 마차도 생깁니다. 회귀 검사에서는 탑의 전투와 먼 거리를 이동하는 과정을 단축하고, 두 번의 경사로 이동과 대화, 복귀 보고, 재방문과 재개를 확인했습니다. 토지 소유권은 바뀌지 않습니다.

## 못을 구하러 가기 전에 제재소 둘러보기

못 6,800개를 요청하는 의뢰를 수락하고 동쪽으로 갑니다. 서쪽 입구에서 저장하고 지도를 다시 엽니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_LUMBERMILL_GET_6800_NAILS --replay '"a.aeddvag>>>>>>>>d' --save mill-v148.json
cargo run --quiet --locked -- --load mill-v148.json --replay ''
```

`Occupied Lumbermill`의 (0, 23)에서 시작합니다. 현장에는 벌목꾼 15명이 있고, 다음 목적지는 `evac_center_18`입니다. 이 예제에서는 의뢰만 수락했습니다. 못을 전달하면 외벽과 보강문이 생기고, 이어서 담요 여섯 장을 전달하면 침대 여섯 개가 있는 숙소와 지붕이 생깁니다.

[제재소](crt-core/src/world/community/lumbermill.rs)는 본체 네 구역과 지붕 네 구역, 북쪽 연결 도로 두 구역을 사용합니다. 외곽 벌목지 11구역은 생략합니다. 외벽 공사 뒤에는 북쪽으로 돌아가 (35, 24)의 보강문을 여세요. 숙소가 완성되면 (46, 65)에서 **]**로 가장자리를 딛고 올라가고 **[**로 내려올 수 있습니다. 이 동작은 숙소 지붕 가장자리에 한정됩니다.

[조작 검사](crt/src/tests/campaign/community/lumbermill.rs)는 납품할 물품을 선반에 미리 놓고 수락, 보고, 출입과 등반을 실행합니다. 담요 의뢰에서 바로 시작하면 숙소만 짓습니다.

## 진료소에 실험 도구 전달하기

간호사의 다섯 번째 의뢰를 수락하고 화학 실험 도구를 건넵니다. 동쪽으로 가서 목장에 들어간 뒤 저장합니다. 서쪽으로 나갔다가 곧바로 돌아옵니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_RANCH_NURSE_5 --strength 20 --dexterity 20 --melee 10 --shelter-item chemistry_set --replay '"a."c.' --save nurse-v149.json
cargo run --quiet --locked -- --load nurse-v149.json --replay 'aeddvag>>>>>>>>d' --save clinic-v149.json
cargo run --quiet --locked -- --load clinic-v149.json --replay 'ad'
```

간호사는 다음 의뢰를 제안합니다. 목장 서쪽 입구는 남쪽 도로 옆의 (0, 214)이고 진료소의 실험 도구는 (113, 141)에 있습니다. `item_instances`에서 두 방문의 `chemistry_set`을 비교하면 같은 물건 한 개가 남아 있습니다.

[타코마 목장](crt-core/src/world/community/ranch_works.rs)에서는 감독관 17건, 간호사 10건, 바텐더 5건 중 28건이 지도 갱신 75개를 실행합니다. 웨이브 1부터 지상 81구역 전체와 위층 14구역, 사일로 상부 두 층을 구성합니다. v0.207.0까지 시작한 캠페인은 남쪽 지상 28구역만 엽니다. 입구 좌표는 시드 42의 값이며, 칸이 막혀 있으면 가장 가까운 빈칸을 쓰므로 다른 시드에서는 조금 다를 수 있습니다. 원본에는 주민 14명과 차량 15대의 배치 지시가 있습니다. 차량이 들어갈 수 없는 자리에는 새 차량을 만들지 않습니다.

[연속 보고 검사](crt-core/src/world/community/field/tests/ranch_works.rs)는 물품을 준비한 뒤 한 월드에서 세 의뢰 계열을 끝까지 진행합니다. 완공한 층을 재방문해 주민 번호와 물품 위치, 차량 수를 대조합니다. 이미 가져간 물건과 사망한 주민은 다시 생기지 않습니다. 공사장의 물건을 치울 때는 접힌 차량과 만료 기록이 필요한 소환물을 보존합니다.

웨이브 1에서는 [의뢰가 넘겨준 땅](crt-core/src/world/community/land.rs)의 주인도 바뀝니다. 에디의 돌 의뢰(`MISSION_ISHERWOOD_EDDIE_1`)를 보고하면 농장 별채의 20×20칸이 이셔우드 가족의 땅이 되고, 본부 호송 의뢰(`MISSION_ROBOFAC_INTERCOM_2`)를 보고하면 본부 지상의 15×15칸과 5×5칸이 각각 자유 상인과 로보팩 보조대의 땅이 됩니다. 그 땅에 놓인 물건은 자동으로 줍지 않습니다. 물건이 있는 칸에 서면 지도 아래 줄에, 주변 물건 목록에서는 고른 물건 위에 주인이 나옵니다. 주인은 완료한 의뢰에서 다시 계산하므로 저장 형식은 그대로입니다.

## 큰 망치를 들고 피난소 옥상에 오르기

상인의 태양광 패널 의뢰를 수락하고 대피소에서 큰 망치를 주워 장착합니다. 첫 명령은 동쪽 현장에 도착할 때까지, 두 번째 명령은 지상과 옥상에서 잠긴 금속문을 부수고 설치 예정지에 도착할 때까지 진행합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --shelter-item hammer_sledge_heavy --quest-id MISSION_FREE_MERCHANTS_EVAC_4 --replay '"a.aeddvag,12.=>>>>>>>>d' --save solar-v150.json
cargo run --quiet --locked -- --load solar-v150.json --replay-file crates/docs/solar-roof.keys --save roof-v150.json
cargo run --quiet --locked -- --load roof-v150.json --replay ''
```

재개하면 72×72 옥상의 (21, 36)에 있습니다. 아직 패널을 납품하지 않은 상태입니다. 상인에게 태양광 패널 열 개를 전달하면 옥상 네 구역에 나뉘어 설치됩니다.

[발전 설비](crt-core/src/world/community/solar_array.rs)는 지상 여섯 구역과 옥상 아홉 구역을 연결합니다. 지상 출입구를 통해 (24, 37)이나 (46, 37)의 계단에 접근합니다. 의뢰 현장에 필요한 범위만 구성해 지하와 옥탑 일부는 생략합니다. 구판의 단일 차고 경로와 상인의 첫 번째 창고는 유지합니다.

[조작 검사](crt/src/tests/campaign/community/solar_array.rs)에서는 납품 재료를 준비해 두고 보고, 문 파괴, 계단 이동과 저장을 확인합니다. 패널마다 일사량과 날씨를 반영해 발전량을 계산합니다. 같은 시각에 패널 하나를 철거하고 전력망을 다시 조사해 발전량이 줄었는지 검사합니다.

## 유도 자세를 유지하며 가라테 배우기

예제 월드 `demo/style_lesson`에서 농가로 이동하고 대화합니다. **Y**로 수업을 살펴보고 **J**로 두 번째 무술인 가라테를 골라 **Z**와 **.**으로 수련을 시작하세요. 이후에는 **"**로 다시 대화를 열고 **Z**와 **.**으로 최대 60초씩 수련합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/style_lesson/test.sav --seed 42 --replay 'a"yjz."z."z."z."z."z."z."z."z."z."z."z."z."z."z.' --save karate-v151.json
cargo run --quiet --locked -- --load karate-v151.json --replay '"z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."y'
```

첫 명령은 15분이 지난 지점에서 저장합니다. 영하의 날씨 때문에 이때까지의 진행량은 83,760입니다. 남은 20분 34초를 마치면 `tactics.styles`에 `style_karate`가 추가됩니다. 유도가 계속 선택되어 있고 교본 한 권과 기존 경험치 88은 그대로 남습니다. 교사가 가르칠 수 있는 다른 무술은 영춘권과 합기도입니다.

[교습 목록](crt-core/src/world/community/teachers.rs)은 BN 주민이 배운 순서대로 무술을 기술 앞에 표시합니다. 기존 `ma_styles` 배열이 있으면 중첩 기록보다 먼저 읽습니다. 중복 항목, 기본 자세와 이미 알거나 수련 중인 무술은 제외합니다.

[수련 검사](crt-core/tests/bn_world/style_training.rs)에서 중간에 같은 교본을 읽는 동작을 거절하고, 두 번의 수업으로 배운 무술과 원래 선택을 재개 후 대조합니다. 명목상 30분인 수련에도 기술 교습과 같은 속도·지능·근접전 보정을 적용합니다. 마지막 틱 이전에는 무술을 얻을 수 없습니다.

## 모루를 건네고 말 갑옷 받기

시드 42에서 카를로스의 첫 의뢰를 수락하고 모루를 건넵니다. 저장을 다시 열어 **"**와 **M**으로 다음 부탁을 확인하세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c.' --save armor-v152.json
cargo run --quiet --locked -- --load armor-v152.json --replay '"m'
```

`leather_armor_medium_quadruped` 한 벌과 두 번째 의뢰가 남습니다. 첫 의뢰에 적힌 50,000센트는 평판 계산에 쓰입니다. 이 의뢰는 거래 신용을 지급하지 않으므로 카를로스와 거래할 때 잔액은 0입니다.

[의뢰 정산](crt-core/src/world/community/events/payment.rs)은 원본의 `has_generic_rewards`와 성공 대화의 응답 조건을 확인합니다. 기본 의뢰 177종 중 21종은 일반 보상을 사용하지 않습니다. 이 중 18종에 적힌 명목 금액의 합은 574,000센트입니다. 이 금액이 신용에 더해지지 않아도 물품 지급과 지도 변경, 대화와 후속 제안은 각각 처리합니다.

기존 저장은 시작 당시의 규칙과 신용 잔액을 유지합니다. 새 의뢰 화면의 `mission.trade_credit`에서 실제 지급액을 확인하세요. 별도의 사용자 정의 대화 효과는 해석할 수 있는 규칙에 한해 실행합니다.

## 상인의 허가를 받고 데이브의 숙소에 들어가기

데이브의 옥상 의뢰를 직접 선택합니다. 첫 입력 파일은 동쪽 피난소에서 상인의 허가를 받고 멈춥니다. 이때는 옥상으로 가는 문이 잠겨 있습니다. 두 번째 파일로 데이브에게 돌아가 보고한 뒤 마지막 파일로 새 숙소에 들어가세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_BEGGAR_2_PERMISSION --replay-file crates/docs/dave-approval.keys --save permit-v153.json
cargo run --quiet --locked -- --load permit-v153.json --replay-file crates/docs/dave-report.keys --save reported-v153.json
cargo run --quiet --locked -- --load reported-v153.json --replay-file crates/docs/dave-roof.keys --save shelter-v153.json
cargo run --quiet --locked -- --load shelter-v153.json --replay ''
```

두 번째 동쪽 지역의 옥상 (26, 42)에서 재개합니다. 잠긴 문은 보고할 때 열 수 있게 바뀌고, 숙소와 차양이 한 번씩 설치됩니다. 데이브는 의뢰를 준 곳에 남습니다.

[데이브의 의뢰](crt-core/src/world/community/roof_permission.rs)는 상인의 승인과 성공 보고를 분리합니다. `evac_center_19`에서 허가를 받고 보고하면 피난소 행복도와 숙소 단계가 각각 1 증가합니다. 이미 부순 문은 복원하지 않습니다. `evac_center_8` 옥상의 6×6 숙소 바로 위에는 북쪽으로 한 칸 어긋난 차폐층이 생깁니다. 해당 층은 아래층의 비와 햇빛을 가립니다.

상자 수집에서 이 의뢰로 자동 전환하지 않습니다. 태양광 설비 납품은 별도 의뢰입니다. 방문 전에 보고해도 처음 들어갈 때 같은 구조가 생깁니다.

## 영입한 동료에게 흡입기 건네기

흡입기 의뢰를 수락하고 **F**와 **.**으로 환자를 동료로 영입합니다. 첫 예제는 **C**로 흡입기를 건네고, 두 번째 예제는 **Z**로 흡입기를 건네면서 궁술을 배웁니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a."f."c.' --save friend-v154.json
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a."f."z.' --save ally-v154.json
```

두 경우 모두 동료가 회복하고 거래 신용은 0입니다. 첫 예제에서 개인 신뢰가 9 올라갑니다. 두 번째 저장에는 궁술 5,900 중 3,000이 진행된 상태가 남습니다.

[동료 판정](crt-core/src/world/community/events/companion.rs)은 의뢰 종료 효과를 적용한 직후의 관계를 사용합니다. 경비 임무를 맡긴 정식 동료는 여전히 동료입니다. 임시 동행은 해산하거나 경비로 전환하면 끝납니다. 농가까지 안내한 뒤 동행을 마치는 의뢰와 배리의 독립은 각각 신용 60,000센트와 20,000센트를 지급합니다.

원본을 가져올 때는 주민의 세력과 태도, 구버전 동료 변환 규칙을 함께 확인합니다. 플레이어에게만 남은 추종자 번호가 주민의 현재 관계를 덮어쓰지 않습니다. 동료에게 물품을 주거나 수업을 받는 동작과 신용 지급은 별도로 계산합니다.

## 저장할 때 듣던 화술 수업 마치기

예제 월드 `demo/active_lesson`에는 화술 수업을 듣던 생존자와 교사가 있습니다. 교사 옆에서 **"**로 대화하고 **Z**와 **.**으로 수업을 잇습니다. 한 번에 30초까지 진행합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/active_lesson/test.sav --seed 42 --replay '"z.' --save active-v155.json
cargo run --quiet --locked -- --load active-v155.json --replay '"z."z.'
cargo run --quiet --locked -- --import-bn-world demo/paused_lesson/test.sav --seed 42 --replay '"z' --save paused-v155.json
cargo run --quiet --locked -- --load paused-v155.json --replay '.'
```

첫 파일은 30초가 지났을 때 저장합니다. 이어서 37초를 더 공부하면 화술 연습치가 73에서 273으로 오릅니다. `demo/paused_lesson` 예제는 수업을 중단한 채 저장한 경우입니다. 작업량이 21만 남아 다음 한 턴에 끝납니다. 두 예제 모두 교사와의 신용 5,000센트, 진행 중인 항생제 의뢰, 채혈관과 USB 메모리를 유지합니다.

[수업 가져오기](crt-core/src/world/bn_save/nearby/lesson.rs)는 현재 `ACT_TRAIN`을 먼저 확인합니다. 현재 행동이 비어 있을 때는 대기열의 첫 행동을 확인합니다. 교사는 원본의 주민 번호로 찾습니다. 교사를 찾을 수 없거나 과목과 남은 작업을 확인하지 못하면 경고와 함께 그 수업을 생략합니다. 다른 주민과 의뢰는 계속 가져옵니다.

[저장 검사](crt-core/tests/bn_world/native_training.rs)는 기존 연습치와 새 경험치를 별도 검증합니다. `bn_import.lesson`은 변환 시점의 값이고 `mission_lessons`는 현재 진행 상태입니다. **Z**는 기존 활동을 이어가므로 수강료를 다시 청구하지 않습니다. 대기열에 있던 수업에 **W**로 다시 신청할 때에는 교사의 수업료와 대화 조건을 적용합니다.

## 이전 화술 레벨로 돌아가기

`demo/recover_lesson`의 생존자는 한때 화술 2레벨이었고 지금은 1레벨에 연습치 73입니다. 마지막 한 턴을 남겨 두고 저장한 뒤 수업을 마쳐 보세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/recover_lesson/test.sav --seed 42 --replay '"z' --save recover-v156.json
cargo run --quiet --locked -- --load recover-v156.json --replay '.'
```

화술 수업에서 400 경험치를 받아 2레벨로 복귀합니다. 레벨이 오르면 연습치가 0이 되고 `training.recovery`의 화술 항목이 사라집니다. 그 뒤의 수업에는 일반 경험치를 적용합니다.

[기술 성장](crt-core/src/character/training.rs)은 원본의 `highestlevel`이 현재 레벨보다 높을 때만 회복 목표를 가져옵니다. 일반 연습은 집중 및 특성 보정 이후에, 교습은 종료할 때 지급량을 두 배로 계산합니다. 레벨을 직접 올리는 Lua 구매도 도달한 목표를 지웁니다.

[회복 검사](crt-core/src/world/bn_save/nearby/lesson/tests/recovery.rs)에서 승급한 뒤에도 가져온 최고치로 이전 수업 지급량을 검증합니다. 지원하는 레벨 범위는 0부터 10입니다. 시간이 지나면서 기술이 떨어지는 규칙은 아직 적용하지 않습니다.

## 우옌에게 교역 배우기

우옌에게 물건을 팔아 신용 1,875센트를 마련합니다. **"**로 대화를 열고 **W**로 수업을 신청한 뒤 **J**와 **K**로 과목을 고릅니다. **.**으로 교역 수업을 시작하고, **"**와 **Z**로 이어서 공부할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver refugee_UyenTran --replay 'ws"s1."w."z' --save fee-v157.json
cargo run --quiet --locked -- --load fee-v157.json --replay '.'
```

처음 30초를 공부한 뒤 저장한 파일에는 신용 875센트가 남아 있습니다. **.**으로 남은 28초를 마치면 교역이 1레벨이 됩니다. 신용이 부족하면 **S**로 같은 교사에게 물품을 파세요. 정식 동료는 무료로 가르칩니다.

푸드퍼슨은 첫 신청 때 설득이 필요합니다. 아래 두 예제에서는 각각 수업 목록이 열리고, 거절 뒤 다시 말을 걸었을 때 거절 이유가 표시됩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 98 --quest-giver true_foodperson --replay '"w.' --save ask-v157.json
cargo run --quiet --locked -- --campaign --seed 108 --quest-giver true_foodperson --replay '"w."w' --save refusal-v157.json
```

[수강 기록](crt-core/src/world/community/events/private.rs)은 교사별 판매 대금, 의뢰 보상과 수업료를 검증합니다. 기술은 현재 레벨에 1을 더해 제곱한 뒤 1,000센트를 곱하고, 무술은 800센트를 받습니다. 수강료는 시작할 때 한 번만 냅니다.

[교습 조건](crt-core/src/world/community/events/tuition.rs)은 우옌과 푸드퍼슨의 원본 대화 변수, 동료의 허기·갈증·피로와 대기 시간을 확인합니다. 동료는 설득에 실패하면 한 시간 뒤에 다시 요청할 수 있고, 수업 시작 후에는 여섯 시간을 기다립니다. 임시 동행은 무료 교습 자격을 주지 않습니다. 동료가 직접 차량을 모는 상태와 전체 교환 화면에서의 차액 정산은 지원하지 않습니다.

## 도적 야영지와 송신탑 정찰하기

첫 명령으로 상인의 두 번째 의뢰를 수락하고 동쪽 들판의 야영지에 들어갑니다. 새 파일을 열면 밴 한 대, 사륜 오토바이 한 대와 오토바이 두 대가 원래 위치에 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_FREE_MERCHANTS_EVAC_2 --replay '"a.aeddvag>>>>>>>>d' --save bandits-v158.json
cargo run --quiet --locked -- --load bandits-v158.json --replay ''
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_ROBOFAC_MERC_1_RADIO --replay '"a.aeddvag>>>>>>>>d' --save tower-v158.json
```

마지막 명령은 별도 캠페인에서 로봇 공장의 무선 의뢰를 시작합니다. 송신탑 거머리 열 마리 중 `mon_leech_radio` 한 마리만 표적입니다.

[의뢰 현장](crt-core/src/world/community/start_sites.rs)은 야영지에 깔개 세 장과 혈흔 여섯 칸을 추가합니다. 구 경비대의 첫 의뢰는 산장의 회전 방향에 맞춰 지뢰 네 개를 놓습니다. 다음 의뢰의 피난소는 아홉 구역을 연결해 경비와 사냥꾼을 배치합니다. 이미 있는 의뢰인은 한 명으로 유지합니다.

차량 연료는 100%를 상한으로 사용합니다. 등장 위치가 막힌 주민과 몬스터는 가까운 빈칸을 탐색합니다. 표적의 위치와 신원은 별도로 확인합니다.

## 기본 속도 80으로 수업 마치기

`demo/speed_lesson`은 화술 교습을 받던 생존자의 기본 속도가 80이고 저장 당시의 임시 속도 보너스가 19입니다. 변환 후 **Z**로 공부를 이어 보세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/speed_lesson/test.sav --seed 42 --replay '"z.' --save speed-v159.json
cargo run --quiet --locked -- --load speed-v159.json --replay '"z."z.'
```

수업을 30초 진행하면 남은 작업량이 6,681에서 3,981로 줄어듭니다. 두 번 더 계속하면 총 75초 만에 수업이 끝납니다. 원본의 임시 보너스는 이어받지 않고 현재 몸 상태와 장비에 맞춰 다시 계산합니다.

기본 속도는 보고서의 `load.base_speed`에, 지금 적용하는 속도는 `load.speed`에 남습니다. 이 예제에서 지능 6과 근접 기술 3을 적용하면 초당 작업량이 90입니다. 일반 이동에서도 저장된 기본 속도에 현재 보정을 적용합니다. 구판에서 이미 변환한 저장 파일은 기존 속도 규칙을 유지합니다.

## 같은 종의 두 마리 중 표적 구별하기

구 경비대의 세 번째 의뢰를 고르고 들판에 들어갑니다. 그라보이드 두 마리 중 `Little Guy`라는 이름이 붙은 한 마리가 표적입니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 12 --dexterity 12 --melee 5 --quest-id MISSION_OLD_GUARD_REP_3 --replay '"a.aeddvag>>>>>>>>d' --save target-v160.json
cargo run --quiet --locked -- --load target-v160.json --replay ''
cargo run --quiet --locked -- --campaign --seed 42 --strength 12 --dexterity 12 --melee 5 --quest-id MISSION_ASSASSINATION --replay '"a.aeddvag>>>>>>>>d' --save airport-v160.json
```

저장 파일을 다시 열면 이름과 표적 정보가 같은 개체에 남습니다. 시야에 들어온 상대의 이름은 조준 화면에서도 확인할 수 있습니다. 공항 의뢰에서는 표적과 호위 네 명이 각각 다른 이름을 씁니다.

[의뢰 대상](crt-core/src/world/community/identities.rs)은 네 의뢰에서 표적과 호위 여덟 명의 이름을 보존합니다. CLI의 `monsters[].name`은 고유명이 있을 때만 표시됩니다. 처치 판정에는 원래 대상의 식별자를 사용합니다. 목장으로 파견된 감독의 특성은 `mission_rewards.residents`의 `NPC_MISSION_LEV_1`으로 남습니다. 이 특성에 따른 별도 파견 메뉴는 포함하지 않습니다.

## 같은 수업을 계속하거나 다시 신청하기

`demo/reapply_lesson`에는 화술 수업을 중단한 생존자와 다시 신청할 수 있는 교사가 있습니다. 첫 명령으로 **W** 신청 화면을 저장합니다. 같은 파일에서 두 가지 선택을 비교해 보세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/reapply_lesson/test.sav --seed 42 --replay '"w' --save tuition-v161.json
cargo run --quiet --locked -- --load tuition-v161.json --replay 'z."z."z.' --save continued-v161.json
cargo run --quiet --locked -- --load tuition-v161.json --replay '."z."z.' --save paid-v161.json
```

두 번째 명령은 **Z**로 남은 67초를 무료로 마칩니다. 세 번째 명령은 **.**으로 재신청을 확인해 수업료 4,000센트를 내고 대화에 1초를 더 씁니다. 양쪽 모두 이전 작업량을 이어받아 화술 연습치 273으로 끝납니다. 의뢰도 그대로 유지됩니다.

[재신청](crt-core/src/world/community/events/lesson/native.rs)은 BN 대기열 첫 수업을 맡은 교사와 원래 과목을 연결합니다. 교사의 일반 교습 조건도 적용하며 이미 진행 중인 수업에는 재신청을 허용하지 않습니다. 수업 중 멈춘 의사에게 다시 학비를 낼 필요 없이 **Z**로 계속할 수 있습니다. 거래 신용이 모자란 상태에서 **W**를 확인해도 신용과 진행량은 그대로입니다.

## 데이브의 부탁을 수락하거나 미루기

`demo/dave.sav`의 생존자는 데이브가 부탁한 작은 상자, 접착테이프, 중간 상자, 플라스틱 시트와 큰 상자를 가지고 있습니다. 첫 명령은 다섯 의뢰를 차례로 수락해 물건을 건넨 뒤, **1.**로 상자의 용도를 묻고 **2.**로 동행을 제안합니다. 데이브의 대답을 들은 자리에서 저장합니다.

```sh
cargo run --quiet --locked -- --seed 42 --import-bn demo/dave.sav --quest-giver refugee_beggar2 --replay '"a."c."a."c."a."c."a."c."a."c."1.2.' --save dave-v162.json
cargo run --quiet --locked -- --load dave-v162.json --replay '4.' --save later-v162.json
cargo run --quiet --locked -- --load dave-v162.json --replay '3.' --save promise-v162.json
```

두 번째 명령은 **4.**로 결정을 미룹니다. 나중에 다시 **"**로 말을 걸고 **1.**로 계획을 물을 수 있습니다. 세 번째 명령은 처음 저장한 대화에서 **3.**으로 상인에게 허가를 구하겠다고 약속합니다. 이때 옥상 의뢰가 시작되고, 실제 허가는 상인을 만나야 받습니다.

[데이브의 대화](crt-core/src/world/community/dave.rs)는 원본의 세 대화 주제와 응답 조건을 읽습니다. 동행을 제안하지 않고도 상자에 대해 물은 뒤 **3.**으로 도움을 약속할 수 있습니다. 주민들이 이미 합류한 경우에는 동행 제안이 나타나지 않습니다. 예제는 접착테이프를 200회분 준비합니다. 원본 의뢰 데이터에 수량이 따로 지정되지 않아 납품 검사는 기본 수량 1을 사용합니다.

## 주문 교습을 이어서 마치기

`--magical-nights`를 켜고 원본 교사의 마법 화살 수업을 불러옵니다. **"**로 대화를 열어 **Y**로 과목을 확인합니다. 주문이 무술과 기술보다 먼저 나옵니다. **Z**로 남은 수업을 무료로 이어가고, **W**로 새 수업을 신청하거나 중단한 수업을 다시 결제합니다. **.**을 누르면 한 번에 최대 300초 동안 공부합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_lesson/test.sav --magical-nights --seed 42 --replay '"z' --save spell-v163.json
cargo run --quiet --locked -- --load spell-v163.json --replay '.' --save learned-v163.json
cargo run --quiet --locked -- --import-bn-world demo/spell_practice/test.sav --magical-nights --seed 42 --replay '"w' --save practice-v163.json
cargo run --quiet --locked -- --load practice-v163.json --replay '."z.' --save trained-v163.json
```

첫 두 명령은 작업량이 21 남은 수업에서 마지막 1초를 보냅니다. 처음 배우는 마법 화살과 함께 MAGUS 클래스, `create_rune_magus`와 `crystallize_mana`를 얻습니다. 세 번째와 네 번째 명령은 레벨 2 학생이 레벨 5 교사에게 500센트를 내고 재신청합니다. 남은 수업을 마치면 이 시드에서 경험치는 6,632에서 6,635로 오릅니다. 기존 클래스의 잊어버린 주문은 다시 생기지 않습니다.

[주문 교습](crt-core/src/world/community/events/lesson/spells.rs)은 교사의 원본 주문서와 학생의 경험치를 사용합니다. 신규 수업은 기본 속도에서 2~6시간, 이미 아는 주문은 1시간 분량입니다. 수업 중 속도가 달라지면 실제 소요 시간도 달라집니다. `demo/spell_tuition`의 교사에게 **W**로 마법 화살을 처음 신청하면 1,000센트가 듭니다. **Z**로 28번 더 공부하면 첫 대화까지 8,459초가 걸립니다. 의뢰 수업은 보상을 받는 대신 선택할 수 있습니다.

중단 후 다른 방법으로 주문을 배웠다면 수업료는 현재 지식으로 계산합니다. 남은 작업과 경험치 배수는 [원본 활동](crt-core/src/world/bn_save/nearby/lesson.rs)을 따릅니다. 원본의 주문 수련은 마지막에 경험치의 소수 부분을 한 번 추첨합니다. CRT는 같은 저장에서 같은 결과를 내는 자체 난수열을 쓰므로 BN과 1 차이가 날 수 있습니다. 클래스 포기 확인이 필요한 사용자 정의 수업은 제안하지 않습니다. 교사가 없거나 수업량을 확인할 수 없으면 원본을 가져올 때 경고하고 해당 활동을 생략합니다.

## 마법서에서 클래스 얻기

`--magical-nights`로 시작하면 대피소에서 마법 화살을 배울 수 있습니다. **W**로 북쪽의 밝은 곳에 가서 **0M**으로 교재를 열고 **.**으로 읽으세요. **0S**로 주문 목록을 열면 마법 화살이 첫 번째에 있습니다. **J**를 한 번씩 누르면 클래스 보너스로 받은 룬과 마나 결정화 주문을 차례로 볼 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --seed 42 --replay 'w0m.0s' --save book-v164.json
cargo run --quiet --locked -- --load book-v164.json --replay 'j' --save rune-v164.json
cargo run --quiet --locked -- --load rune-v164.json --replay 'j' --save crystal-v164.json
```

마지막 명령은 마나 결정화를 선택한 상태로 저장합니다. 처음 MAGUS가 되면 0레벨 주문 세 개를 얻습니다. 교사에게 먼저 배워도, 같은 클래스의 다른 책을 읽어도 클래스 보너스는 한 번만 받습니다.

[마법서 학습 기록](crt-core/src/world/community/events/lesson/spells/books.rs)은 책을 다 읽은 시각과 수업을 마친 순서에 따라 클래스와 보너스를 복원합니다. 읽다가 다치거나 도중에 학습이 중단되면 새 주문을 얻지 못합니다. 직접 배운 주문과 시작할 때 알던 주문은 보너스보다 먼저 표시합니다. 두루마리로 먼저 익힌 `crystallize_mana`는 원래 목록에 남습니다. 구판의 저장을 열면 그 버전의 주문 순서와 습득 규칙을 유지합니다.

[실제 교재 열 종류의 검사](crt-core/tests/bn_world/spell_books.rs)에서 여덟 마법 클래스는 각자의 룬과 공용 결정화 주문을 줍니다. ADVENTURER와 BLADEMASTER는 선택한 기술만 줍니다. 타고난 클래스나 이미 획득한 클래스에 속하는 주문을 더 배워도 잊은 보너스는 돌아오지 않습니다.

## 원본에서 읽던 마법서 마저 읽기

BN에서 새 주문을 공부하던 중에 저장했다면 `--import-bn-world`와 `--magical-nights`로 불러오세요. 다른 행동으로 시간이 흐르기 전에 **0M**으로 마법서를 열고 **E**로 이어 읽기를 선택합니다. 남은 작업량과 예상 시간을 확인한 뒤 **.**을 누르세요. 예제 파일은 `python3 crates/scripts/demo-worlds.py demo`로 만듭니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_reading/test.sav --magical-nights --seed 42 --replay '0me' --save reading-v165.json
cargo run --quiet --locked -- --load reading-v165.json --replay '.' --save learned-v165.json
cargo run --quiet --locked -- --import-bn-world demo/spell_dark/test.sav --magical-nights --seed 42 --replay '0me.' --save dark-v165.json
cargo run --quiet --locked -- --import-bn-world demo/spell_implant/test.sav --magical-nights --seed 42 --replay '0b.0me.' --save light-v165.json
```

첫 예제는 속도 83에서 작업량 29만 남은 시점입니다. 한 턴 뒤 마법 화살과 MAGUS의 보너스 주문 두 개를 얻습니다. 두 번째 예제에서는 덮개를 씌운 램프가 빛을 내지 않아 한 턴 뒤 독서가 끝나고 주문을 얻지 못합니다. 마지막 예제에서는 **0B**와 **.**으로 이식 전등을 켜고 이어 읽습니다. 메뉴를 살펴보거나 저장해도 학습은 유지됩니다. 기다리거나 걸으면 취소됩니다.

[원본 학습 기록](crt-core/src/world/bn_save/nearby/study.rs)에는 공부할 주문이 있고 책의 물품 번호는 없습니다. 이미 시작한 학습은 책을 잃어도 이어갈 수 있습니다. [이어 읽기](crt-core/src/world/community/events/lesson/spells/books/native.rs)는 원본의 작업량을 유지하고 매 턴 현재 속도와 조명을 확인합니다. 작업량이 한 턴에 못 미쳐도 한 턴을 사용합니다. 중단한 교사 수업이 있어도 책을 읽을 수 있습니다. 대기열에만 있는 독서는 복구하지 않습니다.

[상시 광원](crt-core/src/world/senses/passive.rs)은 `GENERIC` 물품의 `LIGHT_N` 값을 사용합니다. `demo/spell_lamp`의 덮개가 열린 원자력 램프는 실내에서 밝기 20을 제공합니다. 배터리가 필요한 도구와 불붙은 담배는 상시 광원에서 제외합니다. 이전 버전에서 만든 캠페인은 처음 사용한 조명 규칙을 유지합니다.

## BN에서 수련하던 주문 마저 연습하기

이미 아는 주문을 연습하던 중에 저장했다면 **0M**과 **E**로 해당 수련을 선택하세요. 시간제는 남은 작업량과 예상 시간을 보여 줍니다. 승급 수련은 다음 주문 레벨에 도달하면 끝나므로 예상 시간이 없습니다. **.**으로 이어갑니다. 예제 파일은 `python3 crates/scripts/demo-worlds.py demo`로 만듭니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_level/test.sav --magical-nights --seed 42 --replay '0me' --save level-v166.json
cargo run --quiet --locked -- --load level-v166.json --replay '.' --save promoted-v166.json
cargo run --quiet --locked -- --import-bn-world demo/spell_unlit/test.sav --magical-nights --seed 42 --replay '0me.' --save unlit-v166.json
cargo run --quiet --locked -- --import-bn-world demo/spell_disabled/test.sav --magical-nights --seed 42 --replay '0me.' --save disabled-v166.json
```

첫 예제에서 마법 화살의 경험치는 4,880점입니다. 1점을 더 얻으면 승급하고, 불러오기 전에 얻은 19점까지 합쳐 주문학 연습 20점을 받습니다. 두 번째 예제에서는 어두워서 수련이 끝납니다. 주문 경험치는 4,531점으로 유지되고 주문학에 31점이 반영됩니다. 마지막 예제는 주문학 연습을 꺼 둔 상태입니다. 주문은 승급하지만 기술 경험치와 집중력은 유지됩니다.

[수련 기록](crt-core/src/world/community/events/lesson/spells/books/native/practice.rs)은 원본의 주문 경험치와 이번 수련에서 얻은 점수를 구분합니다. `powers.report.experience`는 이어 읽은 뒤에 새로 얻은 점수입니다. 주문학 연습은 수련이 끝날 때 한 번만 계산합니다. 다른 행동으로 시간을 보내거나 공격으로 수련이 끊기면 이미 얻은 주문 경험치만 남습니다. 한 번 시작한 시간제 수련은 최고 레벨을 넘어도 지정한 시간까지 이어집니다.

BN과 같은 능력치와 난이도 식을 쓰지만 난수열은 다릅니다. 같은 저장을 다시 열면 CRT에서 얻는 경험치와 승급 시점은 재현됩니다. BN에서 다음 턴에 얻을 점수까지 일치하지는 않습니다. `demo/spell_timed`와 `demo/spell_capped`에서는 각각 보통 속도와 속도 83에서 마지막 한 턴을 확인할 수 있습니다.

## 마법서 수련 시간 정하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **0M**으로 마법서를 열고 이미 아는 주문을 고릅니다. **;**를 누르면 30분에서 1시간, 2시간, 4시간, 8시간, 다음 승급까지 순서로 바뀝니다. **,**는 반대 방향입니다. **.**으로 시작합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/book_level/test.sav --magical-nights --seed 42 --replay '0m1,' --save book-v167.json
cargo run --quiet --locked -- --load book-v167.json --replay '.' --save raised-v167.json
cargo run --quiet --locked -- --import-bn-world demo/book_timed/test.sav --magical-nights --seed 42 --replay '0m1;.' --save timed-v167.json
```

첫 예제는 경험치가 4,880점인 마법 화살을 선택한 뒤 저장합니다. 다시 열고 1점을 얻으면 바로 승급해 수련이 끝납니다. 마지막 예제에서는 1시간을 지정합니다. 추위로 독서 속도가 느려져 실제로는 1시간 14분 56초가 걸립니다. 주문학 훈련을 꺼 두었으므로 주문 경험치만 오릅니다.

[수련 기록](crt-core/src/world/community/events/lesson/spells/books/manual.rs)은 주문을 처음 익힌 때와 교사 수업, 마법서 수련의 순서를 보존합니다. 시간제는 승급 후에도 남은 분량을 읽습니다. 예를 들어 속도 100에서 시작한 1시간 수련은 360,000만큼 읽어야 합니다. 마지막 턴에는 남은 분량만 반영합니다. 최고 레벨이 된 주문으로 새 수련을 시작할 수 없습니다.

`0m1.`, `0m1;.`, `0m1;;.`, `0m1;;;.`, `0m1,,.`, `0m1,.`으로 여섯 가지를 확인할 수 있습니다. 구판에서 시작한 캠페인은 당시의 고정 연습 시간을 유지합니다.

## 균류 감염 확인과 치료

**#**으로 날씨 화면을 열면 감염 단계, 감염이 진행된 시간과 속도 감소량이 보입니다. **;**로 소지품을 열고 항진균제를 선택해 **!**로 복용하세요. 전신 감염이 나아도 몸에 붙은 포자에 다시 감염될 수 있습니다.

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만든 뒤 다음 명령을 실행합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/fungus/test.sav --seed 42 --replay '.;2' --save fungus-v168.json
cargo run --quiet --locked -- --load fungus-v168.json --replay '!;3!' --save treated-v168.json
cargo run --quiet --locked -- --load treated-v168.json --replay '#'
```

개미가 균류종으로 변하고 생존자의 감염은 3,602초에 2단계가 됩니다. 이어서 항진균제 한 알과 농업용 살균제 한 회분을 사용합니다. 이 예제에서는 포자가 떨어져 네 칸에 퍼집니다. 마지막 명령으로 저장 파일을 다시 열면 네 칸에 생긴 포자가 남아 있습니다. 살균제는 치료에 실패해도 소모되며 자극과 건강 보정을 떨어뜨립니다. 미각 차단 장치를 켜면 사기 감소를 피할 수 있습니다. 저장 전력이 15 kJ를 넘어야 작동하고 15 kJ를 씁니다. 미식가라면 기준과 소모량이 모두 7 kJ입니다.

## 방독면의 마지막 필터 사용하기

**;**로 방독면을 고른 뒤 **A**로 필터를 준비하세요. 가방 안에서도 준비할 수 있습니다. 방호 효과를 얻으려면 **E**로 착용합니다. `helmet_scavenger`는 준비할 때 1회분을 씁니다. **#**으로 날씨 화면을 열면 입과 눈의 방호 수치가 따로 보입니다.

`python3 crates/scripts/demo-worlds.py demo`로 만든 `mask` 예제에서 생존자는 두건과 필터가 1회분 남은 방독면을 쓰고 균류 안개 속에 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mask/test.sav --seed 42 --replay ';1a......#' --save mask-v168.json
cargo run --quiet --locked -- --load mask-v168.json --replay '#.#'
```

6초째에는 흡수량 90, 입 방호 16, 눈 방호 26입니다. 일곱 번째 호흡까지 보호한 뒤 필터가 소진됩니다. 두건과 방독면은 그대로 착용하고 있으며, 입 방호 1과 눈 방호 11이 남습니다. 화면에는 다음 호흡의 노출량이 표시됩니다.

착용 중인 필터마다 연기는 초당 12, 독가스·살균 가스·균류 안개는 각각 15씩 흡수량이 늘어납니다. 합계가 100 이상이면 1회분을 쓰고 흡수량을 0으로 되돌립니다. v0.167.0까지의 캠페인은 10초마다 자동으로 1회분을 쓰는 규칙을 유지합니다.

[환자 검사](crt-core/tests/bn_save/fungal_patients.rs)는 3,602초와 21,602초의 단계 전환, 반복 노출, 면역과 내성, 복용량과 재개를 확인합니다. 3단계에서는 감염 시계가 멈춥니다. 안개가 입과 눈의 방호를 모두 통과하면 각각 600초를 더하고 강도를 1로 되돌립니다. 다시 붙은 포자는 강도를 유지합니다.

일반 생존자가 같은 살균제를 연달아 네 번 먹으면 사기 보정은 −15, −21, −25, −29가 됩니다. 마지막 복용 후 6시간 동안 유지되고 이후 줄어들어 12시간에 사라집니다. BN 원본과 난수열이 달라 치료 성공 횟수는 달라질 수 있습니다. [몬스터 검사](crt-core/tests/bn_world/fungus.rs)는 종 전환 전후의 체력 비율과 친밀도, 기절과 살균 가스 피해를 대조합니다. CRT는 우호적이지 않은 몬스터의 음수 행동력을 0으로 가져옵니다.

[포자 복원](crt-core/src/world/lifecycle/spores.rs)은 방출 시각과 중심 좌표, 포자가 나온 방향을 원래 구역에 기록합니다. 같은 포자의 이동과 사망은 일반 몬스터처럼 처리합니다. [복원 검사](crt-core/tests/bn_save/fungal_patients.rs)에서 살균 가스로 포자가 죽은 뒤 다시 불러와 처치 수와 생존 개체를 확인합니다.

[살균 가스](crt-core/src/world/tactics/effects/gas.rs)에 노출되면 일반 독(`poison`)과 심한 독(`badpoison`)을 각각 추적합니다. 원본 효과에 시간이 0초로 적혀 있어도 해당 행이 남아 있으면 다음 갱신까지 유효합니다. 독 내성이나 해독제의 효과가 끝나는 시점에 맞춰 능력치와 피해를 계산합니다. 원본 저장 파일에서 kJ 미만의 전력은 잘릴 수 있습니다. 장치의 작동 여부는 실제로 불러온 전력으로 결정합니다.

[필터 검사](crt-core/tests/bn_save/fungal_patients/filters.rs)는 `active`, `gas_absorbed`, `overwrite_env_resist`를 실제 장비별로 확인합니다. 동시에 착용한 필터의 잔량은 각각 줄어듭니다. 같은 종류는 두 개까지 겹쳐 쓸 수 있습니다. 투구의 마지막 1회분을 준비에 쓰면 다음 1초 경계까지 활성 상태를 유지합니다. CLI에서 `environmental_protection`은 입·눈 방호, `item_instances[].gas_mask`는 개별 필터의 상태를 보여 줍니다.

[독가스 왕복 검사](crt/tests/checkpoint/weather.rs)는 방독면을 가방에 둔 경우, 준비하지 않고 착용한 경우와 착용 후 준비한 경우를 비교합니다. 마지막 경우에는 독가스에 들어간 첫걸음과 대기 60초 동안 중독이 발생하지 않습니다. 살균 가스의 완전 차단에는 방호 수치 외에 기밀 장비도 필요합니다.

## 차량 두 대의 전지 연결하기

정차한 차량 옆에서 **$**로 차량 화면을 열고 **=**로 전력 케이블을 고릅니다. 연결할 차량과 케이블이 표시된 줄을 선택하고 **.**으로 확정합니다. **[** 또는 **]**로 다른 차량을 고를 수 있습니다. 연결을 끊으려면 양쪽 중 한 곳에서 연결된 줄을 다시 선택하세요. 전선을 담을 공간이 필요합니다.

`python3 crates/scripts/demo-worlds.py demo`로 만든 전기자전거 두 대를 연결합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cables/test.sav --seed 42 --replay '$=2.$]c1*40' --save cables-v169.json
cargo run --quiet --locked -- --load cables-v169.json --replay '.$]=1.' --save isolated-v169.json
```

두 번째 자전거에서 휴대 전지를 40kJ만큼 충전합니다. 이 자전거에서 30kJ, 첫 번째 자전거에서 10kJ를 가져옵니다. 케이블을 회수한 뒤 두 자전거의 잔량은 각각 240kJ와 0kJ입니다. 케이블을 연결한 채로 출발하면 출발 지점에 전선이 떨어집니다.

[전력망 검사](crt-core/tests/vehicle_refrigeration/network.rs)는 고리 모양으로 연결된 차량 네 대의 전지를 한 번씩만 계산합니다. 조명과 냉장고는 연결된 차량에서도 전력을 가져옵니다. 마지막 전력이 끊기면 장치를 끄며 태양광으로 다시 충전돼도 자동으로 켜지지 않습니다. 일반·중량·시험용 케이블의 도달 거리는 각각 3칸, 20칸, 50칸입니다. 견인선은 전력을 전달하지 않습니다. 저장을 다시 열 때는 최초 연결 지점과 각 전지의 초기 잔량도 검사합니다. 다른 접점으로 바꾸거나 초기 에너지를 1 J만 고쳐도 복원을 거부합니다.

CRT는 한 차량의 전지를 합산하고 연결 순서대로 가까운 차량부터 순회합니다. 여러 차량이 동시에 전력을 쓰면 차량 번호 순으로 처리하고 에너지를 J 단위로 기록합니다. BN의 차량 포인터 순서, 개별 전지의 충전율에 따른 분배와 kJ 확률 반올림까지 재현하지는 않습니다. CRT의 **C**와 **U**는 휴대 전지를 직접 연결망에 넣거나 빼는 조작입니다.

## 차량 탱크에 액체 넣고 꺼내기

정차한 차량의 시동을 끄고 **$** 다음 **-**를 누릅니다. 탱크와 용기, 이동 방향을 확인하고 줄 번호를 입력합니다. 일부만 옮기려면 **\*** 뒤에 수량을 입력하세요. **.**으로 확정합니다. 탱크에서 꺼내려면 호스가 필요합니다. **$ J**로 냉장 탱크의 스위치를 따로 켜거나 끌 수 있습니다.

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만듭니다. 첫 두 줄은 정전된 북쪽 탱크에서 우유 두 회분을 꺼내 남쪽 냉장 탱크에 넣습니다. 다음 두 줄은 두 병을 써서 물을 옮깁니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tank_milk/test.sav --seed 42 --replay '~2~2~1$-1.$]-1*2' --save milk-v170.json
cargo run --quiet --locked -- --load milk-v170.json --replay '.$-' --save cool-v170.json
cargo run --quiet --locked -- --import-bn-world demo/tank_water/test.sav --seed 42 --replay '$-2*8' --save tank-v170.json
cargo run --quiet --locked -- --load tank-v170.json --replay '.$-2*3.' --save water-v170.json
```

우유는 북쪽에 10회분, 남쪽에 14회분 남습니다. 물은 탱크에 17회분, 두 번째 병에 5회분 남습니다. 비어 있는 곳에 옮기면 원래 물의 독성 수치도 따라갑니다. 물이 이미 들어 있으면 그 물의 수치가 유지됩니다. 이 예제에서 탱크의 독성은 1, 두 번째 병은 2입니다.

[액체 이송 검사](crt-core/tests/bn_world/vehicle_tank_transfer.rs)는 출발지의 잔량, 용기와 내용물 번호, 중단이나 사망 전까지 완료된 양을 대조합니다. 탱크에 붓는 기본 비용은 이동력 1,000입니다. 호스로 꺼낼 때는 한 턴에 666mL에 해당하는 정수 수량을 옮기고 최소 한 단위는 옮깁니다. 물과 우유 세 회분을 꺼내는 데는 두 턴이 걸립니다. 오염된 물은 독성 1~4, 하수는 1~7까지 읽습니다. 숨겨진 독이나 지원 범위를 넘는 오염은 가져오기를 거부합니다.

[냉장 검사](crt-core/tests/bn_world/vehicle_tank_state.rs)는 탱크의 마지막 검사 시각과 부패량을 보존합니다. 마지막 검사 이후 600초에는 부패량이 그대로이며 601초에 온도를 적용합니다. 기온이 바뀌는 분에 저장했다가 이어서 기다려도 부패량은 같습니다. 지난 검사 시각을 되돌린 저장은 거부합니다. 부패하지 않는 휘발유는 원본의 `last_rot_check`가 0이어도 읽습니다. 60L 냉장 탱크는 30W를 쓰며 냉장 중인 우유의 온도는 최대 2°C입니다. 예제에서 북쪽 우유의 부패량은 815초, 남쪽은 338초입니다. 병으로 옮긴 뒤 1초가 더 지나 816초가 된 우유 두 회분을 넣으면 남쪽은 406초가 됩니다.

일부만 들어가도 BN은 붓기 전 원액 전체의 수량으로 부패량에 가중치를 줍니다. 기존 우유 239회분에 8회분 중 하나만 넣는 검사에서 부패량은 12,000초에서 11,689초가 됩니다. 일반 용기 속 식품은 CRT의 연속 온도 계산을 사용하므로 빈 탱크에 처음 넣을 때는 현재 시각부터 다음 검사를 계산합니다.

## 계곡에서 BN 구역 방문하기

```sh
cargo run --quiet --locked -- --list-maps --expanded
cargo run --quiet --locked -- --survival --sector cave --ranged-kit glock_19 --replay ':>*+.;14.<' --save cave-v018.json
cargo run --quiet --locked -- --load cave-v018.json --replay '>,14.;14e<'
```

계곡 대피소에서 **>**로 들어가고 구역의 첫 칸에서 **<**로 귀환합니다. 시드 42의 동굴 입구는 `[5, 9]`입니다.
위 명령은 [사격](crt-core/src/world/ranged.rs) 후 동굴에 놓은 14번 권총을 다음 방문에서 다시 주워 장착합니다.
15번 탄창에 14발, 16번 묶음에 35발이 남습니다. **G**는 구역에서 귀환점까지 안내하고 **M**은 연결된 대피소 위치를 표시합니다.

[구역 전환](crt-core/src/world/zones.rs)은 시작할 때부터 보유한 물건의 번호를 유지하고, 새 구역 물건에는 최초 진입 시 새 번호를 매깁니다.
주인공의 시간·상태·소지품·난수 상태를 이어가고 지형과 문, 바닥 물건, 몬스터의 상태·추적 남은 시간과 충전기는 구역별로 보관합니다.
이동에는 100 이동점이 들며 출발 시 속도를 반영합니다. 도착한 구역의 적부터 행동합니다. 활성 신관이 남아 있으면 전환을 거부합니다.
`active_zone`, `visited_zones`, `gate`, `target`은 현재 구역, 방문 목록, 입구, 안내 목적지입니다. 송신은 계곡에서만 가능합니다.
`--sector`는 몬스터가 없는 지도도 허용합니다. 시드 42에서 ID 2,501개 중 2,458곳에 진입할 수 있습니다.
42곳에는 시작할 빈칸이 없고 한 곳은 벽 속 물건을 둘 곳이 없습니다.

## BN 구역에서 몬스터와 싸우기

`--encounter 지도ID`로 [BN 구역](#아이템과-몬스터-배치) 한 곳을 탐험합니다. 지도는 24×24칸이며 기본 시드는 42입니다.
탐험할 구역을 먼저 확인하려면 `--mapgen`에 같은 ID와 시드를 지정하세요. 미리보기의 기본 시드는 0입니다.

```sh
cargo run --quiet --locked -- --list-monsters
cargo run --quiet --locked -- --monster-info mon_zombie_prisoner
cargo run --quiet --locked -- --mapgen prison_1_b_9_hidden --seed 42 --spawns json
cargo run --locked -- --encounter prison_1_b_9_hidden
```

교도소에서 생존자 `@`는 `[20, 11]`에, 죄수 좀비는 `[20, 12]`에, 고장 난 사이보그는 `[20, 20]`에 있습니다.
**S**로 남쪽의 죄수 좀비를 맨손으로 세 번 공격하면 체력이 90 → 50 → 10 → 0으로 줄어듭니다.
1.68초에 처치한 뒤 **S**를 한 번 더 누르면 `[20, 12]`로 이동해 전리품 다섯 개를 줍습니다. 이때 경과 시간은 2.68초, 체력은 100, 지구력은 9,876입니다.

```sh
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --replay sss --save prison-v014.json
cargo run --quiet --locked -- --load prison-v014.json --replay s
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --replay 'sss,25.'
```

마지막 명령은 처치 후 제자리에서 **,**로 주변 목록을 열고 25번 줄무늬 셔츠만 줍습니다. 26번 줄무늬 바지는 바닥에 남습니다.
**I**로 소지품을 보고 **;**로 개별 물건의 장착·내려놓기를 선택하세요. 기본 자동 습득에서는 수납 한도를 적용하지 않습니다.
`--manual-pickup`에서는 수납공간이 0ml로 시작합니다. 죄수복을 보관하려면 먼저 수납공간을 제공하는 장비를 찾아 입어야 합니다.

- 탐험에는 생존자 능력치와 지구력, 무기 마모 설정이 적용됩니다. 중계소 임무의 제한 시간이나 송신 목표는 없습니다.
  `--overmap`, `--route`, `--demo`, 대피소 보급품 옵션은 사용할 수 없습니다.
- 리플레이의 `encounter`, `seed`, `world_size`는 지도 ID, 시드, 크기입니다. `phase`는 생존 중에는 `exploring`, 사망하면 `dead`입니다.
  마지막 몬스터를 처치해도 탐험은 계속됩니다. **R**은 확인을 받은 뒤 같은 구역을 처음부터 다시 시작합니다.
- `monsters`에는 살아 있는 몬스터의 ID·위치·체력·현재 태도가 행동 순서대로 나옵니다.
  `unplaced_monsters`는 주변에 적합한 칸이 없어 배치하지 못한 수이고, `item_instances`는 바닥과 소지품에 있는 물건을 모두 보여 줍니다.
- [탐험 화면](crt/src/view/encounter.rs)은 가까이 보이는 몬스터와 적대하는 주민의 이름·체력·태도를 표시합니다.
  일부 몬스터 이름은 BN의 영문 이름을 사용합니다. `@` 기호를 쓰는 가구는 생존자와 구별할 수 있도록 `†`로 표시합니다.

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

`--route`는 표준 출력에 장비를 갖추고 걸어서 이동·공격하는 키를, 표준 오류에 `seed=42 survival=true`를 기록합니다.
시작 능력치를 직접 지정했다면 표준 오류에 힘, 민첩, 근접 전투 기술과 시작 지구력도 함께 표시합니다.
`--replay`는 같은 모드, 시드와 시작 능력치에서 입력을 재생해 최종 상태를 JSON으로 출력합니다.
경로를 만들 때 쓴 습득 옵션, 무기 마모 설정(`--weapon-wear`)과 대피소 배치 옵션(`--shelter-item ID`, `--water-kit`, `--armor-kit` 중 하나)은 재생할 때도 똑같이 지정하세요.
생존 모드에서는 `hp`, `kills`와 살아남은 좀비의 BN ID·체력·위치 목록 `zombies`를 확인할 수 있습니다.
`survivor`에는 힘(`strength`), 민첩(`dexterity`), 근접 전투 기술(`melee`), 현재 지구력(`stamina`)과 최대 지구력(`stamina_max`)이 들어갑니다.
`movement.mode`는 걷기(`walk`) 또는 달리기(`run`)입니다. `movement.can_run`은 현재 지구력으로 달리기를 시작할 수 있는지,
`movement.auto_stopped`는 마지막 행동에서 지구력 때문에 걷기로 돌아갔는지 나타냅니다.
`equipment`에는 손에 든 무기와 몸통에 입은 방어구의 ID(`weapon`, `armor`), 공격력(`attack_damage`)과 몸통 방어구의 방어력(`protection`)이 들어갑니다.
`equipment.attack_cost`와 `equipment.stamina_cost`는 현재 상태에서 **다음 공격**에 드는 시간(0.01초 단위)과 회복 전 지구력 소모량입니다. 공격 시간에는 과적에 따른 속도 감소도 반영합니다.
무기의 사거리(`reach`)는 칸 수입니다. 맨손 사거리는 1칸입니다. 재킷이나 조끼를 입지 않으면 `covers`는 빈 목록이고 `coverage`와 `protection`은 0입니다.
[장갑이나 방패](#장갑과-방패)가 있는 임무에서는 `equipment.gloves`와 `equipment.shield`에 착용한 물건의 BN ID가 나옵니다. 빈 장비 칸의 ID는 `null`입니다.
`shield_side`는 방패를 착용한 쪽(`left` 또는 `right`)이고 `encumbrance`에는 양손(`hand_l`, `hand_r`)과 양팔(`arm_l`, `arm_r`)의 부담이 표시됩니다.
마지막 행동 중 피격이 있었다면 `last_hit.part`와 `last_hit.blocked`에 가장 최근에 맞은 부위와 그 한 번에 막은 피해량이 기록됩니다.
피해를 모두 막았어도 기록하며, 적이 한 번도 때리지 않았으면 `last_hit`을 생략합니다.
모든 임무에서 소지품이 있으면 `inventory`에 아이템 ID별 수량을 기록합니다. 수량이 0인 아이템은 제외하고 소지품이 비면 `inventory` 자체를 생략합니다.
생존 모드나 수동 습득 모드에서는 `item_instances`로 개별 물건의 번호(`instance`), BN 종류 ID(`id`), 위치(`position`), 수량(`count`), 장착 여부(`equipped`)를 확인할 수 있습니다.
바닥 물건의 위치는 `[x, y]`이고, 생존자가 소지하거나 장착하면 `null`입니다. 붕대는 한 묶음에 번호 하나가 붙고 수량은 남은 사용 횟수입니다.
생존 모드에서 `item_instances[].handling_cost`는 속도 보정 전의 물건 취급 비용이고 `two_handed`는 현재 힘으로 양손이 필요한지 나타냅니다.
`--item-info ID`의 `armor`와 `item_instances[].armor`에는 장착 위치(`slot`), 보호 부위(`covers`), 피복률(`coverage`, %), 방어력(`protection`), 부위별 부담(`encumbrance`)이 나옵니다.
목제 방패는 착용하기 전에는 `arm_either`와 `hand_either`로, 오른쪽에 착용한 뒤에는 `arm_r`와 `hand_r`로 표시합니다.
생존 모드의 `weapon_wear`는 [무기 마모 설정](#무기-손상과-파괴)입니다. 마지막 행동에서 무기가 손상되면 `last_weapon_wear`에 종류(`id`), 번호(`instance`), 파괴 여부(`destroyed`)가 나옵니다.
무기의 `item_instances[].weapon_condition`은 손상 횟수(`damage`), 한도(`max_damage`), 손상 단계(`level`)와 현재 타격치(`bashing`)를 보여 줍니다.
같은 물건의 `wear_one_in`이 480이면 명중할 때마다 480분의 1 확률로 손상되고, `null`이면 손상되지 않습니다.
배터리의 `item_instances[].battery`에는 용량(`capacity`), 현재 잔량(`charges`), 재충전 가능 여부(`rechargeable`)가 나옵니다.
`count`와 `inventory`는 배터리 개수를 셉니다. 최상위 `battery`는 임무용 배터리가 마지막으로 바닥에 놓였던 좌표입니다.
용기에는 용량(`capacity_ml`), 내용물을 포함한 무게(`weight_mg`), 외부 부피(`volume_ml`)도 표시됩니다. 빈 용기의 `contents`는 `null`입니다.
액체가 들어 있으면 `contents`에 액체의 `instance`, `id`, 남은 횟수(`charges`), `volume_ml`, `weight_mg`가 나옵니다.
액체를 `inventory`나 `item_instances`에 별도로 집계하지 않습니다. `--water-kit`으로 시작한 임무에는 `"water_kit": true`가 표시됩니다.
수동 습득을 선택하면 `manual_pickup`과 `dangerous_pickups`가 표시됩니다. 생존 모드의 `load`에는 총무게와 안전 한도(`weight_mg`, `capacity_mg`),
수납한 부피와 수납 한도(`volume_ml`, `storage_ml`), 현재 속도(`speed`)가 들어갑니다.
`elapsed_moves`와 `remaining_moves`는 100점이 게임 시간 1초입니다. 속도가 100일 때 행동 비용 100점에 1초가 걸립니다.

| 시드 42의 걷기 완주 경로 | 제한 시간 | 소요 시간 | 남은 시간 | 최종 상태 |
| --- | ---: | ---: | ---: | --- |
| 생존 모드 `--survival` | 284초 | 202.85초 | 81.15초 | 송신 성공, HP 59, 2마리 처치, 방망이·재킷 장착, 붕대 3개 |
| 생존 모드에서 수동 습득 `--survival --manual-pickup` | 280초 | 199.85초 | 80.15초 | 송신 성공, HP 49, 2마리 처치, 방망이·재킷 장착 |
| 평화 모드 `--seed 42` | 271초 | 193.06초 | 77.94초 | 송신 성공 |
| 평화 모드에서 수동 습득 `--seed 42 --manual-pickup` | 272초 | 194.06초 | 77.94초 | 송신 성공 |

수동 습득을 쓰는 생존 경로에서는 출발 위치에서 이웃한 두 칸의 장비를 바로 줍습니다. 창고에서 배터리를 줍는 시간까지 합쳐 기본 경로보다 3초 빠릅니다.
도중에 붕대는 줍지 않으며, 적과 만나는 시점도 달라집니다.

### 걷기와 달리기

생존 모드의 이동 화면에서 `!`를 누르면 걷기와 달리기를 전환합니다. 전환 자체에는 시간과 지구력이 들지 않습니다.
처음에는 걷고, 지구력이 최대치의 **10%를 넘을 때** 달리기를 시작할 수 있습니다.
한 칸 이동한 직후 지구력이 10% 이하면 [BN의 이동 후 처리](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/game.cpp)와 같이 회복 전에 걷기로 돌아갑니다.
회복 후 다시 달리려면 `!`를 누르세요. 제자리 공격으로 지구력이 10% 이하가 되어도 자동 전환은 다음 이동 직후에 판정합니다.

`!`를 포함한 키 입력은 셸에서 작은따옴표로 감싸세요. 시드 42에서 왼쪽 한 칸을 달려갔다가 돌아오는 예입니다.

```sh
cargo run --quiet --locked -- --survival --stamina 1116 --replay '!ad'
cargo run --quiet --locked -- --survival --stamina 1117 --replay '!ad'
```

| 시작 지구력 | 첫 걸음 직후 | 두 번째 걸음 직후 | 1초가 지나 회복한 뒤 | 이동 방식 |
| ---: | ---: | ---: | ---: | --- |
| 1,116 | 1,058 | 1,000 | 1,020 | 걷기로 자동 전환 |
| 1,117 | 1,059 | 1,001 | 1,021 | 달리기 유지 |

첫 번째 예에서는 `auto_stopped`와 `can_run`이 모두 `true`입니다. 회복하면서 다시 달리기를 시작할 만큼 지구력이 찼기 때문입니다.
문 열기, 공격, 장비 변경, 대기에는 각 행동의 원래 시간이 듭니다. 예를 들어 `!ssss`로 세 칸을 달려 문을 열면 1.50초에 문 여는 시간 1초를 더해 2.50초가 걸립니다.

`--route`와 `--demo`는 걸어서 완주합니다. 시드 42에서 기본 완주 입력 맨 앞에 `!`를 붙이면 도중에 걷기로 전환해 136.80초에 송신합니다.
체력 65와 지구력 1,810이 남고 좀비 한 마리를 처치합니다. 속도에 따라 적과 마주치는 시점이 달라져 다른 시드에서 같은 방법으로 완주가 보장되지는 않습니다.

### 생존자 능력치와 지구력

생존 모드에서 기본 능력치는 힘 8, 민첩 8, 근접 전투 기술 0이며 지구력은 가득 찬 상태로 시작합니다.
새 임무를 시작할 때 `--strength`와 `--dexterity`는 1~20, `--melee`는 0~10, `--stamina`는 0부터 데이터에 지정된 최댓값까지 정수로 바꿀 수 있습니다.
예를 들어 아래 두 명령은 같은 생존자가 첫 좀비를 한 번 공격했을 때와 한 번 더 공격해 처치했을 때의 차이를 보여 줍니다.

```sh
cargo run --quiet --locked -- --survival --strength 12 --dexterity 14 --melee 6 --stamina 1250 --replay "aeddva ssssss"
cargo run --quiet --locked -- --survival --strength 12 --dexterity 14 --melee 6 --stamina 1250 --replay "aeddva sssssss"
```

| 시점 | 경과 시간 | 지구력 | 다음 공격 시간 |
| --- | ---: | ---: | ---: |
| 문턱에 도착 | 11.00초 | 1,406 | 1.05초 |
| 첫 공격 직후 | 12.05초 | 1,290 | 1.08초 |
| 처치 직후 | 13.13초 | 1,174 | 1.11초 |

이 생존자는 방망이와 재킷을 갖추면 한 번 휘두를 때마다 지구력을 136 씁니다.
두 공격 모두 1초 경계를 한 번씩 지나므로 매번 20씩 회복합니다. **.**이나 **5**를 누르면 제자리에서 100점(기본 속도에서 1초) 동안 대기합니다.
지구력이 **25% 미만**이면 지도와 소지품에 **부족**이 표시됩니다. 지구력이 낮을수록 공격이 느려지며 0에서도 공격할 수 있습니다.
**I**로 소지품을 열면 현재 방어구와 지구력을 기준으로 무기마다 걸리는 시간과 지구력 소모량을 볼 수 있습니다.

- [게임 밸런스 데이터](../data/json/game_balance.jsonc)에서 최대 지구력 `PLAYER_MAX_STAMINA`(10,000), 턴당 회복량 `PLAYER_BASE_STAMINA_REGEN_RATE`(20), 이동 점수 100당 기본 소모량 `PLAYER_BASE_STAMINA_BURN_RATE`(15)를 읽습니다.
  [카탈로그](crt-core/src/catalog/stamina.rs)는 일부만 지정한 경우 빠진 값에 위 기본값을 씁니다. 세 값 모두 양의 정수만 지원합니다.
- [걷기](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/character.cpp)는 이동 점수에 비례한 기본 소모량에 `(1 + 현재 지구력 / 최대 지구력) / 2`를 곱하고 소수부를 버립니다.
  달릴 때는 기본 소모율을 7배로, 지구력에 따른 보정치를 2배로 늘린 뒤 실제로 쓴 이동 점수에 적용합니다.
  예를 들어 지구력 1,250에서 100점짜리 한 걸음을 걸으면 8을 쓰고 20을 회복해 1,262가 됩니다. 지구력은 걷는 속도에 영향을 주지 않습니다.
- [월드](crt-core/src/world.rs)는 지구력을 먼저 차감하고, 누적 이동 점수가 100의 배수를 지날 때마다 회복량을 더합니다. 차감 후에는 0 미만으로, 회복 후에는 최대치보다 높아지지 않습니다.
  예를 들어 11.00초에 도리깨로 99점짜리 공격을 두 번 하면 12.00초에 한 번만 회복합니다. 다음 회복까지 2점이 남습니다.
  문 여닫기, 장비 변경, 치료 중에도 같은 규칙이 적용됩니다. 소지품을 확인하거나 빈 곳을 향해 도리깨를 휘두르면 시간과 지구력을 쓰지 않습니다.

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

생존자는 체력 100으로 시작합니다. 인접한 좀비 쪽으로 이동하면 제자리에서 공격합니다.
처치한 칸으로 들어가려면 한 번 더 이동합니다. CRT의 공격력은 맨손 피해 40에 무기의 타격 수치(`bashing`)를 더한 값입니다.

아래 표는 무기가 손상되지 않았을 때의 값입니다. 기본 능력치에 방어구가 없고 지구력이 25% 이상인 경우를 가정합니다.

| 공격 방법 | 피해 | 소요 시간 | 지구력 소모 | 일반 좀비 처치 | 부패한 좀비 처치 | 강인한 좀비 처치 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 맨손 | 40 | 0.56초 | 50 | 2회 | 2회 | 3회 |
| 야구 방망이 | 66 | 0.90초 | 120 | 2회 | 1회 | 2회 |
| 볼트 방망이 | 73 | 0.87초 | 103 | 2회 | 1회 | 2회 |
| 곤봉 | 48 | 0.72초 | 75 | 2회 | 2회 | 3회 |
| 목제 도리깨 | 70 | 0.99초 | 150 | 2회 | 1회 | 2회 |

가죽 재킷을 입으면 방망이로 한 번 공격하는 데 1.03초와 지구력 180이 듭니다. 케블라 조끼를 입으면 0.99초와 지구력 120이 듭니다.
같은 경로에서도 무기에 따라 공격 횟수와 적의 이동이 달라질 수 있습니다. `--route`는 방망이와 재킷을 기준으로 계산합니다.

아래 명령으로 시드 42의 첫 전투를 비교할 수 있습니다. 각 줄은 대피소에서 출발해 남쪽 문 앞의 좀비를 처치합니다.

```sh
cargo run --quiet --locked -- --survival --replay "sssssss"
cargo run --quiet --locked -- --survival --replay "w=s sssssss"
cargo run --quiet --locked -- --survival --replay "aeddva sssssss"
cargo run --quiet --locked -- --survival --replay "aa t dddd x aa sssssss"
cargo run --quiet --locked -- --survival --replay "aaa z ddd ssss /s /s"
```

| 시드 42의 첫 전투 | 출발부터 처치까지 | 남은 체력 | 처치한 위치 |
| --- | ---: | ---: | --- |
| 맨손 | 6.12초 | 95 | 문턱 `[101, 81]` |
| 볼트 방망이 | 9.74초 | 91 | 문턱 `[101, 81]` |
| 방망이와 재킷 | 13.06초 | 94 | 문턱 `[101, 81]` |
| 곤봉과 조끼 | 16.64초 | 95 | 문턱 `[101, 81]` |
| 목제 도리깨 | 12.98초 | 100 | 대피소 안 `[101, 80]` |

시간에는 장비를 주우러 이동하는 시간과 장착 시간도 포함됩니다. 장비 없이 `ssss`로 문만 연 뒤 `.`으로 계속 대기하면 29초째에 사망합니다.

- 도리깨를 들고 `/`를 누른 다음 방향키를 누르면 제자리에서 그 방향으로 최대 두 칸 이내의 첫 적을 공격합니다.
  대각선도 가능합니다. **Esc**로 취소할 수 있습니다. 닫힌 문이나 유리창 같은 통행 불가 칸과 시야를 가리는 중간 칸은 공격을 막습니다.
  사거리가 짧거나 유효한 대상이 없으면 시간이 흐르지 않습니다. 방향키만 누르면 평소처럼 이동하거나 인접한 적을 공격합니다.
- 도리깨 예시에서 `ssss`는 문을 여는 데까지의 입력입니다. 첫 `/s`로 두 칸 떨어진 좀비의 체력이 80에서 10으로 줄고 좀비가 문턱까지 다가옵니다.
  두 번째 `/s`로 반격을 받기 전에 처치합니다.
- [턴 처리](crt-core/src/world.rs)는 플레이어의 행동을 먼저 적용하고 살아 있는 좀비를 배치 순서대로 처리합니다.
  플레이어가 쓴 시간을 최대 1초씩 나누어 좀비별 속도에 따라 이동 점수를 더합니다. 추적 중에는 소수점 이하 잔여 점수도 보존합니다.
  대기 키를 눌러도 좀비는 움직입니다. 벽에 막혀 이동할 수 없을 때는 시간이 흐르지 않습니다.
- [추적](crt-core/src/world/chase.rs)은 야간 시야 안에서 장애물에 가리지 않은 생존자를 발견하면 시작됩니다.
  좀비는 반경 6칸 안에서 이동 비용과 다른 좀비의 위치를 고려하고, 시야에서 놓치면 마지막으로 본 곳을 최대 5초간 추적합니다.
  닫힌 문을 스스로 열지 못하며, 목표가 없을 때는 이동 점수를 비축하지 않습니다.
- 체력이 0이 되면 그 행동에서 중계탑에 도착했어도 사망합니다. 시간 초과와 송신 성공보다 사망 판정이 우선합니다.

### 상세 전투와 원거리 공격

```sh
cargo run --quiet --locked -- --survival --combat --shelter-item striped_shirt --replay 'w=sdvdx'
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --combat --replay 'sss?]'
cargo run --quiet --locked -- --survival --ranged-kit glock_19 --replay ':*ddd+d' --save aim-v017.json
cargo run --quiet --locked -- --load aim-v017.json --replay '.-'
```

[상세 전투](crt-core/src/world/combat.rs)를 켜면 공격자의 능력과 방어자의 회피, 명중 보정, 치명타, 13가지 피해 유형을 처리합니다.
날붙이만 있는 무기 23종을 포함해 무기 740종, 의류 436종을 인식합니다. `WARM`과 살점 소재 조건을 충족하는 적은 출혈할 수 있습니다.
`ZAPBACK`의 전기 반격과 맨손 공격 시 `ACIDSPLASH`의 산성 접촉 피해를 처리합니다. 원본의 모든 특수 공격과 주변 산성 파편까지 재현하지는 않습니다.
같은 층에서 같은 부위를 덮으면 겹치는 옷만 벗습니다. 시드 42의 첫 예에서는 12번 셔츠, 5번 재킷과 6번 케블라 조끼를 함께 입습니다.
각 옷의 피복·재료 저항과 손상을 따로 판정합니다. **?**로 전투 기록을 열고 **[**·**]**로 공격별 페이지를 봅니다.

[원거리 데이터](crt-core/src/catalog/ranged.rs)는 총기·활 등 331종, 탄약 350종, 탄창 204종과 폭발 효과 69종을 읽습니다.
[탄약 관리](crt-core/src/world/items/ammunition.rs)에서 `:`는 빈 탄창에 탄약을 채워 삽입합니다. `-`는 탄창을 분리하고 다시 누르면 탄을 꺼냅니다.
힘 8에서 글록 19의 첫 장전은 1,830 이동점, 장전한 탄창을 다시 끼우는 데는 224 이동점이 듭니다.
장전한 총의 무게는 810g이며 탄창을 빼면 총 600g, 탄창 210g입니다. 수납공간이 부족하면 꺼낸 물건은 발밑에 둡니다.
`*`로 조준하고 `+`로 시간을 들여 가늠한 뒤 `.`으로 발사합니다. `;`에서 번호 뒤에 `@`를 붙여 던질 물건을 고릅니다.
`aim`은 현재 커서, `aim_target`은 마지막으로 조준에 시간을 쓴 위치입니다. 탄도와 실제 충돌점은 `ranged_report`, 신관의 절대 만료 시각은 `active_explosives`에 있습니다.
자동 경로는 근접 장비를 사용하며 수동 습득 모드에서는 시작 무기와 탄약을 대피소 바닥에 내려놓습니다.

### 부위별 체력과 치료

[부상 규칙](crt-core/src/world/injuries.rs)은 `--injuries`를 켜면 계곡 생존과 BN 구역 탐험에 적용됩니다.
`--wound`로 [시작 부상](../README.ko.md#부상-치료하기)을 지정해도 켜집니다.
[신체 부위](../data/json/body_parts.json)의 기본 체력에 힘의 세 배를 더합니다.
힘 1·8·20에서는 각 부위가 63·84·120으로 시작합니다. 눈은 머리 체력에 합산합니다.
머리 또는 몸통의 체력이 0이면 사망하고 팔다리가 0이면 골절됩니다. 다리 하나가 잃은 체력 비율에 따라 이동 비용에 최대 50점을 더합니다.
한쪽 다리라도 부러지면 달리기를 중단합니다. 통증에 따른 속도 감소는 과적 페널티와 합산합니다.

```sh
cargo run --quiet --locked -- --survival --wound leg_l:cut:18 --replay sf --save leg-v015.json
cargo run --quiet --locked -- --load leg-v015.json --replay 5
```

시드 42에서 `sf`로 붕대 세 개를 줍고 [치료 화면](crt/src/view/treatment.rs)을 엽니다. 이때 왼쪽 다리 체력은 66/84, 통증은 14, 속도는 94입니다.
한 걸음에 118점, `5`로 왼쪽 다리를 치료하는 데 320점이 듭니다. 지혈에 성공하고 86,397초 동안 붕대 효과가 남습니다.
`injuries.parts`에서 각 부위의 체력, 골절, 출혈 강도와 남은 시간, 교상·감염의 진행 시간, 붕대 상태를 확인합니다.
`injuries.treatment_target`은 권장 부위, `injuries.last_treated`는 마지막 행동에서 치료한 부위입니다. 선택 중이면 `treatment_pending`이 표시됩니다.

- 방어구를 통과한 절단·찌르기·총상 피해가 15를 넘으면 출혈이 시작됩니다. 50부터 강도 2, 75부터 강도 3이며 타격만으로 출혈하지 않습니다.
- BN 붕대는 즉시 회복량 0, 지혈 확률 90%, 치료 비용 300점입니다. 최대 하루 동안 5분 간격으로 회복을 판정합니다. 골절된 부위의 회복 속도는 4분의 1입니다.
- 깊은 교상은 자연 회복 판정을 통과하지 못하면 6시간 후 감염됩니다. 감염이 하루 넘게 지속되면 사망합니다. 기본 붕대로 교상이나 감염을 없앨 수 없습니다.
- 기본 근접 공격은 타격 피해를 줍니다. `--wound`의 교상은 깊은 상처가 생긴 시점부터 시작합니다. 부목·소독약·항생제, 치료 기술과 체질 보정은 포함하지 않습니다.
- [자동 완주 경로](crt/src/mission.rs)는 출혈이 있는 경우 대피소에서 붕대를 확보해 지혈을 시도합니다. 자동 경로로 사망할 때도 직접 플레이할 수 있습니다. 이때 제한 시간은 다치지 않은 상태의 기한을 시작 시점의 평지 보행 시간에 비례해 조정한 값입니다. `--route`와 `--demo`는 실패를 알립니다.

### 무기 손상과 파괴

생존 모드에서 **I**로 손에 든 무기의 상태를 확인합니다. `,`나 `;`로 주변 또는 소지한 무기를 골라 같은 종류도 번호별로 비교할 수 있습니다.
아래 명령은 야구 방망이의 정의를 조회한 뒤 시드 42에서 두 개를 주워 13번만 사용합니다.

```sh
cargo run --quiet --locked -- --item-info bat
cargo run --quiet --locked -- --survival --weapon-wear always --shelter-item bat --replay 'w;13esssssss'
```

`w`로 두 개를 줍고 `;13e`로 13번을 든 뒤 남쪽으로 일곱 번 입력합니다. **8.90초**에 적에게 66 피해를 주고 체력 91이 남습니다.
13번의 손상은 1/4, 타격은 23, 다음 공격력은 63입니다. 12번은 손상 0/4, 타격 26을 유지합니다.

| `--weapon-wear` | 적을 맞혔을 때 |
| --- | --- |
| `normal` (기본) | 생존자 능력치와 재료, 무기 플래그로 손상 확률을 계산합니다. 기본 능력치에서 야구 방망이는 1/480입니다. |
| `always` | 부서질 수 있는 무기라면 매번 손상을 1씩 더합니다. 짧은 임무에서 파괴를 확인할 때 사용합니다. |
| `off` | 무기가 닳지 않습니다. v0.13.0~v0.13.2 저장 파일의 임무는 이 설정을 유지합니다. |

[근접 공격의 마모 판정](crt-core/src/world/wear.rs)은 [BN의 `Character::handle_melee_wear`](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/melee.cpp)를 따릅니다.

BN은 물품 손상을 1/1000 단위로 저장하므로, 규칙 파동 `B_EXACT_WEAR`부터 CRT는 가장 가까운 정수 단계를 물품에 두고 나머지를 `native.wear`(−999~999)에 함께 저장합니다. 정확한 값은 `damage × 1000 + wear`이며, 이후의 손상과 수리는 이 값에서 한 단계(1000)씩 더하거나 빼고 다시 나눕니다. 장착한 탄창과 액체 용기의 마모도 읽으며, 탄창을 분리하거나 용기를 비워도 물품 번호에 붙은 기록이 그대로 남습니다. 정수 단계의 손상에는 필드가 생기지 않고, 이전 파동의 저장에 `wear`가 있으면 거부합니다. 의도적으로 다르게 두는 규칙: 강화(음수 손상)의 1/1000 단위는 읽지 않고, 무기는 정확한 손상 값이 한도를 넘으면 BN처럼 즉시 파괴됩니다. 제작 재료로 들어간 물품은 `wear`를 잃습니다.
인접 공격과 사거리 공격 모두 적을 맞히면 처치 여부와 관계없이 한 번 판정합니다. 빈칸을 향한 공격이나 맨손 공격으로는 무기가 닳지 않습니다.
시드에서 마모 전용 난수를 생성해 적의 피해 주사위와 피격 부위 추첨에 영향을 주지 않습니다.

1. `민첩 / 2 + 근접 전투 기술 + 64 / max(힘, 4)`를 소수로 계산합니다. 기본 능력치에서는 12입니다.
2. [재료](../data/json/materials.json)의 `chip_resist` 중 가장 큰 값을 씁니다. 재료 정보가 없으면 2, 음수이면 0입니다.
   `FRAGILE_MELEE`는 이 값을 6으로 나눕니다. 현재 임무에서는 무기를 제작하지 않아 부품별 저항을 따로 계산하지 않습니다.
3. 두 값을 곱하고 소수부를 버린 다음 `DURABLE_MELEE`이면 4배로 늘립니다. 결과가 N이면 손상 확률은 1/N이며 N이 1 이하면 항상 손상됩니다.
   `UNBREAKABLE_MELEE` 무기는 `always`에서도 손상되지 않습니다.

[무기별 손상](crt-core/src/world/items/durability.rs)은 [BN의 `item::inc_damage()`](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/item.cpp) 한 번을 1로 셉니다.
`damage_states`의 두 번째 수가 한도이고 생략하면 4입니다. 손상 단계는 BN처럼 내부 단위 1,000점으로 환산해 0~4로 계산합니다.
예를 들어 한도가 2라면 단계가 0→2→4로 오릅니다. 한 단계마다 원래 타격치의 10%씩 빼고 소수부를 버립니다. `REDUCED_BASHING`이면 그 결과를 다시 절반으로 줄입니다.

야구 방망이의 타격치는 **26→23→20→18→15**입니다. 손상이 4/4여도 계속 쓸 수 있습니다.
한도를 넘기는 공격까지는 그 무기의 현재 타격치와 공격 시간, 지구력 비용을 적용합니다. 그 뒤 해당 번호만 사라지고 맨손 상태가 됩니다.
예비 무기는 직접 장착합니다. 무기로 쓰던 용기가 깨지면 액체도 함께 잃습니다. 캠페인에서는 부서지기 전에 호환 도구와 재료로 수리할 수 있습니다. 쏟아진 액체의 회수, 무기 강화와 이미 부서진 무기의 부품 회수는 지원하지 않습니다.

### 피격 부위와 방어구

적의 공격마다 [BN의 인체 데이터](../data/json/body_parts.json)에서 가져온 가중치로 피격 부위를 뽑습니다.
[BN의 부위 선택 코드](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/anatomy.cpp)에서 공격자와 방어자의 크기가 같고 명중 보정이 없는 경우를 사용합니다.
`hit_size_relative[1]`에 100을 곱해 정수로 저장합니다. 아래 가중치의 합은 9,999입니다.

| 피격 부위 | 가중치 | 가죽 재킷 피복률 | 케블라 조끼 피복률 |
| --- | ---: | ---: | ---: |
| 몸통 | 3,333 | 90% | 85% |
| 왼팔, 오른팔 | 각각 2,000 | 90% | 0% |
| 왼다리, 오른다리 | 각각 1,200 | 0% | 0% |
| 머리 | 233 | 0% | 0% |
| 눈 | 33 | 0% | 0% |

[방어 판정](crt-core/src/world/chase.rs)은 맞은 부위를 방어구가 덮고, 1부터 100까지 뽑은 수가 피복률 이하일 때 성공합니다.
성공하면 가죽 재킷은 최대 3, 케블라 조끼는 최대 6만큼 그 공격의 피해를 줄입니다.
방패를 찬 팔에 맞으면 방패의 피복률을 별도로 판정합니다. 재킷과 목제 방패가 4의 피해를 함께 막을 때는 총 4까지만 막습니다. 남은 피해는 기본 규칙에서 공통 체력에, 부상 규칙에서 피격 부위에 반영합니다.
한 행동 중 여러 번 맞으면 화면 아래의 전투 기록에는 피해와 방어량의 합계가, 지도 옆에는 마지막으로 맞은 부위와 그때 막은 피해량이 나옵니다.

시드 42에서 `aeddva sssss`까지 진행하면 오른다리에 5 피해를 받습니다. `s`를 한 번 더 누르면 왼팔에 들어온 피해 4 중 재킷이 3을 막습니다.
같은 방망이를 들고 조끼로 바꾼 경우에는 왼팔에 들어온 피해가 모두 적용됩니다.
`aa dddd aa ev ssssss`와 `aa dddd aa ex ssssss`를 재생하면 두 경우의 `last_hit`을 비교할 수 있습니다.

### 장갑과 방패

`--survival --armor-kit`으로 시작하면 대피소 북쪽 한 칸의 볼트 방망이 두 개가 가죽 장갑(12번), 목제 방패(13번), 오른손 펜싱 장갑(14번), 강판(15번), 목제 대형 곤봉(16번)으로 바뀝니다.
리플레이 결과에 `"armor_kit": true`가 표시됩니다. `--armor-kit`, `--water-kit`, `--shelter-item` 중 하나만 지정하세요.

```sh
cargo run --quiet --locked -- --survival --armor-kit --replay 'w;14e;13e;13]'
```

시드 42에서 `w`로 다섯 개를 모두 주운 뒤 `;14e`로 오른손에 펜싱 장갑을 끼고 `;13e`로 목제 방패를 찹니다.
[방패를 찰 때](crt-core/src/world/items/armor.rs)는 방패가 덮을 부위에 이미 걸리는 부담을 좌우로 비교합니다. 합이 더 작은 쪽을 고르고 같으면 왼쪽을 고릅니다.
여기서는 왼팔에 방패를 찹니다. `;13]`으로 오른팔로 옮기면 250점이 들어 총 **5.50초**가 지납니다. `;13[`로 되돌릴 수 있습니다. 같은 쪽을 다시 고르면 시간이 흐르지 않습니다.

| 힘 8에서 방패 위치 | 왼손 / 오른손 부담 | 중형 배터리 취급 | 여분의 가죽 장갑 내려놓기 | 강판 내려놓기 |
| --- | ---: | ---: | ---: | ---: |
| 왼팔 | 15 / 4 | 129점 | 116점 | 269점 |
| 오른팔 | 0 / 19 | 125점 | 112점 | 269점 |

한 손으로 다루는 물건은 부담이 작은 쪽의 영향을 받습니다. 강판처럼 양손으로 다루는 물건에는 양쪽 부담을 더합니다.
위 입력 끝에 `;15.`을 붙여 강판을 내려놓으면 총 **8.19초**가 걸립니다. **I**로 장비를 보고 `;`로 물건을 골라 취급 시간과 내려놓는 시간을 비교하세요.

| [장갑](../data/json/items/armor/gloves.json)과 [방패](../data/json/items/armor/shields.json) | 보호 부위 | 피복률 | 부위마다 더하는 부담 |
| --- | --- | ---: | ---: |
| 가죽 장갑 `gloves_leather` | 양손 | 95% | 10 |
| 펜싱 장갑 `gauntlet_fencing` / `gauntlet_fencing_l` | 오른손 / 왼손 | 100% | 4 |
| 목제 방패 `shield_wooden` | 한쪽 팔과 같은 쪽 손 | 90% | 15 |
| 목제 소형 방패 `shield_targe_wooden` | 한쪽 팔 | 55% | 10 |

목제 방패는 `RESTRICT_HANDS` 플래그가 있어 양손이 필요한 무기와 함께 장착할 수 없습니다.
`;16e`로 목제 대형 곤봉을 들려면 먼저 방패를 벗어야 합니다. 곤봉을 먼저 든 경우에는 곤봉을 넣거나 내려놓으세요.
손에 든 용기에 물을 더 담아 양손이 필요하게 되는 경우에도 방패를 먼저 벗어야 합니다. 목제 소형 방패는 두 손을 모두 쓸 수 있습니다.
방패 두 종류 모두 착용한 쪽 팔의 피해를 최대 3 줄입니다. 손은 현재 일곱 피격 부위에 들어가지 않습니다. 방어구 손상은 `--combat`에서 처리합니다. 새 캠페인의 [방패 방어](#진압-방패로-공격-막기)는 별도 판정을 거칩니다.

### 아이템과 소지품

[월드](crt-core/src/world/items.rs)는 물건마다 배치 순서대로 번호를 붙입니다. 같은 칸에 같은 종류의 장비가 여럿 있으면 수량을 합쳐 보여 주고 번호는 유지합니다.
기본 설정에서는 칸에 들어서면 그곳에서 꺼낼 수 있는 물건을 모두 줍습니다. 이때 추가 시간이 들지 않고 무게와 수납공간도 검사하지 않습니다. 생존 모드에서는 과적에 따른 지구력 소모와 속도 변화가 적용됩니다.
같은 종류의 장비를 여러 개 가졌을 때 종류별 단축키를 누르면 번호가 가장 작은 물건을 장착합니다.
이미 장착한 뒤 더 작은 번호의 물건을 주워도 장착한 물건은 바뀌지 않습니다. 소모한 물건의 번호는 다시 쓰지 않습니다.
여러 종류를 주우면 화면 아래에 종류별 획득 수량이 표시됩니다.
**I**를 눌러 [소지품 화면](crt/src/view/inventory.rs)을 열면 시간이 멈춥니다. **I**나 **Esc**로 닫습니다.

| 표시 | BN 정의 | CRT에서 하는 일 |
| --- | --- | --- |
| `*` 중형 배터리 | [`medium_battery_cell`](../data/json/items/battery.json), 용량 500 | 모든 임무에서 1번 배터리를 주워 제한 시간 안에 중계기에 도착하면 송신합니다. 잔량이 0/500이어도 됩니다. |
| `!` 붕대 | [`bandages`](../data/json/items/comestibles/med.json), 한 묶음 3개 | 생존 모드에서 대피소 한 곳과 오두막 세 곳에 한 묶음씩 놓입니다. 지도에서 보이는 붕대는 경로 안내를 켜도 표시됩니다. |
| `/` 야구 방망이 | [`bat`](../data/json/items/melee/bludgeons.json), `bashing` 26 | 출발 지점 서쪽 한 칸에 있습니다. **E**로 들거나 넣습니다. |
| `/` 볼트 방망이 | [`bat_metal_bolted`](../data/json/items/melee/bludgeons.json), `bashing` 33 | 생존 모드에서 출발 지점 북쪽 한 칸에 두 개가 있습니다. `=`로 하나를 들거나 넣습니다. |
| `)` 곤봉 | [`cudgel`](../data/json/items/melee/bludgeons.json), `bashing` 8 | 출발 지점 서쪽 두 칸에 있습니다. **T**로 들거나 넣습니다. |
| `}` 목제 도리깨 | [`2h_flail_wood`](../data/json/items/melee/bludgeons.json), `bashing` 30 | 출발 지점 서쪽 세 칸에 있습니다. **Z**로 들거나 넣습니다. |
| `[` 가죽 재킷 | [`jacket_leather`](../data/json/items/armor/coats.json), `material_thickness` 3 | 출발 지점 동쪽 한 칸에 있습니다. **V**로 입거나 벗습니다. |
| `]` 케블라 조끼 | [`kevlar`](../data/json/items/armor/ballistic_armor.json), `material_thickness` 6 | 출발 지점 동쪽 두 칸에 있습니다. **X**로 입거나 벗습니다. |

#### 물건을 골라 줍고 내려놓기

`--manual-pickup`으로 시작하면 물건 위를 지나도 줍지 않습니다. 고정 임무와 평화 모드에서도 사용할 수 있습니다.
자동 습득을 켜 둔 상태에서도 아래 두 목록을 열어 특정 물건을 고를 수 있습니다.

| 입력 | 동작 |
| --- | --- |
| `,` | 발밑과 인접한 여덟 칸에서 꺼낼 수 있는 물건을 봅니다. |
| `;` | 장착한 장비를 포함해 가진 물건을 번호별로 봅니다. |
| **W**·**S**, 위·아래 화살표, 숫자 | 위아래로 고르거나 물건 번호를 직접 입력합니다. |
| **T** | 번호·이름·무게·부피 순으로 정렬 기준을 바꿉니다. 무겁거나 부피가 큰 물건을 먼저 보여 줍니다. |
| `/bat.` | BN 종류 ID, 영문 이름이나 새긴 이름에 `bat`가 들어간 물건을 찾습니다. 용기 속 액체도 검색합니다. `.`으로 검색어 입력을 마칩니다. |
| **Enter** 또는 `.` | 주변 목록에서는 줍고, 소지 목록에서는 발밑에 내려놓습니다. |
| 액체가 든 용기에서 **F** | 주변과 소지품에서 받을 용기를 고릅니다. **Enter** 또는 `.`으로 1회분을 따릅니다. |
| 소지 목록에서 **C** / **U** | 생존 모드에서 선택한 배터리를 충전하거나 시험 방전합니다. 숫자로 양을 정하고 **Enter** 또는 `.`으로 확인합니다. |
| 소지 목록에서 **E** | 생존 모드에서 선택한 번호의 장비를 장착하거나 해제합니다. |
| 소지 목록에서 `[` / `]` | 착용 중인 방패를 골라 왼팔 / 오른팔로 옮깁니다. |
| 소지 목록에서 `*` 다음 숫자, `+`·`-` | 내려놓을 붕대의 사용 횟수를 지정하거나 조절합니다. |
| 소지 목록에서 **D** 다음 방향 | 해당 방향의 인접한 칸에 내려놓습니다. |
| **Esc** 또는 목록을 연 키 | 취소합니다. |

[목록](crt/src/controls/items.rs)을 열고 고르거나 취소하는 동안에는 시간이 흐르지 않습니다. 아래 세 명령은 각각 시드 42에서 새로 시작합니다.

```sh
cargo run --quiet --locked -- --survival --manual-pickup --replay ',13.'
cargo run --quiet --locked -- --survival --manual-pickup --replay ',2. ,5. ,10. ;10*1. ,14.'
cargo run --quiet --locked -- --survival --manual-pickup --demo
```

첫 명령은 서 있는 자리에서 북쪽의 13번 볼트 방망이를 바로 손에 듭니다. 12번은 바닥에 남습니다.
두 번째는 2번 야구 방망이와 5번 재킷을 갖춘 뒤 남쪽의 10번 붕대를 줍습니다.
`;10*1.`으로 1회분을 내려놓으면 소지한 2회분은 10번을 유지하고, 발밑에 놓은 1회분은 14번이 됩니다.
`,14.`로 다시 주워도 두 묶음의 번호는 유지됩니다. 여기까지 5.01초가 걸립니다. 이어서 `sssssssf`로 첫 좀비를 처치하고 한 번 치료하면 15.07초에 체력 100과 붕대 2회분이 남습니다.
묶음 전체를 내려놓으면 번호는 바뀌지 않습니다. 배터리를 내려놓으면 그 칸이 다시 임무 목표가 됩니다.

- [주변 물건 찾기](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/pickup.cpp)와 [내려놓을 수 있는 칸](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/map/map.cpp)은 보행 가능 여부와 별개입니다.
  선반(`f_rack`)과 사물함(`f_locker`)은 올라설 수 없어도 옆에서 물건을 꺼내거나 놓을 수 있습니다.
  디지털 파일과 일부 이식형 무기는 [`NO_DROP`](../docs/en/mod/json/json_flags.md) 플래그가 있어 바닥에 따로 내려놓을 수 없습니다.
  수동 생존 모드에서는 이런 물건이 수납공간을 영구히 차지하지 않도록 낱개 습득도 막습니다. 목록에 ‘용기 필요’라고 표시되며 시도해도 시간이 흐르지 않습니다.
  지형이나 가구에 `SEALED`가 있으면 잠긴 금고(`f_safe_l`)처럼 둘 다 막힙니다. `NOITEM`만 있으면 꺼낼 수 있지만 놓을 수 없습니다.
  잠기지 않은 금고(`f_safe_c`)는 닫혀 있을 때 옆에서 **O**와 방향키로 먼저 엽니다. 금고 쪽으로 걸어가면 자동으로 열리지 않습니다.
- 수동 습득은 선택한 물건이나 묶음 하나에 100점이 듭니다. [내려놓을 때](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/activity_item_handling.cpp) 손에 든 무기는 0점, 입은 방어구는 250점이 듭니다.
  [수납한 물건](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/character.cpp)은 `100 + min(200, floor(내려놓을 부피(ml) / 20)) + 손 부담`점이며 상한은 400점입니다.
  한 손이면 좌우 손 부담 중 작은 값, 양손이면 합계를 씁니다. 손 부담이 없을 때 붕대 1회분은 101점, 2회분은 102점, 중형 배터리는 125점입니다.
  허용되지 않는 위치나 운반 한도 때문에 실패한 행동은 시간을 쓰지 않습니다.

#### 무게와 수납 한도

`--survival --manual-pickup`에서는 물건을 주울 때마다 [무게와 수납 한도](crt-core/src/world/carry.rs)를 적용합니다. 시작할 때 수납공간은 0ml입니다.
공간이 부족해도 해당 장비 칸이 비어 있으면 무기를 바로 들거나 방어구를 바로 입을 수 있습니다.
장착한 장비의 무게는 한 번만 더하고 부피는 수납량에서 뺍니다.
가죽 재킷을 입고 볼트 방망이를 든 채 중형 배터리 하나를 넣으면 총무게는 3,050g이고 1,000ml 중 500ml를 씁니다.
1,750ml인 방망이 하나를 더 넣거나, 배터리를 넣어 둔 채 재킷을 벗을 수 없습니다.

[붕대](../data/json/items/comestibles/med.json)는 1회분이 70g이고 9회분이 250ml입니다. 부피는 묶음마다 `ceil(250 × 횟수 / 9)`ml로 계산합니다.
3회분은 210g·84ml, 2회분은 140g·56ml, 1회분은 70g·28ml입니다. 3회분 두 묶음은 168ml, 6회분 한 묶음은 167ml입니다.

[안전 한도](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/character.cpp)는 `(13 + 힘 × 4)`kg입니다. 힘 8에서는 45kg이고 `--dangerous-pickups`를 함께 쓰면 4배인 180kg까지 허용합니다.
수납공간은 그대로입니다. 아래 예에서는 54kg 모루를 든 뒤 동쪽으로 한 칸 걷습니다. 2.06초가 지나고 속도는 95, 지구력은 9,985입니다.

```sh
cargo run --quiet --locked -- --survival --manual-pickup --dangerous-pickups --shelter-item anvil --replay ',12.d'
```

- 과적이면 기본 지구력 소모율에 `floor(초과 무게 × 100 / 안전 한도)`를 더합니다. 지구력이 가득 찬 상태에서 45.45kg을 들고 평지 한 칸을 걸으면 16, 달리면 112를 씁니다.
- [속도](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/character_turn.cpp)는 100에서 `floor(초과 무게 × 25 / 안전 한도)`를 빼고 최소 25로 제한합니다. 46.8kg에서 99, 67.5kg에서 88입니다.
  CRT는 행동을 시작할 때의 속도를 기준으로 `ceil(행동 비용 × 100 / 속도)`만큼 경과 점수를 더해 BN의 턴별 행동 점수 지급을 근사합니다.
  속도 88에서 100점짜리 한 걸음은 1.14초가 걸립니다. 이동 지구력은 속도 보정 전 비용으로 계산합니다.

#### 배터리 충전과 방전

생존 모드에서 `;`로 소지 목록을 열고 배터리를 고릅니다. **C**로 충전하고 **U**로 시험 방전합니다.
대피소 출발 지점과 인접한 여덟 칸에서 충전할 수 있습니다. 시험 방전은 어디서나 가능합니다.
양을 비우면 가능한 최대량을 씁니다. 숫자를 입력하면 남은 용량이나 잔량에 맞춰 실제로 바뀔 양과 예상 잔량을 보여 줍니다.
**Enter** 또는 `.`으로 확인합니다. 0은 입력을 고쳐야 하고, **Esc**나 `;`로 취소할 수 있습니다.

```sh
cargo run --quiet --locked -- --survival --manual-pickup --shelter-item light_battery_cell --replay ',5.,12.,13.;12c.;12u40.'
cargo run --quiet --locked -- --survival --shelter-item light_disposable_cell --replay 'w;12u.;12c.'
```

첫 리플레이에서 재킷을 입고 소형 배터리 두 개를 주운 뒤 12번만 완충하고 40을 씁니다. **5.00초**에 12번은 60/100, 13번은 0/100입니다.
충전량이 달라져도 총무게는 1,750g, 수납 부피는 200ml입니다. 내려놓고 다시 주워도 각 번호의 잔량은 유지됩니다.
두 번째는 북쪽으로 한 칸 걸어 일회용 배터리 두 개를 줍습니다. 12번을 모두 쓰고 재충전을 시도하면 **2.00초**에 12번은 0/300, 13번은 300/300입니다.
다 쓴 배터리도 소지품에 남습니다. **I**로 잔량을 보고 한 줄에 다 들어가지 않으면 `;`로 개별 번호를 확인합니다. 임무가 끝나면 잔량만 볼 수 있습니다.

[충전과 시험 방전](crt-core/src/world/items/batteries.rs)은 성공할 때마다 100점이 들고 과적하면 시간이 더 걸립니다. 실패하거나 취소하면 시간이 흐르지 않습니다.
대피소 충전기와 이 행동 비용은 CRT의 간소화된 규칙입니다. 캠페인의 거점 전력망은 별도로 관리합니다. 원자력 배터리의 자동 충전과 일반 전자기기 사용은 제한됩니다.
대피소에서 얻은 다른 배터리로 창고의 임무용 배터리를 대체할 수 없습니다.

#### 물 옮겨 담기

`--survival --water-kit`으로 시작하면 북쪽 한 칸에 볼트 방망이 두 개 대신 물 500ml가 든 플라스틱 병(12번)과 빈 수액 주머니(13번)가 놓입니다.
`--shelter-item`이나 `--armor-kit`과 함께 쓸 수 없습니다. 주변 목록(`,`)이나 소지 목록(`;`)에서 출발 용기를 고르고 **F**를 누른 뒤 받을 용기 번호와 `.`을 입력합니다.
두 목록 밖에서는 **F**로 붕대를 사용합니다.

```sh
cargo run --locked -- --survival --manual-pickup --water-kit
cargo run --quiet --locked -- --survival --manual-pickup --water-kit --replay ',12f13. ,12f13. ,5. ,13. ;13. ,13.'
cargo run --quiet --locked -- --survival --manual-pickup --water-kit --replay ',5.,12.,13.;12f13.;12f13.'
```

첫 번째 리플레이에서 `,12f13.`으로 깨끗한 물(`water_clean`) 250ml를 옮기면 병에 남은 물은 14번을 유지하고 새로 나눈 물은 15번이 됩니다.
한 번 더 따르면 나머지 물도 15번에 합쳐집니다. 마지막 1회분을 빈 용기로 옮기면 원래 번호를 유지합니다.
이어서 재킷(5번)을 입고 수액 주머니를 주웠다가 내려놓고 다시 줍습니다. **6.27초**에 물 500ml가 남고 총무게는 1,960g, 수납 부피는 550ml입니다.

| 물의 양 | 플라스틱 병의 무게·외부 부피 | 수액 주머니의 무게·외부 부피 |
| ---: | ---: | ---: |
| 0ml | 13g · 500ml | 10g · 50ml |
| 250ml | 263g · 500ml | 260g · 300ml |
| 500ml | 513g · 500ml | 510g · 550ml |

두 번째 리플레이에서는 먼저 재킷을 입고 두 용기를 모두 넣습니다. 한 번 따르면 수납 부피가 550ml에서 800ml로 늘어납니다.
한 번 더 따르려면 1,050ml가 필요해 재킷의 1,000ml 한도를 넘습니다. 이때 시간은 4.00초, 총무게는 1,973g으로 유지됩니다.
`;12.`으로 병을 내려놓은 뒤 `,12f13.`으로 남은 물을 옮길 수 있습니다. 이 수납 한도는 수동 습득을 쓰는 생존 모드에서 적용합니다.

[CRT의 액체 이동](crt-core/src/world/items/liquids.rs)은 한 번에 1회분을 옮깁니다. 성공하면 100점이 들고 실패하면 시간과 내용물이 그대로입니다.
[BN의 일반 용기 간 이동](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/handle_liquid.cpp)은 한 번에 들어가는 양을 따르고 100점을 씁니다. 바닥의 빈 수액 주머니에 500ml를 옮기는 데 BN은 한 번, CRT는 두 번이 필요합니다.
CRT는 방수·밀폐되는 용기 하나에 한 종류의 액체만 담습니다. 캠페인에서 물을 마실 수 있습니다. 서로 다른 액체를 섞거나 열린 양동이에 담을 수는 없습니다.

#### 대피소에 다른 아이템 놓기

`--list-items`로 생성 가능한 ID를 찾고 `--item-info ID`로 상속을 마친 속성을 조회합니다. 두 명령은 아이템 정의만 있는 데이터 폴더에서도 작동합니다.
`--shelter-item ID`는 새 생존 임무에서 북쪽 한 칸에 놓을 두 물건의 종류를 정합니다. 창고에서 가져와야 하는 배터리와 상속 전용 정의는 지정할 수 없습니다.
기본값은 볼트 방망이입니다. 간이 데이터에 기본 아이템이 없으면 이 배치를 생략합니다. 직접 지정한 ID가 없으면 오류가 납니다.

```sh
cargo run --quiet --locked -- --list-items
cargo run --quiet --locked -- --item-info bat_metal_bolted
cargo run --quiet --locked -- --survival --replay "w="
cargo run --quiet --locked -- --survival --shelter-item bullwhip_razor --replay "w=s ssss /s /s"
```

시드 42에서 `w=`를 입력하면 `[101, 76]`으로 이동해 12번과 13번 방망이를 줍고 12번을 듭니다. 총 2초가 걸립니다.
두 물건 모두 소지품에 남고 `equipped`가 `true`인 물건은 12번뿐입니다. 마지막 명령은 채찍 두 개를 줍고 하나로 문 안에서 두 번 공격합니다. 8.76초에 체력 100으로 첫 좀비를 처치합니다.

기존 장비와 붕대는 원래 키를 씁니다. `weapon`이 있는 추가 무기는 `=`로 장착하고 사거리가 길면 `/`와 방향키로 공격합니다.
자동 습득에서는 모든 추가 아이템을 소지할 수 있습니다. 기본 전투에서 착용 가능한 방어구는 재킷과 조끼, 장갑 세 종류, 방패 두 종류입니다. 새 캠페인에서는 추가 방패와 팔 보호대를 착용할 수 있고 제작과 일부 물품의 사용 효과를 지원합니다. 고체나 다른 용기를 일반 용기에 넣는 기능은 지원하지 않습니다.

#### 오두막 전리품과 장비

**M**으로 지역 지도를 열면 보급품이 남아 있는 오두막 한 곳에 `&`가 보입니다.
출발 지점에서 보급품까지 가로 거리와 세로 거리의 합이 가장 작은 오두막입니다. 거리가 같으면 위쪽부터, 같은 줄에서는 왼쪽부터 고릅니다.
이곳에는 붕대와 함께 [장비 다섯 종류](crt/data/cabin_loot.json) 중 하나가 놓입니다. 각 장비가 나올 확률은 20%입니다.
이미 장착한 물건과 같은 장비를 주워도 공격력이나 방어력이 늘어나지 않습니다.

아래 입력으로 시드 42의 C4 오두막 `[53, 78]`에 들러 볼 수 있습니다. 검색어 밖의 공백은 무시합니다.

```sh
cargo run --quiet --locked -- --survival --replay "aeddva 222221 44444 1 444444444444 444444444444 444444444444 7 44444 7 888"
```

65.70초에 붕대 세 개와 방망이 한 개를 함께 줍습니다. 대피소에서 챙긴 것까지 합해 붕대 6개, 방망이 2개, 재킷 1개입니다.
체력은 90이고 장착한 방망이와 재킷의 효과는 공격력 66, 방어력 3으로 유지됩니다.

생존 모드에서는 이동 화면과 소지품 화면에서 **E**, **T**, **Z**, `=`, **V**, **X**, **F**를 쓸 수 있습니다.
자동 습득으로 주운 장비는 소지품에 들어갑니다. 무기 한 개, 재킷이나 조끼 한 벌, 장갑 한 벌, 방패 한 개를 장착할 수 있습니다. 왼손과 오른손 펜싱 장갑도 같은 장갑 칸을 씁니다.
예를 들어 `aaa ddddd aa`로 동서쪽 장비 다섯 개를 모으고 `ev`로 방망이와 재킷을 장착합니다.
이때 **I**를 누르면 공격력과 공격 시간, 사거리, 방어력과 피복률을 비교할 수 있습니다. **T**를 누르면 곤봉으로 교체하고 이동 화면으로 돌아옵니다.
**T**를 다시 누르면 곤봉을 가방에 넣고 맨손으로 돌아갑니다.

장착·교체·해제에는 각각 100점이 들고 그동안 적도 행동합니다. 장착한 장비도 소지 수량에 포함됩니다.
없는 장비를 선택하면 시간이 흐르지 않고 현재 장비를 유지합니다.
새 방어구의 보호 부위와 피복률, 방어력은 교체 직후의 반격부터 적용됩니다.

공통 체력 규칙에서는 **F**로 붕대 한 개를 사용합니다.
CRT는 `bandages_power` 4에 5를 곱해 최대 20 HP를 먼저 회복한 뒤 `move_cost` 300점에 해당하는 시간 동안 좀비의 행동을 처리합니다. 기본 속도에서는 3초입니다.
회복량은 잃은 체력까지만 적용합니다. 체력이 가득 찼거나 붕대가 없으면 아이템과 시간을 쓰지 않습니다.
`--injuries`에서는 [다친 부위를 선택한 뒤](#부위별-체력과-치료) 치료합니다.

## 웨이브 2의 새 규칙

이 문서에서 웨이브 2라고 적은 규칙은 v0.209.0부터 새로 시작하거나 가져온 게임에만 적용됩니다. BN과 다르게 둔 점은 [이식 계획](../todo.md#의도적으로-다르게-두는-규칙)에 있습니다.

- [물품 사용](crt-core/src/world/items/uses.rs): BN `transform` 가운데 전원을 쓰지 않는 전환을 처리합니다. 물품 번호, 손상과 개별 상태가 남습니다. 새 종류가 그 상태를 가질 수 없으면 거부합니다.
- [제작 판정](crt-core/src/world/items/crafting/outcome.rs)과 [속도](crt-core/src/world/items/crafting/speed.rs): 실수하면 진행량이나 재료를 잃습니다. 제작 재료의 [개별 상태](crt-core/src/world/items/crafting/own_state.rs)는 포기할 때 물건과 함께 돌아옵니다. 데이터 드라이브에 든 BN의 의뢰 파일과 분석 파일은 돌아오지 않습니다.
- [연쇄 붕괴](crt-core/src/world/settlement/smash.rs): 받침을 잃은 지붕과 위층 바닥이 무너집니다. 아직 가 보지 않은 층의 변화는 [`overhead`](crt-core/src/world/settlement/overhead.rs)에 기록합니다. 버티고 있는 칸은 비워진 뒤에 뚫립니다.
- [시간제 효과](crt-core/src/world/ailments.rs): 얻은 효과의 부위, 강도와 남은 시간을 저장합니다. 진통 수치 10마다 속도가 1 줄어듭니다.
- [사기 장부](crt-core/src/character/training/ledger.rs): 원인마다 값과 나이를 기록합니다. 캐릭터 화면에 원인과 점수가 나옵니다. BN의 영구 항목은 저장된 값을 유지합니다.
- [지도 물품](crt-core/src/mapgen/item_state.rs): 손상, 포장, 내용물과 충전량을 데이터에서 정합니다. 모드의 [`ITEM_SPAWNRATE`와 `SPAWN_RATE_*`](crt-core/src/mapgen/spawn_rates.rs)를 따르지만 연료와 유물의 출현율은 아직 쓰지 않습니다.
- [가져온 시체](crt-core/src/world/lifecycle/imported.rs): 부활 시각을 가져올 때 한 번 정합니다. 짓이기거나 해체한 시체와 너무 탄 시체는 일어나지 않습니다. 생존자가 지닌 시체는 물건으로만 남고 종류와 무게를 잃습니다.
- [점화된 폭발물](crt-core/src/world/ranged/imported.rs): 지니고 있으면 생존자의 위치에서 터집니다. 신관이 타는 동안에는 지도와 층을 떠날 수 없습니다.
- [전투 보고](crt-core/src/world/combat/targets.rs): 주민의 타격과 주민이 맞은 타격도 기록합니다.
- [구역](crt-core/src/world/loot_zones.rs): BN의 구역 69종과 `.zones.json`을 읽습니다. 차량에 붙은 구역은 가져오지 않습니다.

다음은 웨이브 2에서 준비만 됐던 기반이며, **v0.210.0(웨이브 3 및 Stage 1–4)**에서 모두 플레이 화면·규칙에 연결되었습니다.

- [예약된 사건](crt-core/src/world/timed_events.rs), [대화 화면](crt/src/view/community/topics.rs), [mapgen의 기록](crt-core/src/mapgen/annotations.rs), [지형·가구 변수](crt-core/src/world/bn_save/nearby/extras.rs), 차량 [장치 목록](crt/src/controls/vehicles.rs)이 모두 활성화되었습니다.

## v0.210.0 전체 이식 완료, 최적화, 웹 클라이언트와 다국어 번역

계획된 **325/325개 묶음(100%)**을 모두 이식하고, 성능 최적화·초장기 플레이 안정화·순수 Rust 웹 클라이언트·다국어 번역을 완료했습니다.

- **Stage 1 완전 이식 (잔여 12개 보류 묶음 + 11개 갭 클로저)**: 비활성 층·구역 몬스터 계산(`C19:floors`), 유물 발동·마법 부여(`I14:active`, `X03:enchant`), 소유권·절도 목격(`I22`), BN 튜토리얼(`X04:tutorial`), 절차적 다층 배치(`W09:levels`), 열린 공간 층간 시야(`W10:view`), 단말기 명령·Amigara(`W13:actions`, `W21:amigara`), 무작위 주민(`N11`), 지역 밖 동료·의뢰(`N06`), 동료 직접 조종(`N09:control`), 미저장 구역 생성(`B13:generate`), 구버전 저장(`B16:versions`)과 Train 7·8 보완 항목을 모두 완료했습니다.
- **SoA 연산 커널 ([`crates/crt-kernel`](crt-kernel/src/lib.rs))**: 시선(`los_ray`), 시야(`fov_bresenham_box`, `fov_shadowcast60`), 냄새·소리 확산(`spread_scent_box32`, `spread_signal`), 경로 격자(`dijkstra_grid`), JSON 스캔(`scan_json_plain`, `skip_json_ws`)을 의존성 0 크레이트로 분리했습니다. 기본 빌드는 `#![forbid(unsafe_code)]` 스칼라 구현이며, `--features asm-kernels`로 런타임 CPUID 분기 x86_64 AVX2/BMI2 커널을 활성화합니다(`CRT_KERNEL_BACKEND=scalar`로 강제 전환 가능, 스칼라와 비트 단위 동일).
- **결정적 병렬 실행 ([`crates/crt-core/src/parallel.rs`](crt-core/src/parallel.rs))**: `SessionPool`과 인덱스 기반 병렬 매핑(`par_map_indexed`, `par_try_map_indexed`, `par_for_chunks_mut`)을 도입해 로딩, 지도 생성, 정지 구역 갱신, 뷰·AI 읽기 단계를 병렬화했습니다. `CRT_THREADS=N`(`1..=64`; 실행 기본 상한 배치 `DEFAULT_BATCH_CAP = 16`, 턴 `DEFAULT_TURN_CAP = 8`, 테스트 기본 `1`)으로 제어하며 모든 스레드 수에서 비트 단위 동일성을 보장합니다.
- **Wave O1/O2 · Stage 3.5B · Stage 3.6 최적화 및 안정화**: 지도·정지 구역의 CoW `Arc` 공유, 조밀 점유 격자(`occupancy`), `BTreeMap` 지상 물품 색인, 차량·작업 구역 캐시, 정지 식품 온도 캐시 및 1–2년 초장기 소크 테스트, 에포크 검증 투기적 읽기-단계 AI, 비동기 자동 저장([`checkpoint/slot.rs`](crt/src/checkpoint/slot.rs)), WS 증분 델타 인코딩([`web/delta.rs`](crt/src/web/delta.rs)), 추위/패혈증/낚싯대/소지품 신선도 태그 등 초장기 플레이 UX 수정을 반영했습니다.
- **다국어 번역 적용 (`ui-translation-apply` / `U03:apply`, 325번째 묶음)**: [`translate.rs`](crt/src/translate.rs), [`view/names.rs`](crt/src/view/names.rs), [`view/effects.rs`](crt/src/view/effects.rs)에서 로컬 `lang/` 및 모드 `lang/` `.po`/`.mo` 파일을 오프라인으로 읽어 13개 언어 전체에 물품·몬스터·특성·생체 장치·주문·효과(전체 명명 효과 + `mutating` 1~3·`smoke` `msgctxt="inhaled"`)·함정·지형/가구·차량·세력·대사를 적용합니다. `u_male`/`u_female` 성별 대화 조건을 지원하고 한국어 HUD `Vitals`를 `생명력`으로 바로잡았으며, `unicode_width` 기반 `fit_name`/`fit_tail`/`wrap_dialogue`로 56×21·80×24 CJK 정렬을 보장합니다. 모든 추가 `crt-core` 메타데이터는 `#[serde(skip)]`이며 언어 전환 시 저장·리플레이가 바이트 단위로 동일합니다.

## 저장과 재개

플레이 중 **P**를 누르면 시간을 쓰지 않고 저장합니다. 소지품과 지역 지도 화면, `/`를 누르고 방향을 고르는 중에도 저장할 수 있습니다.
물건 목록에서 저장하면 정렬 기준과 필터, 선택한 번호와 수량, 물을 받을 용기나 배터리 충전·방전량을 입력하던 상태도 복원합니다. 검색어를 입력하는 동안 **P**는 검색 문자로 처리되므로 `.`으로 입력을 마친 뒤 저장하세요.
**P**는 `--save 경로`, `--load 경로`, 현재 폴더의 `crt-save.json` 순서로 저장할 파일을 정합니다.
**R**은 불러온 시점과 관계없이 임무 시작 시점의 지형, 소지품, 장비, 적, 체력, 생존자의 능력치와 시작 지구력, 전투 난수 상태를 복원하고 걷기로 시작합니다.
플레이 중에는 먼저 확인을 묻습니다. `--replay`와 저장된 행동 기록의 `r`은 이전처럼 묻지 않고 다시 시작합니다.
`--autosave 경로`로 자동 저장용 파일을 따로 지정할 수 있습니다. 터미널에서는 다른 지도로 이동했을 때와
불러온 시점이나 마지막 자동 저장부터 게임 속 시간이 60초 이상 지난 첫 행동 후에 저장합니다. 정상 종료하거나 리플레이를 마쳐도 저장합니다.

```sh
cargo run --quiet --locked -- --survival --sector cave --replay '>' --autosave trip.json
cargo run --quiet --locked -- --load trip.json --replay '<' --autosave trip.json
cargo run --quiet --locked -- --load trip.json.bak --replay ''
```

첫 명령으로 동굴에서 저장하고 두 번째 명령으로 계곡에 돌아와 같은 파일에 저장합니다. 세 번째 명령은 동굴에 있던 시점의 백업을 엽니다.
상태가 바뀌었을 때만 직전의 정상 파일을 `.bak`에 보관합니다. 원본이 사라지거나 손상되면 경고를 표시하고 백업으로 재개합니다.
손상된 원본은 보존하므로 복구한 임무는 다른 경로에 저장하세요. 지원하지 않는 버전이나 BN 규칙 변경은 백업으로 우회하지 않습니다.

v0.210.0은 저장 당시의 BN 데이터로 v0.13.0부터 v0.209.0까지의 파일을 불러옵니다. 이전 버전의 선택 규칙을 유지합니다.
v0.207.0부터 시작한 캠페인과 새로 가져온 BN 월드는 규칙을 [웨이브 번호](crt-core/src/world/rules.rs) 하나로 기록합니다. 번호는 바뀌지 않으므로 나중에 추가된 규칙은 진행 중인 게임에 적용되지 않습니다. v0.206.0 이하에서 시작한 게임에는 번호가 없고, 다시 저장해도 생기지 않습니다. 가져온 데이터, 캠페인과 월드의 번호가 서로 다르거나 이 버전이 모르는 번호이면 불러오기를 거부합니다. v0.207.0의 웨이브 0에는 새 게임 규칙이 없습니다. 이 문서에서 웨이브 1이라고 적은 규칙은 v0.208.0부터, 웨이브 2라고 적은 규칙은 v0.209.0부터, 웨이브 3 이후의 규칙은 v0.210.0부터 새로 시작하거나 가져온 게임에만 적용됩니다.
v0.13.3 이후 임무는 저장한 무기 마모 설정을 유지합니다. 이전에 수납공간이 부족해 장갑이나 방패를 줍지 못한 경우, 재개하거나 다시 저장해도 시간과 장비는 그대로입니다.
직접 다시 주울 때부터 빈 장비 칸과 양손 무기 제한을 확인합니다.
v0.13.0부터 v0.13.2까지의 임무는 마모를 끄고 `REDUCED_BASHING` 무기에도 예전 타격치를 그대로 적용합니다. 다시 저장할 때 이 규칙을 `legacy`로 기록하며 리플레이에는 마모 설정이 `off`로 나옵니다.
새 임무에서 `--weapon-wear off`를 지정하면 마모만 끄고 `REDUCED_BASHING`의 타격 감소는 적용합니다.
v0.13.0과 v0.13.1은 배터리별 잔량을 기록하지 않아 처음 불러올 때 BN 정의의 초기 잔량을 적용합니다.
v0.12 이하의 저장 파일은 불러오거나 덮어쓰지 않습니다. 해당 버전의 `crt-save.json`이 있다면 `--save crt-v013.json`으로 새 임무를 저장하세요.

```sh
cargo run --quiet --locked -- --survival --replay "aeddva ssssss" --save demo-v013.json
cargo run --quiet --locked -- --load demo-v013.json --replay sif
cargo run --quiet --locked -- --survival --replay "aeddva sssssssif"
```

첫 명령은 시드 42에서 장비를 갖추고 첫 좀비를 한 번 공격한 12.03초에 저장합니다. 이때 생존자의 체력은 94, 좀비의 체력은 14입니다.
두 번째는 저장 파일을 불러와 좀비를 처치하고 소지품을 열어 치료합니다. 세 번째는 처음부터 같은 행동을 수행합니다.
두 결과 모두 체력 100, 방망이와 재킷 각 1개 장착, 붕대 2개, 지구력 9,740, 경과 시간 1,606점으로 일치합니다.

- `--save`를 지정하면 정상 종료 후 자동 저장합니다. 대화형 터미널이 없으면 화면에 표시한 상태를 저장하고,
  `--replay`와 함께 쓰면 지정한 키를 모두 재생한 뒤 저장합니다. 리플레이에서는 **P**로 저장할 수 없습니다.
- `--load`, `--save`, `--autosave`는 일반 플레이나 `--replay`에서만 사용합니다. `--load`는 시드, 모드와 생존자 설정을 복원하므로
  `--seed`, `--survival`, `--campaign`, `--encounter`, `--sector`, `--ranged`, `--ranged-kit`, `--combat`, `--injuries`, `--wound`, `--shelter-item`, `--water-kit`, `--armor-kit`, `--weapon-wear`, `--manual-pickup`, `--dangerous-pickups`, `--strength`, `--dexterity`, `--melee`, `--stamina`와 함께 지정할 수 없습니다. `--load`만 쓰면 **P**를 누르기 전까지 원본 파일을 유지합니다.
- [CRT 저장 파일](crt/src/checkpoint.rs)은 [월드 상태](crt-core/src/world/snapshot.rs)에서 이동 방식과 현재 지구력, 다음 회복까지 남은 시간, 문, 습득 설정, 물건별 위치·남은 횟수·장착 상태, 좀비의 위치와 남은 이동 점수, 전투 난수 상태를 복구합니다.
  입력 중인 검색어와 물건 번호, 정렬 기준과 방향 선택 화면도 복원합니다. 물을 받을 용기를 고르던 중이면 출발 용기와 입력하던 대상 번호가 유지됩니다.
  체크섬으로 손상 여부를 검사하고 지도, 초기 보급품의 배치 순서·좌표·종류·수량과 상속된 무게·부피·묶음 크기·수납공간, 최소 이동 비용과 지구력 설정, 무기별 무게·양손 전용 여부·타격·공격 비용·사거리, 방어구 두께·보호 부위·피복률·부담, 부위별 피격 가중치, 좀비 능력치 등 규칙 데이터가 달라지면 불러오기를 중단합니다.
  v0.13.0 파일은 당시의 필드로 규칙을 대조합니다. v0.13.1부터 임무에 쓰인 용기와 액체의 속성, 초기 내용물의 번호와 양도 대조합니다.
  v0.13.2부터 배터리의 용량·초기 잔량·재충전 가능 여부를 대조하고 각 배터리의 현재 잔량을 복원합니다.
  v0.13.3부터 임무에 쓰인 무기의 손상 한도와 재료에서 계산한 손상 저항도 대조합니다. 물건별 손상·파괴 결과와 마모 난수 상태를 복원합니다.
  부상 규칙을 켰을 때는 시작 부상과 부위별 기본 체력, 출혈과 붕대 효과도 검사합니다. 치료 대기 상태를 복원하며 이미 끝난 임무에서 치료를 재개할 수 없습니다.
  v0.13.4부터는 임무에 쓰인 장갑과 방패의 상속된 보호 부위·피복률·두께·부담과 양손 사용 제한도 대조하고, 착용한 장비 번호와 방패 방향을 복원합니다.
  구역 탐험은 지도 ID, 시작점, 미배치 수, 몬스터의 초기 위치·상속된 속성과 처치 시 나올 물건의 ID·수량·장비 속성도 검사합니다.
  처치 전 저장했어도 추첨 결과가 달라지면 불러오기를 거부합니다. 저장 파일의 크기 한도는 `crt-save-v2`에서 32 MiB, 기존 `crt-save-v1`에서 1 MiB입니다.
  대피소 아이템은 BN 문자열 ID로 저장합니다. 다른 아이템이 추가되어 내부 색인만 바뀌면 계속할 수 있고, 상속 결과나 무기 장착 가능 여부가 달라지면 불러오기를 거부합니다.
  기존 파일은 유효한 CRT 저장 파일인 경우에만 교체합니다. BN 저장 파일은 호환되지 않습니다.
- 대화형 플레이에서는 시작 전에 `--save`와 `--autosave` 경로에 임시 파일을 쓸 수 있는지 확인합니다. 카탈로그가 읽는 BN 데이터 폴더 안에는 `.json`이나 `.jsonc` 저장 파일을 만들 수 없습니다.

[이전 저장 형식 검사](crt/tests/checkpoint/direct.rs)는 v0.17의 조준 중 저장과 v0.18에서 동굴에 총을 내려놓고 돌아온 저장을 새 형식으로 바꿉니다.
새 형식은 원래 지도에 지형·가구 변경분을 적용하고 생존자의 장비, 조준점, 신관, 적의 위치와 추적 시한, 장비 마모와 전투 난수를 복원합니다.
최근 명령은 성공한 입력의 마지막 128 KiB와 직전 실패 한 건까지만 보관합니다. 이 기록을 지워도 현재 시각과 다음 행동은 같습니다.
파일 한도 안에서 구역은 최대 4,096개, 전체 지도는 4,194,304칸까지 검사합니다.

## 월드 생성과 경로 안내

1. [지역 지도](crt-core/src/overmap/mod.rs)는 5×5 구역에 강, 다리 두 곳, 대피소, 창고, 중계탑과 오두막 세 채를 배치하고 도로를 잇습니다.
2. [구역 생성기](crt-core/src/overmap/terrain.rs)는 시드와 구역 좌표로 각 24×24 구역을 채웁니다.
   [지형과 건물 배치](crt-core/data/valley.json)는 BN 지형·가구와 팔레트를 사용합니다.
   구역 경계를 건너도 같은 120×120 지도에서 이동을 계속합니다.
3. 생존 모드에서는 건물 여섯 채의 입구 바깥과 다리 두 곳에 각각 좀비 한 마리를 배치합니다.
   [A* 경로 탐색](crt-core/src/map/route.rs)은 지형과 가구의 이동 비용, 닫힌 문을 여는 비용을 반영합니다.
   [임무 생성기](crt/src/mission.rs)는 월드 사본에서 완주를 시도합니다. 기본 생존 모드에서는 먼저 `4e66v4`로 방망이와 재킷을 장착하고 출발 지점으로 돌아옵니다.
   수동 습득에서는 출발 지점에서 바로 양옆의 방망이와 재킷을 골라 장착하고, 창고에 도착하면 배터리를 직접 줍는 입력을 포함합니다.
   좀비가 길을 막으면 처치하고 다시 이동하며 첫 구간의 문과 적, 지구력과 난수 상태를 다음 구간에 이어서 사용합니다. 완주 시간에 40%를 더하고 초 단위로 올림해 제한 시간을 정합니다.
   자동 습득 경로에서 북쪽 보급품을 주운 뒤 과적 상태로 사망하면 같은 초기 상태에서 그 칸을 우회해 다시 시도합니다.
   예를 들어 `--survival --seed 54 --shelter-item large_storage_battery`에서는 150kg짜리 축전지 두 개를 남겨 두고 246.33초에 송신합니다.
   직접 북쪽으로 걸으면 두 개를 모두 줍습니다. **G** 안내도 해당 보급품이 그 자리에 남아 있는 동안 우회합니다.
4. [대화형 입력과 리플레이](crt/src/controls.rs)는 같은 키 처리 코드를 사용합니다.
   `M`으로 지역 지도를 보거나 `G`로 경로를 확인해도 게임 시간은 흐르지 않습니다.
   [경로 안내](crt/src/view/valley.rs)는 현재 짐을 기준으로 가장 빠른 도보 경로를 고르고 적을 제외한 월드 사본에서 현재 이동 방식으로 따라가 봅니다.
   도중에 물건을 주워 속도가 바뀌면 그 경로의 예상 시간을 다시 계산합니다.
   예상 시간에는 과적에 따른 속도 변화, 문 열기, 다음 회복까지의 남은 시간과 도중에 걷기로 바뀌는 시점까지 반영합니다. 일부 구간을 걸으면 `달리기→걷기`로 표시합니다.
   선반처럼 걸어갈 수 없는 칸에 배터리를 놓았다면 걸어서 도달할 수 있는 이웃 칸까지 안내합니다.
   수동 습득, 장비 교체, 전투와 치료 시간은 제외합니다. 달리기에 최적화된 경로를 따로 탐색하지 않습니다.

[SplitMix64](crt-core/src/random.rs)를 사용하며 지도 생성, 오두막 장비 추첨, 피해 주사위, 피격 부위·몸통 방어구 피복률, 방패 피복률, 무기 마모의 난수열을 분리합니다.
방어구 착용 여부와 관계없이 매번 부위와 피복률 판정에 필요한 수를 모두 뽑으므로 장비를 바꿔도 이후의 부위 추첨 순서는 유지됩니다.
같은 CRT 빌드와 데이터에서 같은 모드와 시드, 생존자 설정으로 시작하면 입력을 재현할 수 있습니다. 시드는 부호 없는 64비트 정수입니다.
`--seed random`으로 시작했다면 화면의 시드 번호를 기록하세요. BN이나 다른 CRT 버전과의 시드 호환은 보장하지 않습니다.

## 원본 지도 읽기

`--mapgen ID`는 24×24 구역의 지형과 가구를 보여 줍니다. 기본 시드는 0입니다.
`--spawns map`을 붙이면 그 위에 아이템과 몬스터가 표시됩니다. `--spawns json`은 같은 배치 정보를 JSON으로 출력합니다.
미리본 구역은 같은 시드의 [`--encounter`로 탐험](#bn-구역에서-몬스터와-싸우기)할 수 있습니다. 황혼 계곡과 황혼 중계소에서는 각 임무의 기존 배치를 사용합니다.

```sh
cargo run --locked -- --check-data
cargo run --locked -- --check-data --survival
cargo run --locked -- --list-maps
cargo run --locked -- --mapgen shipwreck_river_3 --seed 42 --spawns map
cargo run --locked -- --mapgen stadium_1_2 --seed 42 --spawns map
cargo run --locked -- --mapgen lab_escape_cells --spawns json
cargo run --locked -- --mapgen radio_tower --seed 42
cargo run --locked -- --mapgen dairy_farm_NW --seed 42
cargo run --locked -- --mapgen dairy_farm_NE --seed 42
```

[난파선](../data/json/mapgen/river_shipwreck.json) 예시에서 (12, 9)에는 `razorclaw_roe` 5개와 `mon_razorclaw` 한 마리가 함께 있어 `&`로 표시됩니다.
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
| 아이템 | 6,167종 | 18개 타입의 실제 ID를 중복 없이 셉니다. 상속용 `abstract` 91개는 제외합니다. |
| 몬스터 | 631종 | `--check-data`의 `monsters`는 상속을 해석한 뒤 전투 수치가 있는 실제 ID를 셉니다. |
| 이름 있는 아이템 그룹 | 2,828개 | 정의 2,847건을 같은 ID별로 처리합니다. 내장 빈 그룹 `EMPTY_GROUP`은 제외합니다. |
| 지원하는 `mapgen` 레코드 | 1,281개 | 각 레코드의 지형·가구와 지원하는 아이템·몬스터 배치를 시드 0으로 생성 |
| 기본 미리보기 ID | 2,261개 | 중복과 빈 구역 `null`을 뺀 24×24 구역 목록 |
| 확장 지도 | 232개 레코드, ID 240개 | 중첩·회전과 점·선·사각형으로 덧그린 지형과 가구 |

[카탈로그](crt-core/src/catalog.rs)는 현재 디렉터리와 실행 파일의 상위 경로에서 `data/json`을 찾습니다.
`--data-dir 경로`를 지정하면 해당 폴더만 읽습니다. `.json`과 `.jsonc`에서 최상위 객체 또는 배열을 읽습니다.
[BN의 JSONC 규칙](../docs/en/mod/json/json_style.md)에 따라 `.jsonc`에서만 `//`와 `/* */` 주석, 후행 쉼표를 허용합니다.
이 형식으로 정의된 [야생화한 인간](../data/json/monsters/feral_humans.jsonc) 중 하나가 `mil_barracks_roof_2`의 저격수입니다.
[BN의 지형·가구 정의](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/map/mapdata.cpp)에서 `copy-from`은 파일 순서에 관계없이 해석합니다.
[플래그 규칙](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/utils/assign.h)에 따라 `flags`는 교체하고 `extend.flags`를 추가한 뒤 `delete.flags`를 제거합니다. 가구의 `abstract` 9개는 상속에만 사용합니다.

### 몬스터 상속과 태도

[몬스터 로더](crt-core/src/catalog/monsters.rs)는 `MONSTER`와 `SPECIES`의 `copy-from`을 해석합니다.
부모가 나중에 나오면 다시 시도하고, 부모가 재정의돼도 먼저 읽은 자식의 값은 유지합니다. `relative`와 `proportional`로 수치를 조정하고
`extend`와 `delete`로 플래그와 종 목록을 수정한 뒤 종에서 물려받는 플래그를 합칩니다. 공격 비용을 생략하면 100입니다.
계곡의 기존 좀비 세 종류는 양수인 전투 수치가 필요합니다. 탐험에서는 움직이지 않거나 근접 공격 주사위가 없는 몬스터도 생성합니다.
예를 들어 `mon_dragonfly_mega`의 3d0은 근접 피해를 주지 않습니다. 체력이 없는 간이 ID는 미리보기에만 쓸 수 있습니다.

| 몬스터 | 체력 | 속도 | 야간 시야 | 근접 공격 | 공격성 | 사기 | 첫 반응 |
| --- | ---: | ---: | ---: | --- | ---: | ---: | --- |
| 죄수 좀비 `mon_zombie_prisoner` | 90 | 70 | 3 | 3d4 | 100 | 100 | 공격 |
| 강아지 `mon_dog_pup` | 8 | 98 | 4 | 1d1 | −13 | 8 | 무시 |
| 토끼 `mon_rabbit` | 8 | 160 | 1 | 0d0 | −99 | −7 | 도주 |

[`--monster-info`의 초기 태도](crt-core/src/attitude.rs)는 특성이 없는 생존자와 최대 체력의 새 몬스터를 기준으로 합니다.
`MONSTER_FACTION`의 상위 진영 관계를 상속하고 공격성·사기·체력과 행동 플래그를 적용합니다.
기준 데이터의 첫 반응은 공격 365종, 무시 198종, 도주 35종, 추적 32종, 우호 1종입니다.
탐험 중에는 체력과 생존자까지의 거리가 달라지면 태도도 달라질 수 있습니다.

[몬스터 행동](crt-core/src/world/chase.rs)은 공격 대상에게 접근해 근접 공격을 하거나, 공격 없이 따라가거나, 마지막으로 본 위협에서 멀어지는 방식입니다.
무관심·우호 상태에서는 대기합니다. 인접한 생존자는 야간 시야가 0이어도 감지합니다. 더 멀리 있는 생존자를 보려면 `SEES`와 야간 시야, 가리지 않은 시선이 필요합니다.
`AQUATIC`은 수영할 수 있는 칸에서만 생성·이동합니다. 깊은 물은 비행하거나, 전자 장치가 아니면서 수영·잠수가 가능한 몬스터만 들어갑니다.
캠페인에서는 붙잡기 등 일부 특수 공격과 시체·부활·해체를 처리합니다. 진영별 분노 변화는 제한됩니다.

### 아이템 상속과 무기 판정

[아이템 로더](crt-core/src/catalog/items.rs)는 [BN의 정의 처리](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/item_factory.cpp) 순서에 맞춰 `copy-from`의 부모를 일반 ID, 상속 전용 ID 순으로 찾습니다.
부모가 아직 없으면 나중에 다시 시도하고, 진전이 없을 때 누락과 순환을 구분해 보고합니다. 타입이 다른 경우에도 공통 속성을 상속합니다.
예를 들어 `disinrag`는 `COMESTIBLE`이면서 `GENERIC` 템플릿 `rag_abstract`에서 무게 80g과 부피 250ml를 물려받습니다.
`cable_instrument`처럼 같은 ID가 다시 등장하면 이후의 참조부터 새 정의를 사용합니다. 기존 임무용 7종은 중복 정의를 계속 오류로 처리합니다.

- 수치 필드마다 `relative`, `proportional`, 직접 지정, 상속 순서로 하나를 적용합니다. 무게와 부피는 각각 mg와 ml로 환산합니다.
  `--item-info`는 횟수 단위로 세는지(`count_by_charges`), 초기 횟수(`default_charges`), 표시된 부피에 해당하는 횟수(`stack_size`), 착용 시 수납공간(`storage_ml`)도 출력합니다.
  중형 배터리의 용량 500은 물건 수량과 무관합니다. 붕대는 내려놓을 횟수를 지정하고 액체는 1회분씩 다른 용기로 옮깁니다.
  `flags`와 `techniques`는 직접 지정하면 교체하고, 상속한 경우 `extend`로 추가한 뒤 `delete`로 뺍니다.
- [배터리 정의](crt-core/src/catalog/items.rs)는 `MAGAZINE` 중 `ammo_type`에 `battery`가 있는 24종입니다. 일반 탄창과 별도 타입인 `BATTERY`는 제외합니다.
  `--item-info light_battery_cell`은 `battery`에 용량(`capacity`), 초기 잔량(`initial`), 재충전 가능 여부(`rechargeable`)를 출력합니다.
  초기 잔량은 상속된 `count`에서 읽으며 생략하면 0입니다. `RECHARGE` 플래그가 있어야 충전할 수 있습니다.
  충전식 15종과 원자력 5종은 비어 있고 일회용 4종은 가득 차 있습니다. 잔량은 최대 100,000인 대형 축전지를 위해 `u32`로 다룹니다.
  별도 데이터의 용량은 양수여야 합니다. 임무용 `medium_battery_cell`은 기존 규칙에 따라 65,535까지 지원합니다.
- `CONTAINER`와 `container_data`에 정의된 용기는 `--item-info`의 `container`에 용량(`capacity_ml`), 외부 부피 고정 여부(`rigid`), 방수(`watertight`)와 밀폐(`seals`) 여부를 표시합니다.
  BN의 `contains`에서 용량을 읽습니다. 액체의 기본 포장재를 가리키는 BN의 문자열 `container`는 그 액체 자체에 수납공간을 만들지 않습니다.
  예를 들어 `--item-info water_clean`은 상속된 `phase`에 따라 `"liquid": true`를 출력하고, `--item-info bag_iv`는 `container` 안에 `"rigid": false`를 출력합니다.
  기준 데이터에서 용기는 126종, 액체는 360종입니다. 방수와 밀폐가 모두 가능한 용기 63종 중 12종은 담은 양에 따라 외부 부피가 늘어납니다.
- `bat_metal_bolted`는 `bat_metal`을 통해 `bat`의 부피 1,750ml를 물려받습니다. 무게는 850g으로 바꾸고 타격에 7을 더해 33, 명중 보정에서 1을 빼서 2가 됩니다.
  `--item-info`는 명중 보정과 절단 수치도 출력합니다. 현재 피해 계산에는 타격만 사용합니다.
- `--item-info`의 `weapon`은 CRT에서 휘두를 수 있는 무기의 기본 수치입니다. 지원하지 않으면 `null`입니다.
  무기에는 손상 한도(`durability.max_damage`)와 재료의 손상 저항(`durability.chip_resistance`)도 표시됩니다. 야구 방망이는 각각 4와 10입니다.
  새 무기는 `GENERIC` 중 타격치·무게·부피가 양수이고 무게와 공격 비용을 표현할 수 있는 경우에 한합니다.
  기준 데이터에서 기존 무기 3종과 추가 714종이 이 조건을 충족합니다. 자동 습득에서는 45톤짜리 잔해 `broken_uafv_xm246e1`처럼 무기 비용 한도를 넘는 물건도 소지할 수 있습니다.

[`WeaponStats`](crt-core/src/catalog/weapon.rs)는 [BN의 `item::attack_cost()`](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/item.cpp)와 같은 방식으로 무기 한 개의 기본 공격 비용을 계산합니다.
무게를 mg, 부피를 ml로 환산하면 `65 + floor(무게 / 60000) + floor(부피 × 2 / 125)`점입니다.
방망이는 1,133g·1,750ml로 111점, 곤봉은 400g·600ml로 80점, 도리깨는 1,600g·1,850ml로 120점입니다.
`REACH_ATTACK` 플래그가 있으면 사거리는 2칸이고 `REACH3`도 있으면 3칸입니다. 나머지는 1칸입니다.
`--check-data --survival`에서 무기별 기본 비용과 무게(mg), 타격 수치, 사거리, 방어구 두께와 피복률, 부담, 지구력 설정을 확인할 수 있습니다.
기존 무기 3종의 간이 정의에 무게와 부피가 모두 없으면 100점을 사용합니다. 한쪽만 있거나 값이 양수가 아니거나 계산 결과가 65,535점을 넘으면 로딩 오류입니다.

[생존자](crt-core/src/world/survivor.rs)는 [BN의 근접 공격 계산](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/melee.cpp)을 양팔을 쓸 수 있는 중간 크기 사람에게 적용합니다.
아래에서 `B`는 무기의 기본 공격 비용을 2로 나눠 소수부를 버린 값입니다. 맨손의 기본 비용은 65점이므로 `B`는 32입니다.

1. `B`에 몸통 부담과 `floor((왼손 부담 + 오른손 부담) / 2)`를 더한 뒤 지구력 비율이 25%에서 0%까지 내려감에 따라 1배에서 2배까지 선형으로 늘리고 소수부를 버립니다.
   가죽 재킷의 부담은 몸통과 양팔에 각각 15, 케블라 조끼는 몸통에만 10입니다.
2. 여기에 `floor(B × (15 - 근접 전투 기술) / 15)`를 더하고 민첩을 뺍니다.
   기본 비용이 100점을 넘고 한 손으로 들 수 있는 무기에 양손을 모두 쓸 수 있으면 결과를 0.975제곱하고 소수부를 버립니다.
   `ALWAYS_TWOHAND` 플래그가 있거나 `floor(내용물 포함 무게(mg) / 113000)`이 힘의 4배를 넘는 무기는 양손이 필수입니다.
   양손이 필수이거나 `RESTRICT_HANDS` 방패를 찼을 때는 이 보너스를 받지 못합니다. 최소 공격 비용은 25점입니다.
3. 공격 한 번의 지구력 소모량은 `floor(무게(g) / 16) + 2 × (왼팔 부담 + 오른팔 부담) + 50`에
   `max(0.667, (30 - 근접 전투 기술) / 30)`과 `0.75 + 1 / (2 + 힘 / 4)`를 곱하고 소수부를 버린 값입니다. 최소 50을 씁니다.
   인접 공격과 도리깨의 사거리 공격에 모두 적용합니다. 피복률은 피격 판정에만 쓰고 장비 부담은 입고 있는 동안 항상 적용합니다.

[부위와 방어구 데이터](crt-core/src/catalog/body.rs)는 직접 지정한 `covers`와 0~100 사이의 정수 `coverage`를 함께 읽습니다.
`arms`와 `legs`는 각각 왼쪽과 오른쪽을 모두 포함합니다. `covers`와 `coverage`를 모두 생략한 간이 재킷과 조끼는 일곱 피격 부위를 100% 덮습니다. `encumbrance`는 0~65,535의 정수이며 생략하면 0입니다.
장갑의 `hands`는 양손, `hand_l`과 `hand_r`는 각각 왼손과 오른손입니다. 방패의 `arm_either`와 `hand_either`는 착용할 때 같은 쪽으로 정합니다.
기본 능력치로 가죽 재킷과 가죽 장갑, 목제 방패를 착용하고 야구 방망이를 휘두르면 공격 비용은 134점, 지구력 소모는 210입니다.
간이 데이터에 해당 부위 정의가 전혀 없으면 위 표의 가중치를 씁니다. 하나라도 정의하면 일곱 부위가 모두 필요합니다.

중계소 임무와 계곡을 플레이할 때는 `Catalog::load_for_mission`으로 BN 팔레트의 지형과 가구를 읽고 임무에 정의된 보급품과 적을 배치합니다.
따라서 고정 임무는 지형·가구 폴더만 있어도 실행할 수 있습니다. 이 폴더에 채굴 전리품의 정의는 있지만 재료 아이템의 정의는 없습니다.
[지도 색인](crt-core/src/mapgen/library.rs)을 사용하는 미리보기, 구역 탐험과 `--check-data`에는 그룹 참조를 모두 확인할 수 있도록 전체 데이터 폴더를 지정하세요.
[BN의 `om_terrain`](../docs/en/mod/json/map/mapgen.md)은 단일 ID, 같은 지도를 공유하는 ID 목록, 구역별 ID 행렬을 허용합니다.
여러 구역에 걸친 지도는 먼저 전체를 생성하고 요청한 구역을 잘라냅니다. 위의 두 농장 구역처럼 같은 지도를 나눠 가진 구역에는
같은 시드를 사용해야 울타리 재료가 이어집니다. 한 ID에 지원되는 변형이 여러 개라면 `weight`로 하나를 선택합니다.

[지도 생성기](crt-core/src/mapgen/mod.rs)는 `rows`, `fill_ter`, `palettes`, `parameters`, `mapping`, `terrain`, `furniture`를 읽습니다.
[팔레트](crt-core/src/mapgen/palette.rs)는 중첩할 수 있으며 결합 문자를 포함해 화면 한 칸 너비의 기호를 키로 사용합니다.
팔레트 선택과 매개변수 기본값은 지도 전체에 공유되고 각 칸의 후보는 따로 추첨합니다.
배치가 끝나면 [기본 지역 설정](../data/json/regional_map_settings.json)에 따라 `t_region_groundcover` 등을
풀이나 흙으로 [치환](crt-core/src/mapgen/region.rs)합니다. 존재하지 않는 참조나 순환 치환은 로딩 오류입니다.

### 아이템과 몬스터 배치

[BN 지도 생성기](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/mapgen/mapgen.cpp)의 기호형 규칙은 이름 있는 팔레트, 지도 자체의 `mapping`과 기호별 사전에서 읽습니다.
한 기호에 객체 배열이 있으면 각 규칙을 차례로 적용합니다. 좌표형은 `x`, `y`를 지정하며 범위의 양 끝을 포함합니다.

| 기호형 | 좌표형 | `chance` 기본값 | 한 번 성공할 때의 결과 |
| --- | --- | --- | --- |
| `item` | `place_item` | 100% | 직접 지정하거나 선택한 한 종류의 아이템을 `amount`개 배치 |
| `monster` | `place_monster` | 100% | ID나 `group`에서 고른 한 종류의 몬스터를 지도 규칙의 `pack_size`만큼 배치 |
| `items` | `place_items` | 1% | `item`이 가리키는 그룹을 한 번 추첨하고 결과를 한 칸에 함께 배치 |
| `monsters` | `place_monsters` | 1 (항상) | `monster`가 가리키는 그룹에서 밀도에 따라 여러 무리를 배치 |
| — | `place_loot` | 100% | `item` 또는 `group` 중 하나를 지정해 아이템이나 그룹의 전리품을 한 칸에 배치 |

- [아이템 그룹](crt-core/src/mapgen/item_groups.rs)은 기존 형식과 `distribution`에서 가중치로 항목 하나를 선택합니다.
  `collection`은 항목마다 독립적으로 확률을 검사하므로 여러 종류가 함께 나오거나 아무것도 나오지 않을 수 있습니다.
  `prob`가 0 이하인 항목은 BN처럼 참조 검사 전에 제외합니다. `count`는 개별 아이템의 수량이나 하위 그룹을 다시 뽑는 횟수입니다.
  동일 ID의 정의를 이어 읽을 때 `purge`와 `delete`를 반영합니다. 개별 아이템의 `count`는 2,147,483,647까지 한 건으로 보존하고 하위 그룹 반복은 65,535회로 제한합니다.
  `World::place_spawn`은 미리보기의 지역 좌표와 수량을 받아 물건을 놓습니다. 몬스터 표식은 별도로 처리하고 같은 종류의 아이템이 총 65,535개를 넘으면 거부합니다.
- [그룹과 전리품 배치](crt-core/src/mapgen/loot.rs)에서 `items`와 `place_items`는 이름 있는 그룹이나 인라인 배열·객체를 받습니다.
  문자열은 그룹을 먼저 찾고 없으면 같은 이름의 아이템을 찾습니다. `place_loot`는 두 ID를 명시적으로 구분합니다.
  아이템과 종류별 생성률은 1.0입니다. `repeat`를 범위로 지정하면 좌표형 `place_item`과 `place_items`는 위치와 아이템에서 각각 뽑은 횟수 중 큰 쪽을 사용합니다.
- [몬스터 그룹](crt-core/src/mapgen/groups.rs)은 봄 08시와 진화 속도 계수 2.0을 기준으로 시간과 계절 조건을 검사합니다.
  [복수형 배치](crt-core/src/mapgen/monster_placement.rs)의 `chance`는 무리 전체에 적용하는 1/N 확률입니다. 0과 1이면 항상 시도합니다.
  독립 미리보기에서는 주변 구역의 밀도 정보가 없어 `density`를 생략하거나 -1로 두면 1.0을 씁니다. 월드의 생성 배율도 1.0입니다.
  10에서 50 사이의 난수에 밀도를 곱하고 소수부를 올림할 확률로 사용해 초기 예산을 정합니다. 예를 들어 3.2라면 20% 확률로 4, 나머지 80% 확률로 3이 됩니다.
  무리마다 `pack_size × cost_multiplier`만큼 최소 1씩 차감하며, 마지막 무리는 예산을 넘겨도 줄이지 않습니다.
  복수형 규칙에서는 하위 그룹도 여러 번 추첨할 수 있습니다.
- 몬스터 무리를 놓을 위치는 [BN의 배치 코드](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/mapgen/mapgen_constructor.cpp)처럼 지역 지형·가구를 치환하기 전에 검사합니다.
  지정한 범위에서 막힌 칸이 나오면 다시 뽑고, 열 번째에도 막혀 있으면 그 칸을 사용합니다. 미리보기에서는 이 좌표를 그대로 표시합니다.
  전체 지도 밖에서 시작하는 `place_monsters` 규칙은 무시합니다. 그 밖의 좌표 오류나 24칸 구역 경계를 가로지르는 범위는 거부합니다.
- [구역 탐험](crt-core/src/world/encounter.rs)에서는 각 배치 지점에 설 수 있는 첫 번째 몬스터의 자리를 예약합니다. 나머지는 반경 세 칸 안에서 서식 조건에 맞는 가까운 빈칸으로 옮깁니다.
  생존자는 첫 몬스터가 보이는 칸을 우선해 물건과 몬스터가 없는 가까운 칸에서 시작합니다. 몬스터 한 마리와 생존자를 놓을 수 없는 구역은 시작할 수 없습니다.
  물건을 놓을 수 없는 `NOITEM` 벽에 생성된 물건은 반경 두 칸 안에서 보이고 통행이 가능한 적합한 칸으로 옮깁니다. 잠긴 수납장의 물건은 그대로 둡니다.
- [사망 전리품](crt-core/src/world/drops.rs)은 몬스터 생성 시 `death_drops`의 그룹 이름이나 인라인 정의, `extend.death_drops`의 추가 그룹을 전투와 별도 난수열로 추첨합니다.
  처치하면 마지막 위치에 추첨한 물건을 새 번호로 놓습니다. 의류 손상과 포장, 품목별 출현율 보정은 아직 반영하지 않습니다. 계곡의 고정 좀비는 기존대로 전리품을 남기지 않습니다.
- 여러 구역에 걸친 지도에서는 전체 좌표로 생성한 뒤 요청한 구역의 시작 좌표를 뺍니다.
  예를 들어 `urban_13_6`의 TV는 전체 좌표 `[24, 19]`에서 구역 좌표 `[0, 19]`가 됩니다.
  지형·가구, [개별 배치](crt-core/src/mapgen/spawn.rs), 아이템 그룹·전리품, 몬스터 그룹은 독립적인 난수열을 사용합니다.
  한 레코드에서 배치 시도와 팔레트 확장은 각각 65,535회로 제한하며 그룹 탐색에는 별도의 1,048,576회 한도를 둡니다.
- 미리보기는 기본 ID와 수량을 기록합니다. 탄약·용기·내용물의 참조는 검사하지만 포장, 충전량, 손상, 바닥의 수량 합치기와 넘친 물건의 이동은 재현하지 않습니다.
  독립 미리보기에서 몬스터의 시간 경과에 따른 진화와 그룹 교체는 계산하지 않습니다.
  기본 목록과 별도로 [중첩과 회전](crt-core/src/mapgen/nested.rs), [좌표별 덧그리기](crt-core/src/mapgen/paint.rs)를 처리합니다. 이웃 구역 조건이나 지원하지 않는 팔레트 기호, 배치 범위를 벗어나는 중첩을 포함한 후보는 확장 색인에서 제외합니다.

## 이동과 시야

`crt-core`는 터미널과 독립적입니다. [지도](crt-core/src/map.rs)는 카탈로그의 정의를 빌려 쓰며, 문을 열면 그 칸이 가리키는 정의만 바뀝니다.
[월드](crt-core/src/world.rs)는 입력에 따른 행동 결과와 누적 이동 점수를 관리합니다.
[클라이언트](crt/src/main.rs)는 임무, [한국어·영어 화면](crt/src/view.rs)과 터미널 입력을 담당합니다.

- [좌표](crt-core/src/geometry.rs)는 왼쪽 위가 `[0, 0]`이며 오른쪽과 아래로 증가합니다.
- 지형 비용이 0이거나 가구 비용이 음수이면 통과할 수 없습니다. 나머지는 두 비용을 합칩니다.
  [BN 이동 규칙](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/map/map.cpp)에 따라 출발지와 도착지의 비용 합에 상하좌우 이동은 50, 대각선 이동은 71을 곱한 뒤 2로 나눠 나머지를 버립니다.
  `Distance::Square`에서는 대각선에도 50을 곱합니다. 평화 모드와 고정 임무는 이 지도 비용을 그대로 씁니다.
- [생존자의 이동 비용](crt-core/src/world/movement.rs)은 [BN의 `Character::run_cost`](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/character.cpp)를 따릅니다.
  원형 거리의 대각선은 지도 비용에 `0.7071f`를 곱합니다. 달릴 때는 직선과 대각선 모두 이 단계에서 비용을 반으로 줄입니다.
  최소 이동 비용 `MIN_MOVE_COST`를 적용한 뒤 대각선은 다시 √2를 곱하고, 최종 결과에서 소수부를 버립니다.
  `--check-data --survival`의 `min_move_cost`는 기본 20입니다. 1보다 작은 정수는 1로 올리고 65,535를 초과하면 로딩 오류입니다.
  대피소 바닥에서 지구력이 가득 차고 짐이 안전 무게 한도 이내일 때 첫걸음의 비용은 다음과 같습니다.

  | 방향 | 지도 비용 | 걷기 점수 | 달리기 점수 | 걷기 지구력 소모 | 달리기 지구력 소모 |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | 직선 | 100 | 100 | 50 | 15 | 105 |
  | 대각선 | 142 | 141 | 70 | 21 | 147 |

  지구력 소모는 회복 전 값입니다. 예를 들어 `!a`로 50점만 썼을 때는 지구력이 9,895 남고 `!ad`로 100점을 쓰면 20을 회복해 9,811이 남습니다.
- [시야 선분](https://github.com/hibiki12y/Cataclysm-RustyTwilight/blob/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/src/math/line.cpp)의 중간 칸마다 지형과 가구의 `TRANSPARENT`를 따로 확인합니다.
  불투명한 칸 자체는 보입니다. 열린 골판지 문은 걸어서 통과할 수 있어도 시야를 가립니다.
  임무와 탐험 모두 평면도를 알고 시작하며, 색상 모드에서는 시야 밖을 어둡게 표시합니다. `NO_COLOR=1`로 색상을 끌 수 있습니다.

황혼 계곡은 CRT 전용 단일 층 지도입니다. 캠페인에서는 이웃 지역을 탐험하고, 송신 임무에서는 한 곳의 BN 구역을 대피소와 연결할 수 있습니다.
계곡과 구역 탐험의 턴 처리, 추적과 공격 피해는 CRT 전용 규칙입니다. 부상 모드는 다리 체력에 따른 보행 비용을 반영합니다. 다리 장비의 부담은 제외합니다. 캠페인에서는 자세, 변이, 무술과 선택한 마법 효과를 반영합니다. 명중·회피, 소재별 저항과 방어구 손상은 `--combat`에서 처리합니다. 물기와 붙잡기 등 특수 공격의 지원 범위는 제한됩니다.
캠페인에는 계단, 차량, 광원과 지도 기억이 있습니다. BN 전체 월드 생성과 모든 Lua API를 재현하지는 않습니다.

## 화면과 입력의 경계

터미널, SDL 창, 웹 클라이언트(`crt --web`) 모두 같은 명령과 화면 자료를 씁니다. 자세한 규칙은 [클라이언트 경계](../outputs/crt-port/client-boundary.md)에 있습니다.

- [명령](crt/src/client.rs)은 JSON으로 바꿀 수 있습니다. 화면에서 게임 상태를 바꾸는 함수는 `client::apply` 하나입니다. [키 표](crt/src/client/keys.rs)와 [지도 클릭의 뜻](crt/src/client/pointer.rs)도 함께 씁니다.
- 다시 시작은 [질문](crt/src/view/question.rs)을 거칩니다. 명령 `restart`는 질문만 열고, 화면 자료의 `question`에 문구와 답할 명령이 담깁니다. `answer`에 `yes`를 담아 보내야 다시 시작합니다. 저장, 불러오기, 슬롯, 종료 명령은 질문을 닫고 제 일을 하며, 나머지 명령은 취소만 합니다. 질문은 저장 파일과 행동 기록에 남지 않습니다.
- [화면 문구](crt/src/view/screen.rs)는 색과 선택할 수 있는 줄을, [지도](crt/src/view/scene.rs)는 보이거나 기억하는 칸을 담습니다. 월드의 정보는 [시야 검사](crt/src/view/sight.rs)를 거쳐야만 지도 자료에 들어갑니다. 조준 커서만 보이지 않는 칸에 놓일 수 있습니다.
- [전체 화면 자료](crt/src/view/snapshot.rs)는 문구, 지도, 상태 수치와 버튼의 명령을 묶습니다. 지도에 새 표시를 넣을 때는 `sight.rs`에서 [표시](crt/src/view/marks.rs)를 더하고 SDL의 `terrain.rs`는 고치지 않습니다. [웹 서버](crt/src/web/mod.rs)는 `Snapshot`을 직렬화하고 `delta.rs`로 연속 장면 델타를 전송합니다.
- [공용 목록](crt/src/controls/panels.rs)은 새 목록 화면의 틀입니다. [`controls/panel_list.rs`](crt/src/controls/panel_list.rs)에 등록된 목록(구역 관리자, 물품 사용, 반려동물·로봇, 메시지 기록, 둘러보기, 안전 모드, 대화, 일지 등)은 터미널·SDL·웹 세 클라이언트에서 동일하게 열립니다. 검색, 글자 입력, 지도에서 칸이나 구역 고르기, 저장과 재개가 함께 따라옵니다.
- 목록에서 고른 것은 `{목록:줄:행동}` [한 형식으로 기록](crt/src/controls/panels/record.rs)합니다. 입력한 글자는 16진수로 적으므로 다른 명령으로 읽히지 않습니다. 저장에 잘리거나 고친 기록이 있으면 게임을 바꾸기 전에 거부합니다. 행동의 결과는 [공용 알림](crt/src/messages.rs)으로 알리며 저장에도 남습니다.

## 검증

### BN 월드 가져오기와 이전 CRT 저장 승격

저장소 최상위에서 Python 3과 안정판 Rust로 검사합니다. `--list`는 저장 시나리오와 검증 코드가 서로 대응하는지 확인합니다.
실제 월드 생성에는 [별도 체크아웃에서 빌드한 BN 실행 파일](../tests/data/bn/README.md)이 필요합니다.
이전 CRT 저장 승격에는 전체 Git 이력이 필요합니다.

```sh
python3 crates/scripts/native-save-smoke.py --list
just crt-check-saves --bn-tests /path/to/cata_test-tiles --jobs 4
just crt-upgrade --jobs 4
```

[원본 월드 검사](scripts/native-save-smoke.py)는 [BN 테스트](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69/tests/rusty_twilight/)로 임시 월드를 직접 저장합니다. 사례마다 [파일](scripts/native_cases/)이 하나씩 있고, `--list`는 BN 없이 사례와 저장 단계의 수를 보여 줍니다. SQLite 지도와 기록을 복사해 CRT로 옮긴 뒤, 원본 월드가 없는 상태에서 각 단계를 다시 열어 결과와 저장 파일을 비교합니다. 주문 교습을 확인할 때는 BN에서 Magical Nights를 켭니다. 특정 사례만 조사하려면 빌드 후 다음처럼 실행하세요.

```sh
just crt-check-saves --bn-tests /path/to/cata_test-tiles --case pet_push
just crt-check-saves --bn-tests /path/to/cata_test-tiles --case robot_pulses
```

[이전 버전 선택](scripts/upgrade-history.sh)은 Git 이력에서 지금 실행하는 CRT보다 버전이 낮은 가장 최근의 릴리스를 찾습니다. 현재 버전으로 올리기 직전의 커밋을 빌드하므로 이전 릴리스에 나중에 들어간 수정도 포함됩니다. 버전을 올린 브랜치가 그 뒤의 이전 릴리스 커밋을 병합했으면 병합한 것 가운데 가장 새로운 커밋을 빌드합니다. 신뢰하는 체크아웃에서 사용하세요. [승격 검사](scripts/upgrade-smoke.py)는 이전 실행 파일로 만든 저장 파일의 복사본을 새 버전에서 다시 저장하고 엽니다. 양쪽에 같은 입력을 보내 결과를 비교하고 원본이 바뀌지 않았는지 확인합니다. 두 실행 파일 모두 현재 체크아웃의 BN 데이터를 사용합니다.

[예제 검사](scripts/import-smoke.py), [원본 월드 검사](scripts/native-save-smoke.py), [터미널 검사](scripts/terminal-smoke.py)와 [승격 검사](scripts/upgrade-smoke.py)는 `--jobs N`(`-j N`)으로 동시에 실행할 사례 수를 정합니다. 기본값은 CPU 수와 16 중 작은 값입니다. 원본 월드 검사는 사용 가능한 메모리 3 GB마다 하나로도 제한합니다. 출력은 항상 사례 순서를 따르고, `--jobs 1`은 사례를 하나씩 차례로 실행합니다. `upgrade-history.sh`와 `just crt-check-saves`도 `--jobs N`을 받아 이 검사들에 넘깁니다.

[CRT 작업](../.github/workflows/rust.yml)은 BN 기준값과 시나리오 목록, 저장 승격, 예제 월드, 터미널과 SDL 창, 웹 브라우저 3종, TLS 게이트웨이와 컨테이너를 확인합니다. 새 BN 월드를 생성하는 전수 검사는 위의 외부 실행 파일로 별도로 실행합니다.

### Rust 엔진, 커널과 화면

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo test --locked -p crt-kernel --features asm-kernels
CRT_KERNEL_BACKEND=scalar cargo test --locked -p crt-kernel --features asm-kernels
cargo test --locked --features graphics,lua,bn-sqlite,asm-kernels -p cataclysm-rusty-twilight --bin crt
bash crates/scripts/check-web.sh
cargo test --locked --release --workspace -- --ignored
```

| 기능 플래그 | 대상 크레이트 | 역할 |
| --- | --- | --- |
| 기본(플래그 없음) | `crt-core`, `crt-kernel`, `crt` | `#![forbid(unsafe_code)]` 안전 Rust, 터미널 + 순수 Rust 웹 클라이언트(`--web`) |
| `graphics` | `crt` | SDL2 타일 창·음향(`--graphics`) |
| `lua` | `crt-core`, `crt` | 내장 Lua 5.4 모드 실행(`--lua-mods`) |
| `bn-sqlite` | `crt-core`, `crt` | BN SQLite 월드 가져오기(`--import-bn-world`). 이 기능과 `--all-features`에는 Rust 1.89 이상 필요 |
| `asm-kernels` | `crt-kernel`, `crt-core`, `crt` | 런타임 CPUID 분기 x86_64 AVX2/BMI2 SoA 커널(`CRT_KERNEL_BACKEND=scalar`로 비활성화 가능) |

- [캠페인 경로 검사](crt/src/tests/campaign.rs)는 시드 1,024개에 네 방향을 번갈아 적용하고 이웃 지역에서 재개한 뒤 계곡으로 돌아옵니다.
- [부상 경로 검사](crt/src/tests/injury_routes.rs)는 1,024개 시드에서 자동·수동 습득을 번갈아 적용합니다. 왼쪽 다리를 치료하기 직전 저장하고 재개해 송신까지 연속 플레이와 대조합니다.
- [도로 연결 검사](crt-core/tests/overmap.rs)는 시드 257개에서 모든 건물과 다리를 방문할 수 있는지 확인합니다.
  [통합 테스트](crt-core/tests/checkout.rs)는 시드 42의 25개 구역을 역순으로 생성해 한 번에 만든 지도의 14,400칸과 대조합니다.
- [전투 테스트](crt-core/tests/combat.rs)는 공격과 반격 순서, 속도별 행동 횟수, 추적과 문으로 가린 시야를 검사합니다.
  [몬스터 데이터 테스트](crt-core/tests/monsters.rs)는 상속과 잘못된 입력 처리를 확인합니다.
  [구역 탐험](crt-core/tests/encounter.rs), [물가의 이동](crt-core/tests/encounter_water.rs), [물건 배치](crt-core/tests/encounter_items.rs) 테스트에서 태도별 행동과 서식지, 전리품, 벽과 수납장을 검사합니다.
- [아이템 테스트](crt-core/tests/items.rs)는 습득과 소모, 치료와 피격 순서를 확인합니다.
  [아이템 정의 테스트](crt-core/tests/item_definitions.rs)는 상속 순서와 중복 정의, 필드별 보정과 오류를 검사합니다.
  [개별 아이템 테스트](crt-core/tests/instances.rs)는 전체 6,167종을 주워 장착 가능 여부와 수량을 확인합니다.
  [선택 습득과 분할 테스트](crt-core/tests/transfer.rs)는 같은 종류의 물건을 골라 옮기고 붕대를 나눈 뒤 번호와 수량을 확인합니다.
  [운반 테스트](crt-core/tests/carry.rs)는 장착 여부에 따른 무게와 부피, 습득 한도와 과적 시 이동·문 열기·지구력 소모를 검증합니다.
  [용기 정의 테스트](crt-core/tests/container_definitions.rs)는 용량과 액체 속성의 상속을, [액체 이동 테스트](crt-core/tests/liquids.rs)는 분할·합치기, 접근 제한, 혼합 방지와 수납 한도를 검사합니다.
  [용기를 든 전투 테스트](crt-core/tests/filled_weapon.rs)는 내용물에 따른 공격 시간과 지구력 소모를 확인합니다.
  [물 옮기기 화면 테스트](crt/src/tests/pouring.rs)는 두 언어의 목록에서 용기와 액체 번호, 검색, 취소, 수납 실패 안내와 재개 결과를 확인합니다.
  [배터리 정의 테스트](crt-core/tests/battery_definitions.rs)는 상속과 초기 잔량을, [충전과 방전 테스트](crt-core/tests/batteries.rs)는 물건별 잔량, 충전 거리와 과적 비용을 검사합니다.
  [배터리 화면 테스트](crt/src/tests/batteries.rs)는 입력량과 실제 변화량, 충전 실패 이유, 임무 종료 후의 조회와 저장·재개를 확인합니다.
  [무기 손상 테스트](crt-core/tests/weapon_durability.rs)는 재료 상속, 손상 한도별 타격치, 같은 종류 중 하나만 부서질 때의 번호와 운반량을 확인합니다.
  [근접 공격 테스트](crt-core/tests/melee_wear.rs)는 사거리 공격의 명중 여부와 마모 난수 분리, 파괴 직전 공격의 피해·시간·지구력 소모를 검사합니다.
  [무기 상태 화면 테스트](crt/src/tests/weapon_wear.rs)는 개별 무기 선택과 손상·파괴 안내, 사망 후 보관한 무기의 공격력 표시를 확인합니다.
  [CLI 테스트](crt/tests/cli.rs)는 시드 54에서 대형 축전지를 우회하는 경로와 직접 주울 때의 부하를 대조합니다.
  [CLI 미리보기 테스트](crt/tests/item_preview.rs)는 같은 칸의 중복 배치와 몬스터를 구분하고 65,536개가 한 건으로 출력되는지 검사합니다.
  [전리품 테스트](crt-core/tests/loot.rs)는 기본 확률, 반복, 한 칸에 놓이는 그룹과 규칙별 난수 분리를 확인합니다.
  이름 있는 아이템 그룹 2,828개는 각각 시드 0과 42로 추첨해 결과의 ID와 수량을 검사합니다.
  [장비 테스트](crt-core/tests/gear.rs)는 장비 교체와 해제, 무기별 공격 시간과 피해, 방어구에 따른 피해 경감, 적의 잔여 행동 점수를 확인합니다.
  [장갑과 방패 정의 테스트](crt-core/tests/hand_armor_definitions.rs)는 손과 팔의 피복 부위와 상속을, [착용 테스트](crt-core/tests/hand_armor.rs)는 장비 교체·수납·양손 제한과 취급 비용을 확인합니다.
  [장비 화면 테스트](crt/src/tests/hand_armor.rs)는 두 언어로 착용한 쪽과 취급 시간, 장비 충돌 안내를 확인합니다.
  [피격 테스트](crt-core/tests/armor.rs)는 피복률의 경계값, 연속 피격과 재킷·방패의 독립 판정을, [사거리 테스트](crt-core/tests/reach.rs)는 여덟 방향의 거리와 장애물, 가까운 적의 가로막기를 확인합니다.
  [지구력 테스트](crt-core/tests/stamina.rs)는 임계값, 무기 무게와 장비 부담, 이동과 전투 중 회복 시점, 설정값의 범위를 검사합니다.
  [달리기 테스트](crt-core/tests/running.rs)는 전환 조건과 자동 정지, 문과 제자리 공격, 대각선 비용, 적의 행동 시간과 경로 예측을 검사합니다.
  [저장과 재개 테스트](crt/tests/checkpoint.rs)는 별도 프로세스에서 재개한 결과를 중단 없이 진행한 결과와 대조하고 손상된 파일을 보호하는지 확인합니다.
- [`valley_seed_sweep`과 `survival_seed_sweep`](crt/src/tests.rs)은 평화 모드와 생존 모드에서 각각 시드 0부터 1023까지 1,024개의 완주 입력을 재생합니다.
  생존 모드에서는 동서쪽 장비 다섯 개와 북쪽 방망이 두 개를 주워 한 개만 장착하는지 확인한 뒤 다시 시작합니다. 각 시드의 경로 중간에 저장 데이터를 만들고 다시 읽어 장비 상태와 좀비의 종류·추적 상태·행동 점수, 완주 결과를 연속 플레이와 비교합니다.
  [`manual_pickup_seed_sweep`](crt/src/tests/pickup.rs)은 같은 1,024개 시드를 두 모드에서 수동 습득으로 완주합니다. 물건 번호를 입력하는 도중에도 저장하고 재개해 연속 플레이와 대조합니다.
  [`water_kit_seed_sweep`](crt/src/tests/pouring.rs)은 같은 시드로 수동 생존 임무를 완주하고 다시 시작합니다. 물을 한 번 옮긴 뒤 두 번째 대상 번호를 입력하던 중에 저장하고, 재개한 결과와 연속 플레이의 물의 양·수납 부피·경과 시간을 대조합니다.
  [`battery_seed_sweep`](crt/src/tests/batteries.rs)은 대피소에 놓을 수 있는 배터리 23종을 1,024개 시드에 번갈아 배치합니다.
  방전량 40을 입력하는 도중에 저장하고, 재개 후 내려놓고 다시 주운 결과를 연속 플레이와 대조합니다. 각 임무를 다시 시작한 뒤 송신까지 확인합니다.
  [`weapon_wear_seed_sweep`](crt/src/tests.rs)은 `--weapon-wear always`로 방망이 두 개 중 13번만 들고 1,024개 시드를 완주합니다.
  1,022개 시드에서 13번이 손상됐고 그중 605개에서 부서졌습니다. 12번은 모두 온전했습니다.
  손상이 한도에 닿았을 때 또는 첫 손상 직후에 저장해 재개한 결과를 연속 플레이와 대조하고 재시작 후 자동 경로로 다시 송신합니다.
  [`hand_armor_seed_sweep`](crt/src/tests/hand_armor.rs)은 1,024개 시드에서 펜싱 장갑·방패·재킷을 착용한 뒤 방패를 선택한 상태로 저장합니다.
  재개 후 오른팔로 옮긴 결과를 연속 플레이와 대조합니다. 방어구를 입고 방망이를 든 경로, 재시작한 기본 수동 경로와 자동 습득 경로에서 모두 송신을 확인합니다.
  [`mapgen_id_sweep`](crt-core/tests/library.rs)은 시드 42로 모든 미리보기 ID의 크기, 지역 치환 결과와 배치의 좌표·ID·수량을 확인합니다.
  이 시드에서 아이템 배치는 781개 구역의 31,254건, 몬스터 배치는 581개 구역의 4,072건입니다. 한 번에 여러 개를 놓아도 배치 한 건으로 셉니다.
  [`encounter_map_sweep`](crt-core/tests/encounter_maps.rs)은 위 581개 구역 중 578개에서 132종 4,202마리와 물건 22,625개를 배치하고 대기 세 번 동안 위치·충돌·수중 이동 조건을 검사합니다.
  17개 구역에서 107마리는 배치할 수 없습니다. `necropolis_b_7`, `necropolis_b_67`, `necropolis_b_77`은 각 배치 지점 주변이 전부 암반이라 탐험을 시작할 수 없습니다.
- 고정 임무 [황혼 중계소](crt/data/relay.json)의 기존 입력도 유지합니다. 아래 경로는 3,800점 중 3,300점을 쓰고 송신에 성공합니다.

```sh
cargo run --quiet --locked -- --replay "dd wwwww wwwww dddddd dddddd dddddd"
```

### BN에서 측정한 기준값과 대조하기

안정판 Rust, gzip과 [just](https://just.systems/)로 실행합니다. 압축된 JSON을 임시 파일로 풀어 비교하고 실행이 끝나면 임시 파일을 지웁니다.

```sh
just crt-compare
```

[Rust 비교 프로그램](crt-core/examples/compare_bn.rs)은 기준 커밋에서 개체별 몬스터 플래그 번호 148건을 포함해 총 131,592건을 대조합니다. 총기 기준 7,877건은 기본 총기 331종의 수치 2,979건, 부품 11종과의 장착 조건 3,641건, 장착 후 효과 902건, 마모·소음 18건, 전리품 68건, 사격 170건, 정비 99건입니다. 기준값을 갱신하기 전에 [생성 절차와 출처](../tests/data/bn/README.md)를 확인하세요.

일시 효과 39종의 능력치와 속도 변화 1,890건, 증상 규칙 648건, 제작법 42,055건과 분해법 8,828건, 캐릭터 생성 1,627건을 포함합니다. 그중 165건은 사기·피로에 따른 집중력과 기술 성장 경계값입니다.
음식과 음료 992종 각각의 열량, 갈증 변화, 분량, 보존 시간 등 12개 값을 비교합니다.
기본 1년 동안 자정, 일출, 정오와 일몰 부근의 시각 2,285개를 골라 날짜와 낮·밤 전환, 달의 위상과 두 종류의 광량, 1분·7분·1시간·하루 주기 경계를 확인합니다.
지형 815종과 가구 495종의 비용·기호·문 전환·플래그, 49×49 영역의 선분 2,401개, 이동 196가지,
지도 11개 구역의 6,336칸, 상세 전투 41,522건, 원거리 전투 1,186건, 계곡 좀비 세 종류의 수치 18개, 몬스터 631종의 시체 보존 기간을 포함한 17개 항목 10,727건, 전리품 7건, 기존 아이템 수치 35개, 추가 아이템 수치 72개, 생존자 수치 202개, 걷기·달리기 수치 60개, 부상과 치료 220건, 물건 접근 18건, 운반 35건, 용기와 액체 42건, 배터리 109건, 무기 손상 209건, 장갑과 방패 291건, 무게 한도와 과적 40건, 피격 부위별 가중치 7개와 고정 배치 34건이 대상입니다. 각 칸의 지형과 가구 ID를 모두 확인하며, 차이가 있으면 첫 불일치를 출력하고 실패합니다.
상세 전투는 몬스터 631종의 58개 항목 36,598건, 방어구 49종의 저항과 피복 등 4,557건, 방패와 팔 보호대 37종의 방어 보너스·재질·착용 조건 185건, 관통 80건, 날붙이 78건, 평균 공격 24건을 대조합니다.
계곡 좀비 비교 범위는 `hp`, `speed`, `vision_night`, `melee_dice`, `melee_dice_sides`, `attack_cost`입니다.
몬스터 전체는 위 여섯 수치와 기호, 공격성, 사기, 생존자에 대한 적대 여부, 추적 거리, 기본 진영, 종 목록, 플래그, 플레이어 진영과의 관계, 초기 태도를 대조합니다.
전리품은 좀비·죄수 좀비·개·강아지·토끼의 그룹 5건과 BN에서 죄수 좀비 사망 시 항상 나오는 줄무늬 셔츠와 바지의 수량 2건을 대조합니다.
아이템은 중형 배터리의 `capacity`, 붕대의 `charges`, 치료 행동의 `bandages_power`와 `move_cost`,
방망이와 곤봉, 도리깨의 무게·양손 전용 여부·`bashing`·`attack_cost()`·`reach_range()`, 가죽 재킷과 케블라 조끼의 `material_thickness`와 일곱 부위별 피복률을 대조합니다.
추가 아이템은 `bat_metal_bolted`, `battleaxe_fake`, `bullwhip_razor`, `DEBUG_hammer`, `bat_nerf`, `disinrag`, `cable_instrument`, `digital_urbex_map`입니다.
8종의 기호·무게·부피·타격·절단·명중 보정·플래그·기술 목록 64건과 앞 네 무기의 기본 공격 비용·사거리 8건을 대조합니다.
생존자 수치는 지구력 최대치·회복량·두 가지 보행 소모량 4건과 두 방어구의 몸통·왼팔·오른팔 부담 6건,
생존자 설정 8가지와 방어구 3가지(미착용 포함), 공격 방법 4가지(맨손 포함)를 조합한 96가지 상황의 공격 시간과 지구력 소모량 192건입니다.
이동 관련 60건은 최소 이동 비용 1건, 달리기 시작 조건 5건, 직선·대각선 비용 8가지와 이동 방식 2가지에 따른 이동 점수와 두 지구력 수준의 소모량 48건,
BN `walk_move`로 직접 왕복한 두 사례의 경과 점수·지구력·이동 방식 6건입니다.
부상은 최대 체력 18건, 피격 부위와 치명상·주변 부위의 체력 63건, 다리를 다친 상태의 이동 34건, 출혈 28건, 실제 붕대 사용과 시간별 효과 77건을 비교합니다.
물건 접근은 바닥, 선반, 사물함, 잠긴 금고, 닫힌 상자, 망가진 콘솔의 보행·습득·내려놓기 가능 여부를 각각 확인합니다.
운반은 붕대와 임시 붕대의 묶음 크기 및 횟수별 무게·부피, 장비와 배터리의 휴대량, 추가 수납 가능 여부, 습득·내려놓기 비용과 분할 후 남은 횟수를 확인합니다.
용기와 액체는 물 두 종류의 액체 여부 2건, 병과 수액 주머니의 속성 8건, 물 0·250·500ml에서 각각 무게·부피와 두 종류의 물을 더 담을 수 있는 양 24건을 확인합니다.
나머지 8건은 두 용기를 재킷에 넣고 물 1회분을 옮기기 전후의 총무게·수납 부피와 양쪽 용기에 물을 더 담을 수 있는지 대조합니다. 이 비교에서는 C++에서도 1회분을 지정합니다.
배터리는 24종의 용량·초기 잔량·재충전 가능 여부 72건을 대조합니다. 나머지 37건은 소형·일회용·중형 배터리의 무게·부피, 실제 충전량과 사용량, 잔량과 소지 여부, 같은 종류의 여분 배터리 잔량입니다.
무기는 야구 방망이, 볼트 방망이, 곤봉, 목제·강철 도리깨, `battleaxe_fake`와 [손상 한도가 0·2·6인 테스트용 곤봉](../data/mods/TEST_DATA/rusty_twilight/weapon_damage.jsonc)을 비교합니다.
9종의 손상 한도·재료 저항·파괴 후 장착 해제·예비 무기 소지 여부와 손상 상태 45건, 41개 상태의 손상 횟수·단계·타격치·다음 손상 시 파괴 여부 164건입니다.
두 엔진의 난수열이 달라 손상을 직접 일으켜 비교합니다. 실제 임무에서 마모 판정이 발생하는 시점은 Rust 테스트로 확인합니다.
장갑과 방패는 양팔과 양손의 피복률·부담, 방패를 처음 찬 쪽과 옮기는 비용, 중형 배터리와 강판을 다루는 비용을 비교합니다.
양손 무기와 방패를 순서를 바꿔 장착할 수 있는지, 맨손과 방망이로 공격할 때 드는 시간과 지구력도 확인합니다.
무게 한도와 과적은 힘 1·8·20의 기준치, 45kg과 180kg 경계의 습득 가능 여부, 1g짜리 테스트용 백금 조각으로 맞춘 아홉 가지 무게에서 걷기·달리기 소모량과 속도를 대조합니다.
실제 전투에서 적이 움직이는 순서, 피해량과 치료 결과에는 CRT의 규칙을 적용합니다.
지도 표본에는 큰 지도의 일부인 `urban_20_2`와 `lumbermill_1_1_roof`도 포함됩니다.

원본 지도 일곱 곳의 고정 배치는 `state_park_0_1`의 아이템 5건과 `debug_ramps`, `mil_barracks_roof_2`, `fungal_tower`,
`lab_escape_cells`, `aircraft_carrier_2a_3`, `prison_1_b_9_hidden`의 몬스터 16건입니다.
두 임시 지도에는 양쪽 엔진이 같은 규칙을 읽도록 기준 파일에 `update` JSON 문자열을 함께 저장합니다.
첫 지도에서는 `book_motel` 등 `place_items`와 `place_loot`의 결과 10건을, 두 번째 지도에서는 `place_monster`가
`GROUP_BEE`와 `GROUP_DERMATIK`에서 뽑은 무리 3건을 대조합니다.
칸을 순회하는 순서가 달라 종류별로 좌표·ID·수량을 정렬해 중복 횟수까지 확인합니다.
두 엔진은 난수열이 달라 무작위 배치와 `place_monsters`의 밀도별 수량은 Rust 테스트에서 별도로 검사합니다.

별도 BN 실행에서 생성한 압축 전 JSON 파일도 직접 비교할 수 있습니다.

```sh
cargo run --locked --release -p crt-core --example compare_bn -- /path/to/crt-reference.json
```

## 다음 이식 단위

[이식 계획](../todo.md)에서 각 버전의 검증 결과와 다음 이식 대상을 확인할 수 있습니다.

별도 BN 체크아웃에서 원본을 갱신할 때는 `git fetch upstream` 후 기준 커밋과 새 `upstream/main` 사이의
`src/map`, `src/mapgen`, `src/regional_settings.cpp`, `src/math`, `data/json` 변경을 확인합니다.
카탈로그 수나 재생 결과가 달라지면 관련 BN 정의와 규칙을 검토한 뒤 테스트와 문서를 함께 갱신합니다.
