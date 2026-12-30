# Cataclysm: Rusty Twilight

[English](README.md) · [Rust 이식 현황](crates/README.md) · [이식 계획](todo.md) · [기여 정책](CONTRIBUTING.ko.md) · [Bright Nights 원본](https://github.com/cataclysmbn/Cataclysm-BN)

카타클리즘 러스티 트와일라이트(CRT)는 Cataclysm: Bright Nights를 Rust로 단계적으로 옮기는 프로젝트입니다. Rusty Twilight은 이 버전의 이름입니다.
**v0.211.0**에서는 [웹 브라우저](#웹-브라우저에서-플레이하기)와 [타일 창](#타일-창에서-플레이하기)에서 생존자를 직접 만들거나 터미널에서 캠페인을 시작할 수 있습니다.
세 클라이언트 모두 [같은 저장 파일을 이어서 사용하며](#저장하고-이어서-플레이하기) 동일한 결정적 규칙을 따릅니다.

Rust 1.75 이상과 Cargo를 설치한 뒤 저장소 최상위 폴더에서 실행하세요. 터미널에 표시된 주소를 브라우저에서 엽니다.

```sh
cargo run --release --locked -- --web --lang ko --save twilight.json
```

**U 직접 만들기**에서 시나리오와 직업을 선택하세요. 예를 들어 **감염됨**을 고르고 시작 위치를 **학교**로 정하면 학교에서 감염된 상처를 안고 시작합니다. 같은 명령으로 다시 실행하면 **L 이어하기**로 돌아올 수 있습니다.

- [웹 브라우저 플레이](#웹-브라우저에서-플레이하기) · [타일 창 플레이](#타일-창에서-플레이하기) · [튜토리얼과 선택 기능](#튜토리얼-캠페인-옵션과-선택-기능)

- [이전 캠페인 실행](#이전-캠페인-실행하기) · [식사와 수면](#먹고-마시고-잠자기) · [제작과 요리](#대피소에서-제작과-요리하기) · [건설과 농사](#대피소를-고치고-밭-가꾸기)
- [동료 영입](#생존자와-동행하기) · [의뢰 수행](#의뢰인의-부탁을-받고-돌아오기) · [사냥 허위 보고](#사냥을-마쳤다고-거짓말하기) · [차량 운전](#차량-운전과-정비)
- [균류 감염 확인과 치료](#균류-감염-확인과-치료) · [차량 전력 연결](#차량-두-대의-전지-연결하기) · [탱크 이송과 냉장](#차량-탱크에-액체-넣고-꺼내기)
- [방패와 무술 방어](#진압-방패로-공격-막기) · [옷 맞추기](#옷-한-벌만-몸에-맞추기) · [푸드트럭 냉장고](#푸드트럭에-사과-싣기)
- [산장 추적자 영입](#산장에서-추적자-영입하기) · [호드 우두머리 찾기](#호드-우두머리-찾기)
- [반려동물 한 칸 밀어내기](#반려동물-한-칸-밀어내기)
- [말 위에서 싸우기](#말-위에서-싸우기)
- [맡기던 짐 이어서 옮기기](#맡기던-짐-이어서-옮기기)
- [반려견에게 물건을 나눠 맡기기](#반려견에게-물건을-나눠-맡기기)
- [동물을 타고 계단 오르기](#동물을-타고-계단-오르기)
- [말이 적을 보고 멈출 때](#말이-적을-보고-멈출-때)
- [반려동물 훈련하기](#반려동물-훈련하기)
- [반려견과 놀기](#반려견과-놀기)
- [반려동물에게 먹이 주기](#반려동물에게-먹이-주기)
- [반려견에게 갑옷 입히기](#반려견에게-갑옷-입히기)
- [목줄을 잡고 위층으로 가기](#목줄을-잡고-위층으로-가기)
- [반려견에게 짐 맡기기](#반려견에게-짐-맡기기)
- [개에게 가방 달아 주기](#개에게-가방-달아-주기)
- [이름을 입력하다가 저장하기](#이름을-입력하다가-저장하기)
- [밧줄을 골라 개 이끌기](#밧줄을-골라-개-이끌기)
- [위층에서 개 호루라기 불기](#위층에서-개-호루라기-불기)
- [고양이를 놓을 칸 고르기](#고양이를-놓을-칸-고르기)
- [이미 잡은 고양이 데려오기](#이미-잡은-고양이-데려오기)
- [강아지 두 마리와 자정 맞이하기](#강아지-두-마리와-자정-맞이하기)
- [이미 받은 고양이 의뢰 이어가기](#이미-받은-고양이-의뢰-이어가기)
- [유실견과 함께 돌아오기](#유실견과-함께-돌아오기)
- [늑대 사냥과 동물 구조](#늑대-사냥과-동물-구조) · [고양이 데려오기](#고양이를-닭장에-담아-데려오기) · [도시 의뢰](#도시에서-의뢰-대상-찾기)
- [후속 의뢰와 계약서](#후속-의뢰-확인과-교역-계약서-전달) · [말과 전기자전거로 구역 이동](#말과-전기자전거로-이웃-구역-다녀오기)
- [BN 생존자와 모드 가져오기](#bn-생존자를-데려오고-모드-사용하기) · [짧은 생존 임무](#생존-모드-시작하기)

터미널에서 플레이하려면 최소 56열 × 21행의 UTF-8 터미널이 필요합니다. 터미널 클라이언트는 저장소의 BN 데이터를 사용하며 SDL 설치가 필요하지 않습니다.

## 타일 창에서 플레이하기

![대피소와 생존자, 행동 버튼이 보이는 타일 창](crates/docs/tiles.ko.png)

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
**R**이나 행동 목록 끝의 **다시 시작**을 고르면 마지막으로 저장한 뒤의 진행이 사라진다고 알리고 확인을 묻습니다. **Y**를 눌러야 다시 시작합니다. 다른 키를 누르거나 두 버튼 밖을 클릭하면 취소만 합니다.

- 타일 창에서 **F1**로 이동 키 4개, 행동 키 8개, 타일셋(SDL 설정 호환성을 위해 기본값 `UltimateCataclysm`), 애니메이션, 효과음과 음악, 음량을 설정합니다.
- **F2**로 한국어와 영어를 전환하며, `--lang ID`로 Bright Nights의 13개 언어(`ko_KR`, `ja_JP`, `fr_FR`, `de_DE` 등) 중 하나를 지정할 수 있습니다. 물품·몬스터·특성·생체 장치·주문·효과·함정·지형/가구·차량·세력과 NPC 대사는 로컬 `lang/` 및 모드 `lang/`의 `.po`/`.mo` 파일에서 오프라인으로 번역합니다(네트워크 다운로드 없음). 언어를 바꿔도 시뮬레이션 결과, 저장 파일과 입력 기록은 바이트 단위로 동일합니다.
- **F3**으로 슬롯을 열어 **1–4**로 선택한 뒤 **P**로 저장하거나 **L**로 불러옵니다. 확인 창이 뜨면 Enter를 누릅니다.
- 평소 **P**를 누르면 현재 슬롯에 저장합니다. 나머지 슬롯은 기본 경로에 `.slot2`, `.slot3`, `.slot4`를 붙입니다. 터미널, 그래픽 창, 웹 클라이언트가 같은 저장 파일을 공유합니다.

## 웹 브라우저에서 플레이하기

![캐릭터 생성에서 시나리오와 시작 위치를 선택하는 화면](crates/docs/web-creation.ko.png)

내장된 순수 Rust HTTP/1.1 + WebSocket 클라이언트는 `--web [HOST:PORT]`로 실행합니다(기본값 `127.0.0.1:8080`, 임시 포트는 `127.0.0.1:0`). SDL 라이브러리, Node 런타임, 외부 웹 프레임워크가 전혀 필요하지 않습니다.

```sh
cargo run --release --locked -- --web --lang ko --save twilight.json
cargo run --release --locked -- --web --load twilight.json --save twilight.json --lang ko
```

브라우저에서 출력된 주소(기본 `http://127.0.0.1:8080/`)를 엽니다. 새 게임에서 **U 직접 만들기**를 누르고 포인트 방식, 시나리오, 직업, 능력치, 특성, 바이오닉, 기술을 고릅니다. 시나리오나 직업이 바이오닉을 금지하면 해당 단계는 생략합니다. 시나리오를 바꾸면 직업과 나이를 다시 정하고 포인트 배분을 초기화합니다. 시작 위치가 여러 곳이면 직접 고르거나 **무작위**로 뽑을 수 있습니다.

새 게임은 선택한 시나리오의 시작 위치를 세계 지도에서 찾습니다. **피난민**의 **대피소**를 고르면 시드에 따라 세 가지 대피소 중 하나에서 시작합니다. 문을 열고 걸어 나가면 주변 도로와 들판, 숲으로 이어집니다. 건물의 지하실과 지붕도 같은 지도 좌표를 사용합니다.

구역 경계에 다가가면 건너기 전부터 시야가 닿는 곳까지 보입니다. 한 번 본 지형은 멀어지거나 저장을 불러온 뒤에도 지도에 남습니다. 플레이 화면에서 **N**으로 미니맵을 켜고 끕니다.

**m**으로 세계 지도를 열고 방향키로 둘러보세요. **z**와 **Z**로 세 단계로 확대·축소하고 **<**와 **>**로 층을 바꿉니다. **.**은 지상과 현재 층을 전환하고 **0**은 현재 위치로 돌아갑니다. 지도에서 **N**은 메모 작성과 수정, **L**은 메모 검색, **D**는 삭제, **G**는 표시 전환입니다. 메모는 층별로 저장되며 관전자에게 보이지 않습니다.

새 웹 시나리오의 기본 단축키는 Bright Nights를 따릅니다. 대소문자를 구분합니다.

| 할 일                                                | 단축키                         |
| ---------------------------------------------------- | ------------------------------ |
| 행동 메뉴, 단축키 검색, 주 메뉴                      | **Enter**, **?**, **Esc**      |
| 조사, 엿보기, 주변 물건과 생물 목록                  | **e**, **X**, **V**            |
| 줍기, 잡기, 위층으로 이동, 아래층으로 이동           | **g**, **G**, **<**, **>**     |
| 인벤토리, 선택한 물건 상세 보기, 장전, 내용물 꺼내기 | **i**, **Enter**, **r**, **U** |
| 제작, 건설, 분해                                     | **&**, `*`, `(`                |
| 캐릭터 정보, 업적과 점수                             | **@**, `)`                     |
| 구역 관리, 구역 작업                                 | **Y**, **O**                   |
| 임무, 대화, 메시지 기록                              | **M**, **C**, **P**            |
| 저장 후 종료                                         | **S**를 누른 뒤 **Y**로 확인   |

**x**나 **;**로 둘러보기를 열면 방향키나 클릭으로 경계 너머까지 커서를 옮길 수 있습니다. **Enter**로 선택한 칸을 살펴보는 동안에는 시간이 흐르지 않습니다.

플레이 화면에서 경계 너머라도 보이는 목적지를 클릭하면 경로가 표시됩니다. 다시 클릭하거나 **Enter**를 누르면 걸어갑니다. **Esc**로 경로를 취소할 수 있습니다.

플레이 화면에서 **?**를 누르면 이 브라우저의 기본 행동 키를 바꿀 수 있습니다. **/**로 검색한 뒤 행동을 선택하고 새 키를 누르세요. 이미 사용 중인 키라면 **Y**로 두 행동의 키를 맞바꿀 수 있습니다. **기본값 복원**으로 변경을 취소할 수 있습니다. 방향키와 메뉴 조작 키는 그대로 유지됩니다.

**Esc**로 연 메뉴에서 **q**를 눌러도 게임을 종료하기 전에 확인을 받습니다.

인벤토리에서 **Tab**은 물품별 이동과 분류별 이동을 전환합니다. 선택한 물건을 **w**로 손에 들고 **W**로 착용하며 `*`로 즐겨찾기에 추가합니다. **/**를 누른 뒤 `c:전자제품`처럼 입력하면 해당 분류만 볼 수 있습니다.

캐릭터 창에서는 **Tab**과 **Shift+Tab**으로 여섯 항목을 오갑니다. 기술을 선택하고 **Enter**를 누르면 훈련을 중지하거나 재개합니다. 모드에서 경험치로 기술을 올릴 수 있다면 경험치를 쓰기 전에 한 번 더 확인합니다.

이전 캠페인 저장은 원래 지도와 조작을 유지합니다. 브라우저 설정에서 CRT 키 배치도 선택할 수 있습니다.

같은 `--save` 또는 `--autosave` 경로로 다시 실행하면 **L 이어하기**로 최근 저장을 엽니다. 두 파일의 수정 시각이 같으면 수동 저장을 사용합니다. 새 캐릭터로 덮어쓸 때는 개요에서 한 번 더 확인합니다.

**L**로 이어갈 때는 이전에 사용한 `--mods` 목록을 다시 지정하세요. `--load`는 메뉴를 건너뛰고 저장 파일에서 데이터 모드 목록을 읽습니다. 두 경우 모두 Lua 모드는 `--lua-mods`로 다시 승인하세요.

직업과 특성에 따라 무술을 배울 수 있습니다. 유파를 고르면 설명과 기술 목록이 표시됩니다. 직업이 주는 장비, 동료, 중독과 특전은 실제 게임에 적용됩니다. 시나리오와 직업에 각각 임무가 있으면 두 목표를 함께 진행할 수 있습니다.

마지막 **개요**에서 장비와 시작 조건을 확인하고 이름, 나이, 성별, 키(145~200 cm), 시작 위치와 세계 시드를 정한 뒤 **게임 시작**을 누릅니다. 단독 웹 서버를 실행할 때 `--seed`를 지정하면 시드가 고정됩니다. **1–8**(바이오닉이 없으면 **1–7**)로 단계를 옮기고 **/**로 검색합니다. **S**로 시나리오와 직업 목록을 이름순 또는 포인트순으로 정렬하고 **F2**로 한글과 영어를 전환할 수 있습니다.

**개요 → 프리셋 저장**으로 이 브라우저에 캐릭터 설정을 보관합니다. 새 게임에서 **P**를 누른 뒤 **↑↓** 또는 **j/k**로 프리셋을 고르고 **Enter**로 불러오세요. 시드가 고정되어 있지 않으면 새 세계 시드를 뽑습니다.

- **R**은 시나리오와 캐릭터를 무작위로 뽑습니다. 시작하기 전에 둘 다 확인하고 수정할 수 있습니다.
- **D**는 기본 피난민 시나리오에서 무작위 생존자로 시작합니다. 피난민을 선택할 수 없으면 선택 가능한 첫 시나리오를 사용합니다.
- **O**는 무작위 시나리오에서 무작위 생존자로 시작합니다.

단독 플레이에서 기존 저장이 없거나 로비에 로그인한 상태라면 **D**와 **O**는 설정 화면 없이 바로 시작합니다. 단독 플레이에서 기존 저장을 덮어쓰려면 확인이 필요합니다. 로비에 로그인하지 않았다면 로그인하거나 가입한 뒤 **개요**에서 **게임 시작**을 누르세요.

모드에 따라 포인트 배분 방식과 특성 점수에 제한이 생길 수 있습니다. `CITY_SIZE=0`이면 피난민을 비롯해 도시가 필요한 시나리오는 선택할 수 없습니다.

`/?role=watch`로 접속하면 플레이어의 캐릭터 생성을 기다린 뒤 관전합니다. 관전 화면에서는 입력을 차단하고 시드를 숨깁니다.

여러 캐릭터를 계정별로 저장하려면 단독 웹 서버 대신 로비를 실행하세요.

```sh
cargo run --release --locked -- --lobby 127.0.0.1:8080 --lobby-dir crt-lobby --lang ko
```

로그인 전에도 캐릭터를 만들 수 있습니다. 게임 시작 시 로그인하거나 가입하면 작성하던 개요로 돌아갑니다. 다른 탭에서 계정을 바꿨다면 작성 중이던 탭에서 원래 계정으로 다시 로그인하세요. 초안은 이 탭의 메모리에만 남으므로 복구 전에는 새로고침하지 마세요.

이름이 같아도 캐릭터마다 별도 저장이 생깁니다. **Esc → 저장 후 종료**를 누르면 이어하기 목록이 열립니다. 기존 모드의 저장 파일은 디스크에 남겨 두고 새 캐릭터 저장만 목록에 표시합니다. 로비는 계정과 공개 관전을 지원합니다. 외부에서 사용하려면 별도 TLS 설정이 필요합니다.

로비에서 `--mods`로 데이터 모드를 지정할 수 있습니다. Lua 모드는 `--features lua`로 빌드하고 신뢰하는 모드만 `--lua-mods`로 허용하세요. 로비를 다시 실행할 때도 같은 모드와 스크립트 승인이 필요합니다. 설정이 다른 저장은 원본을 유지한 채 열기를 거부합니다.

- **그래픽과 타일셋**: SDL과 동일한 시야 검사 기반 `Scene` 자료를 Canvas2D로 렌더링하며, 증분 WebSocket 장면 델타, 개방된 아래층 깊이 표시(`scene.below`), 시야 밖 기억 타일 음영과 **`MSX++UnDeadPeopleEdition`** 기본 웹 타일셋을 제공합니다. 상단 선택기 또는 **F6**으로 포함된 타일셋 9종(`HitButton_iso`, `ASCIITileset` 포함)을 모두 전환할 수 있습니다.
- **다국어와 한국어 가독성**: 저장소·모드 `lang/` 카탈로그와 연동되는 13개 언어 선택기, 실시간 **F2** 한·영 전환, 한국어 단어 단위 줄바꿈(`word-break: keep-all`)을 지원합니다.
- **웹 저장**은 캐릭터 생성을 마칠 때 첫 저장을 기록합니다. `--autosave`가 있으면 자동 저장에, `--save`만 있으면 수동 슬롯에 기록합니다. 둘 다 생략하면 시작할 때 파일을 만들지 않습니다. 첫 저장에 실패한 경우 경로를 확인하고 같은 개요에서 다시 시작할 수 있습니다. `--save`를 쓰면 연결을 끊거나 서버를 종료할 때 활성 슬롯에 저장합니다. `--autosave`는 수동 슬롯 4개와 각 백업이 쓰는 경로를 피해서 지정하세요. 자동 저장 파일로 재개하면 직접 수동 슬롯에 저장하거나 해당 슬롯을 불러오기 전까지 종료 시 자동 저장 파일만 갱신합니다. 이렇게 하면 다른 슬롯에서 진행한 게임이 1번 파일을 덮어쓰지 않습니다. Docker에서는 **L 이어하기**로 최근 저장을 엽니다. 수정 시각이 같으면 수동 저장을 사용합니다.
- **로컬 플레이**에는 기본 루프백 주소를 사용하세요. 모든 인터페이스를 포함해 루프백 외 주소를 지정하려면 `--web-allow-remote`가 필요하며, 이 경우에도 경고가 표시됩니다. 단독 웹 서버에는 인증과 TLS가 없습니다. 서버에 접근할 수 있는 사람은 플레이하거나 저장을 변경하고 게임을 종료할 수 있습니다. 관전 링크는 화면 모드만 선택합니다. 서버를 외부에 직접 공개하지 마세요. 원격 접속에는 사용자 인증과 월드별·역할별 권한 검사를 수행하는 HTTPS/WSS 게이트웨이가 필요합니다.
- **로그인이 필요한 월드**는 [월드별 HTTPS/WSS 게이트웨이](docker/gateway/README.md)를 별도 Compose 프로젝트로 실행하세요. 등록된 개인 인증서와 로그인 세션을 함께 검사합니다. 호스트의 루프백에 HTTPS 포트만 열고, 게임은 두 컨테이너 내부의 루프백에서만 동작합니다. 지도는 문자로 그립니다. 운영 환경과 콘텐츠 배포 권리를 검토하기 전까지 외부 공개는 보류하세요.
- **브라우저 보호**를 위해 HTTP의 `Host`와 WebSocket 연결 시 `Origin` 일치를 검사합니다. CSP는 연결을 동일 출처로 제한하고 프레임 삽입과 폼 제출을 차단합니다. 응답에 `X-Frame-Options: DENY`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`와 동일 출처 리소스 및 창 격리 정책을 적용합니다. 카메라·마이크·위치 사용을 차단합니다. 서버는 테스트 파일과 숨김 파일 접근을 차단하고 연결 수, 큐 크기, 대기 시간을 제한합니다.

### BN을 따르는 창과 행동

0.210.0부터 새로 시작한 게임에 적용됩니다. 어둠 속 시야, 열린 그릇에 둔 음료, 임무의 날짜 계산과 새 적이 보일 때마다 작업을 멈추는 규칙은 0.211.0에서 새로 시작한 게임부터입니다. 이전 규칙으로 시작한 게임은 그 규칙을 유지합니다.

- **작업 중단 질문**: 대기, 제작, 독서, 수업, 수리, 건설, 차량 작업, 물품 옮기기 같은 작업을 무언가 방해하면 멈출지 묻습니다. **Esc**는 아니요이며 하던 일을 계속합니다. 주 메뉴의 **6**에서 어떤 방해를 무시할지 정합니다.
- **위험한 걸음**: 눈에 보이는 위험, 깊은 물, 중립 생물이 있는 칸으로 가기 전에 묻습니다. 아니요를 고르면 시간이 흐르지 않습니다.
- **물품**: 같은 물품은 한 줄로 묶습니다. **D**로 여러 물품을 골라 버리고 **I**로 두 물품을 비교합니다. 가방과 함께 버린 물품은 한 번에 다시 줍습니다. **a**, **r**, **U**는 물품 창을 열고, 쓸 수 없는 물품에는 이유를 보여 줍니다. 정보 창에 무기, 음식, 탄약, 옷의 수치가 나옵니다.
- **도구**: 라디오, 지향성 안테나, 제어 노트북, 전압계, 배관 키트, 텔레포터, 수동 충전기를 **a**에서 씁니다. 접힌 차량은 발밑에 펼쳐집니다.
- **폭탄**: 사용하면 안전핀을 뽑거나 도화선에 불을 붙이거나 타이머를 묻습니다. 던지기만 해서는 작동하지 않습니다. 폭발, 사격, 피해 숫자는 보이는 칸에만 그립니다. 브라우저에서 움직임 줄이기를 켜면 나오지 않습니다.
- **제작과 건설**: 기술, 시간, 속도, 도구, 재료를 보여 줍니다. 새 제작법에는 한 번 고를 때까지 `NEW!`가 붙습니다.
- **건물**: 승강기 조작부를 조사해 층을 고르고, 오토닥 옆 침상에 누워 치료받고, 샤워기나 욕조를 조사해 씻습니다.
- **몬스터**: 잠시 뒤 사라지는 생물을 부르거나, 광선으로 몽롱하게 하거나, 눈을 멀게 하고 사라지는 종류가 있습니다.

BN과 아직 다른 점은 [이식 계획](todo.md#2026년-12월-29일-대조에서-남은-차이)에 있습니다.

### Docker로 서비스 실행하기

호스트 공개 주소는 기본값 `127.0.0.1`을 유지하고 컨테이너 네트워크를 분리하세요. Compose가 `CRT_PUBLISH_ADDR`을 전달하면 시작 스크립트가 내부 IPv4 브리지용으로 `--web-allow-remote`를 추가합니다. 호스트 공개 주소가 루프백 밖이면 `CRT_ALLOW_REMOTE_PUBLISH=1`도 필요합니다. 주소만 바꾸면 CRT 기동을 거부합니다. 두 설정 모두 인증이나 TLS를 제공하지 않습니다.

시작 스크립트는 Docker의 실제 포트 매핑을 확인하거나 다른 컨테이너의 접근을 막을 수 없습니다. 기동 전 덮어쓴 설정까지 확인하세요. 이미지를 직접 실행하고 공개 주소를 선언하지 않으면 브리지 사용을 자동 승인하지 않습니다. 명령을 직접 지정한 경우 CRT 옵션도 직접 전달해야 합니다. 로컬 `.env` 파일은 비공개로 관리하세요.

Docker 기본 빌더는 Rust 1.100.1을 사용합니다. 보안 업데이트를 검토할 때 빌더와 실행 이미지의 고정 다이제스트를 갱신하세요. Cargo 기본 기능의 최소 버전은 Rust 1.75로 유지됩니다.

Docker Compose로 단독 웹 서버를 실행합니다. 기본값 `CRT_MODE=new`에서는 실행할 때마다 시작 메뉴를 엽니다. **새 게임**에서 캐릭터를 만들거나 **L 이어하기**로 기존 저장을 열 수 있습니다.

```sh
docker compose up -d --build
```

계정별 로비를 사용하려면 `docker compose -f docker-compose.lobby.yml up -d --build`로 실행하세요. 계정과 캐릭터는 `crt-lobby-data` 볼륨에 저장됩니다.

단독 웹 컨테이너는 비루트 사용자 `crt`와 읽기 전용 루트 파일시스템을 사용합니다. `crt-saves` 볼륨에서 수동 저장은 `/var/lib/crt/campaign.json`, 자동 저장은 `/var/lib/crt/autosave.json`에 기록합니다. `SIGTERM`(`docker compose down`)을 받으면 저장을 마칩니다. `campaign`, `survival`, `tutorial` 모드를 명시하면 재시작할 때 최근 저장을 자동으로 불러옵니다.

- **주요 환경 변수**: `CRT_LANG`(`ko`/`en`/로케일 ID, 기본 `ko`), `CRT_MODE`(기본 `new`, 명시적 시작 모드는 `campaign`, `survival`, `tutorial`), `CRT_SEED`, `CRT_HOST_PORT`(기본 `8080`), `CRT_PUBLISH_ADDR`(기본 `127.0.0.1`), `CRT_WANDERING_HORDES=1`과 `CRT_RANDOM_NPCS=1`(두 설정은 `CRT_MODE=campaign`으로 새로 시작할 때만 적용), `CRT_MODS`, `CRT_LUA_MODS`, `CRT_THREADS`, `CRT_KERNEL_BACKEND`, 빌드 인자 `CRT_FEATURES`(기본 `lua,bn-sqlite,asm-kernels`).
- **리버스 프록시 및 포트 매핑**: 외부 도메인이나 다른 호스트 포트를 사용할 때는 `CRT_WEB_ALLOWED_HOSTS`에 정확한 `host[:port]` 목록을 쉼표로 구분해 지정하세요(예: `CRT_WEB_ALLOWED_HOSTS=crt.example.com` 또는 `localhost:18080`). 비워 두면 기본 엄격 `Host` 검증이 유지됩니다. 이 목록은 허용할 주소를 추가하며 사용자나 역할에 권한을 부여하지 않습니다. 원격 접속에는 인증과 월드별·역할별 권한 검사를 수행하는 HTTPS/WSS 게이트웨이가 필요합니다. 브라우저의 `Host`와 `Origin`을 유지하고 `/ws`의 WebSocket 업그레이드를 전달하세요.

## 튜토리얼, 캠페인 옵션과 선택 기능

- **튜토리얼**: `crt --tutorial`(터미널·`--graphics`·`--web` 모두 지원)로 BN 튜토리얼 집에서 기본 조작을 익힙니다(기본 저장 파일 `crt-tutorial.json`).
- **월드·캠페인 옵션**: `--wandering-hordes`는 배회하는 좀비 무리를, `--random-npcs`는 주기적인 무작위 생존자 출현(BN `RANDOM_NPC` / `NPC_DENSITY`)을 켜며, `--rules RELEASE`로 이전 릴리스(`0.209.0` 등) 규칙의 새 캠페인을 시작할 수 있습니다.
- **번역 파일 배치**: 내장 한국어·영어 UI 문구와 이름, 대화·임무·표지판·쪽지의 공식 한국어 번역은 별도 파일 없이 동작합니다. 저장소의 `lang/po/<locale>.po` 또는 `lang/mo/<locale>/LC_MESSAGES/cataclysm-bn.mo` 및 모드 `lang/` 카탈로그가 있으면 오프라인으로 자동 적용합니다.
- **Cargo 기능 플래그**:
  - 기본 빌드: 세 워크스페이스 크레이트(`crt-core`, `crt-kernel`, `crt`) 전체에 `#![forbid(unsafe_code)]`를 적용한 100% 안전 Rust 빌드입니다.
  - `--features graphics`: SDL2 타일 창과 음향(`libsdl2-dev`, `image`, `ttf`, `mixer`).
  - `--features lua`: 내장 Lua 5.4 런타임으로 BN Lua 모드 실행(`--lua-mods ID,...`).
  - `--features bn-sqlite`: 내장 SQLite와 `miniz_oxide`로 BN SQLite 월드를 가져옵니다(`--import-bn-world`). 이 기능과 `--all-features`에는 Rust 1.89 이상이 필요합니다. Docker 빌더에도 같은 기준을 적용하세요.
  - `--features asm-kernels`: `crates/crt-kernel`의 런타임 CPUID 분기 AVX2/BMI2 SoA 연산 커널(시선, 시야, 냄새·소리 확산, Dijkstra 격자, JSON 스캔)을 활성화하며 안전 스칼라 구현과 비트 단위로 동일합니다. `CRT_KERNEL_BACKEND=scalar`로 실행 중 스칼라 백엔드를 강제할 수 있습니다.
- **결정적 병렬 실행**: `CRT_THREADS=N`(`1..=64`)으로 데이터 로딩, 지도 생성, 정지 구역 갱신, 턴 단위 시뮬레이션의 스레드 수를 조절합니다(실행 기본 상한은 배치 16, 턴 루프 8이며 테스트는 기본 1스레드). 모든 스레드 수에서 시뮬레이션 결과, 저장 파일과 리플레이는 비트 단위로 동일합니다.

## 이전 캠페인 실행하기

```sh
cargo run --release --locked -- --campaign --lang ko --save crt-save.json
```

`--campaign`은 시드 42의 황혼 계곡에서 시작합니다. 중계탑 송신과 시간 제한이 없으며 부상·전투·사격 규칙을 함께 사용합니다.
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

## 구역 관리자

지도에서 **)**를 누르거나 **F1** 목록에서 **구역 관리자**를 고르면 BN 방식의 물품·작업 구역을 봅니다. **새 구역** 줄에서 **Enter**를 누르고 두 모서리를 정하면 구역이 생깁니다. **E**로 이름, **T**로 종류, **O**로 옵션, **L**로 청사진 모양을 바꾸고 **A**로 켜거나 끕니다. **U/D**로 순서를 옮기고 **X**로 지웁니다. **/**는 이름과 종류 ID(`LOOT_FOOD` 등)로 찾습니다. 구역은 저장되지만 물품을 옮기는 자동 작업은 아직 없습니다. 새 규칙으로 시작한 캠페인에서만 쓸 수 있습니다.

## 물건 사용과 메시지 기록

아래 목록은 행동 목록(터미널 **F1**, 타일 창 **F4**)에서 엽니다.

- **물품 사용**: 지닌 물건을 접고 펴거나 다른 모양으로 바꿉니다. 고른 줄에 결과, 시간과 비용이 나오고 **Enter**로 확정합니다. 0.209.0부터 새로 시작한 캠페인에 있습니다.
- **반려동물·로봇**: 옆에 있는 동물과 로봇에게 할 수 있는 일을 한 화면에서 고릅니다. 먹이 주기와 가방에 물건을 넣고 꺼내는 일은 기존 `_` 이동 메뉴에 있습니다. 이동 메뉴의 키도 그대로 쓸 수 있습니다.
- **메시지 기록**: 지도에서 **`\`**를 눌러도 열립니다. 최근 메시지 255줄을 최신 순으로 보이고 저장 파일에 남깁니다. **/**로 찾고, **E**를 누른 뒤 `y`를 입력하면 모두 지웁니다.

## 시간과 계절

캠페인은 기본으로 1년 차 봄 16일 08시에 시작합니다. **~~**를 눌러 날짜와 시각, 해 뜨고 지는 시각, 달의 위상과 조도를 확인하세요.
**1**은 1분, **2**는 5분, **3**은 1시간, **4**는 다음 일출, **5**는 다음 일몰, **6**은 다음 자정, **7**은 24시간, **8**은 8시간까지 대기합니다.
새 캠페인에서 **9**는 지구력이 다 찰 때까지(최대 15분) 숨을 고르고, **#**은 날씨가 바뀔 때까지 기다립니다. 적이 새로 보이면 두 대기 모두 멈춥니다.
새 캠페인에서는 추위나 연기 같은 주변 환경 때문에 다치면 어떤 대기든 멈추고 이유를 알립니다.
공격을 받거나 신관이 터지면 대기를 멈춥니다. **~~** 또는 **Esc**로 취소할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --replay '~5~' --save sunset-v021.json
cargo run --quiet --locked -- --load sunset-v021.json --replay '4'
cargo run --quiet --locked -- --campaign --season-days 14 --start-day 55 --start-hour 23 --replay 'y~6'
```

첫 명령은 20시 일몰에 시간 화면을 열고 저장합니다. 두 번째 명령은 다음 날 05시 28분 일출까지 기다립니다.
마지막 명령은 한 계절을 14일로 정하고 첫해 마지막 날 23시에 시작합니다. 대각선으로 1.41초 이동한 뒤 자정까지 대기하면 정확히 3,600초가 지나 이듬해 봄 1일이 됩니다.
`--start-day`는 첫해 봄 1일부터 경과한 날짜 수(0~65,535), `--start-hour`는 시작 시각(0~23), `--season-days`는 계절 길이(14~127일)입니다.
기본값은 각각 15, 8, 30입니다. 세 옵션은 새 캠페인에만 지정합니다.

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
물탑 내부에서는 **|**와 숫자판 방향을 누른 뒤 **G**로 레버를 조작하거나 **U**로 철망을 넘습니다.
**N**은 낙하 높이를 먼저 표시합니다. **.**으로 내려가면 다치거나 사망할 수 있습니다.
마지막 예제는 연구소 지하에서 출입증을 줍습니다. 지상에 올라오자마자 **!**로 달려 터렛이 쏘기 전에 사선을 벗어나세요.
북쪽 단말기에서 **|7C.**로 출입증을 쓰면 문이 열리고 터렛이 정지합니다.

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

## 자세를 바꾸고 작업 이어가기

**_**로 이동 메뉴를 엽니다. **U**로 서고 **C**로 웅크리거나 **L**로 엎드립니다. 낮은 자세는 이동이 느리고 소리가 작습니다.
숫자판 방향을 선택하고 **G**로 오르거나 **V**로 장애물을 뛰어넘으세요. **F**로 가구를 밀거나 **B**로 당깁니다.
가구를 계속 붙잡고 옮기려면 이동 메뉴 밖에서 **G**를 누르고 고르세요. 가구 쪽으로 걸으면 밀고, 반대쪽으로 걸으면 끕니다. 한 번 더 **G**를 누르면 놓습니다.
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
설치되지 않은 모드가 있으면 이름을 모두 밝히고 멈춥니다. 모드를 `data/mods`에 넣거나 `--mods`로 다른 목록을 고르세요. `--mods-dir`는 `data/mods`를 대신하므로 그 폴더는 `data/json` 옆에 있고 `bn`을 포함한 모든 모드가 들어 있어야 합니다.
0.209.0부터 새로 가져온 BN 월드에서는 바닥의 시체가 종류와 부패를 유지하고 때가 되면 일어납니다. 점화된 폭발물은 남은 시간대로 터집니다. 가스, 화염과 섬광 수류탄은 터지지 않습니다. 능력치는 100까지 받습니다. BN의 구역과 사기 항목도 가져옵니다.
아직 효과가 없는 모드 옵션은 시작하거나 재개할 때 표준 오류에 알립니다. 타일 창에는 나오지 않습니다.

Lua 5.4는 선택 기능이며 컴파일에 C 컴파일러가 필요합니다. 신뢰하는 스크립트만 `--lua-mods`로 직접 허용하세요.
재개할 때도 허용할 목록을 입력해야 합니다. 아래 SpeedyDex 예제에서는 민첩 14로 동쪽 한 걸음에 93 이동 포인트를 씁니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --dexterity 14 --lua-mods speedydex --replay d --save speed-v035.json
cargo run --quiet --locked --features lua -- --load speed-v035.json --lua-mods speedydex --replay ''
```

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

## 접이식 자전거 조립하기

첫 프레임과 공구를 준비한 뒤 **$ N**을 누르세요. 부품을 고르고 **W/A/S/D**로 옆의 빈 평지를 지정한 뒤 **.**으로 확정합니다.
**$ H**로 프레임을 연장하고 **$ I**로 부품을 장착합니다. 다른 부품을 쓰려면 **/** 뒤에 부품 ID를 입력하세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --profession mechanic --skill fabrication:2 --replay-file crates/crt/data/folding-bike.keys --save bike-v040.json
```

시드 42의 정비공이 기존 자전거에서 부품을 떼어 접이식 프레임 두 개를 만들고, 부품 여덟 개로 새 자전거를 조립합니다.
**$ Z**로 접고 **$ V**로 다시 펼친 뒤 주행하고 내려서 저장합니다. 접기 전에는 짐을 내리고 조명과 동력을 끄세요.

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

## Lua 훈련 로봇과 이발 도구

`--lua-training`을 지정하면 대피소 옆에 훈련 로봇 두 대가 나타납니다.
첫 명령에서 한 턴을 보내고, 저장한 뒤 한 턴 더 기다려 공격 간격을 확인하세요. 두 로봇이 각자의 재사용 시간을 기억합니다. 이전 실행의 Lua 메시지는 다시 출력되지 않습니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --lua-mods lua_special_attack_demo --lua-training --replay '.' --save robots-v043.json
cargo run --quiet --locked --features lua -- --load robots-v043.json --lua-mods lua_special_attack_demo --replay '.'
```

`change_hairstyle`을 승인하고 `survivor_hairtrimmer`나 `elec_hairtrimmer`를 휴대하면 **0 H**에서 도구를 선택할 수 있습니다.
**1**은 머리 모양, **2**는 색상입니다. 후보 번호를 고르고 **.**으로 확정하세요. 작업 도중 공격을 받아도 이미 바뀐 외형은 남습니다.

## 원본 의뢰 ID로 시작하기

`--quest-id`를 쓰면 원본 의뢰 단계와 의뢰인으로 캠페인을 시작합니다.
아래 예제는 소프트웨어를 구하는 의뢰의 수락 직전에 저장합니다. 이어서 **.**을 누르면 의뢰가 시작되고 발밑에 USB 드라이브 한 개가 놓입니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_SOFTWARE --replay '"a' --save usb-v044.json
cargo run --quiet --locked -- --load usb-v044.json --replay '.'
```

**" m**으로 목표를 확인하세요. 지급품을 챙겨 `quest_route`에 나온 동쪽 현장으로 이동합니다.
지정 단말 옆에서는 **" e .**으로 파일을 받고, 의뢰인에게 돌아와 **" c .**으로 보고하세요. 다른 빈 드라이브로는 완료할 수 없습니다.

## 병원에서 빠져나와 추격 확인하기

시드 42의 병원에서 왼쪽으로 두 번 움직여 계곡으로 빠져나갑니다. 세 턴을 기다린 뒤 저장하세요.
`tactics.pursuers`는 다른 지역에서 이쪽으로 다가오는 적의 수입니다. 일곱 턴 더 기다리면 병원에서 따라온 적을 확인할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --site hospital --seed 42 --replay 'aa...' --save pursuit-v045.json
cargo run --quiet --locked -- --load pursuit-v045.json --replay '.......'
```

붙잡혔을 때는 **@ G**로 빠져나오고 다시 이동하세요. 무술에 따라 무장을 해제하거나, 적을 기절시키거나, 여러 대상을 한꺼번에 공격할 수 있습니다.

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

## 얼음 연구소 지하 3층까지 내려가기

시드 0의 연구소에서 북쪽 계단을 따라 지하 2층에 도착하면 저장합니다. **[** 로 한 층 더 내려가고 **]** 로 다시 올라오세요.

```sh
cargo run --quiet --locked -- --campaign --scenario lab_chal --seed 0 --start-location sloc_ice_lab_stairs --replay 'wuwwwwwwwwwwwwwwwwww[' --save ice-v048.json
cargo run --quiet --locked -- --load ice-v048.json --replay 'nnnsnnnssnnnndd[' --save cold-v048.json
cargo run --quiet --locked -- --load cold-v048.json --replay ']'
```

`region.z`가 −2에서 −3으로 바뀌며 기온이 −27°C에서 −32°C로 떨어집니다. 복귀 지점은 지하 2층의 남동쪽 계단입니다.
열린 계단 너머로 소리가 전달되고 가까운 적이 따라올 수 있습니다.

## Lua 직업 선택 중에 저장하기

신뢰하는 스크립트에만 실행을 허용하세요. 아래 예제는 구형 모드 목록에서 `rpg_system`을 선택해 직업 선택 화면에서 저장합니다.
다음 명령에서 같은 모드를 다시 승인하고 첫 번째 직업인 전사를 고릅니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.1.' --save class-v049.json
cargo run --quiet --locked --features lua -- --load class-v049.json --lua-mods rpg_system --replay '1.'
```

`lua_rpg.class`가 `RPG_WARRIOR`가 됩니다. 시작 또는 재개 직후의 `lua_messages`는 그때 실행된 스크립트의 출력입니다.
다른 모드에서도 **0**을 누르고 **U**로 소지한 장치를 확인할 수 있습니다.

## 알파 계열의 임계점 넘기

`--mutation-kit`으로 주사기와 시험관 26개를 받습니다. **0 D**로 주사제를 고르고 **.** 으로 확정합니다.
시드 42에서는 알파 혈청을 세 번 사용한 뒤 네 번째 시험관을 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --mutation-kit --replay '0d.0d.0d.0d' --save alpha-v050.json
cargo run --quiet --locked -- --load alpha-v050.json --replay '.0dk'
```

재개 후 한 번 더 주사하면 `powers.progression.threshold`가 `ALPHA` 1단계로 바뀝니다. **0 D K**는 정화제를 가리킵니다.
사용한 시험관은 빈 채로 남습니다.

## 거미줄을 만들고 유지 비용 확인하기

**0 A**에서 `WEB_WEAVER`를 켜고 **~ 1**로 1분을 기다립니다. `powers_menu.upkeep_in`은 다음 비용이 발생할 때까지 남은 이동 점수입니다.
아래 예제에서 4,000점은 40초입니다.

```sh
cargo run --quiet --locked -- --campaign --mutation-kit --active-mutation WEB_WEAVER --replay '0a.~10a' --save web-v051.json
cargo run --quiet --locked -- --load web-v051.json --replay '0~10a'
```

다시 1분이 지나면 갈증이 8에서 16으로 늘고 다음 비용까지 80초가 남습니다. **.** 으로 능력을 끌 수 있습니다.

## 복싱 기술을 고르면서 자세 효과 확인하기

복싱 교본을 읽고 **@ S**에서 복싱 자세를 고릅니다. 아래 예제는 **@ T**에서 두 번째 항목을 입력한 시점에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --melee 5 --shelter-item manual_boxing --replay 'w@m.@s2.@t2' --save cross-v052.json
cargo run --quiet --locked -- --load cross-v052.json --replay '.'
```

첫 결과의 `tactics.buffs`에는 복싱 자세의 기본 효과가 하나 있습니다. 다시 불러와 **.** 으로 크로스를 확정해도 경과 이동 점수는 60,100으로 같습니다.

## 필요 없는 변이 하나만 정화하기

`--smart-purifier`로 선택 정화 주사제를 한 개 받습니다. 알파 혈청을 투여한 뒤 **0 Y**에서 두 번째 항목인 `WEAKSTOMACH`을 가리킨 채 저장합니다. 직접 플레이할 때는 **P**로 저장하고 **Esc**로 선택을 취소합니다. 기존 `0p` 리플레이도 실행할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --mutation-kit --smart-purifier --replay '0d.0y2' --save select-v053.json
cargo run --quiet --locked -- --load select-v053.json --replay '.'
```

다시 불러와 **.** 으로 확정하면 `QUICK`은 남고 빈 주사기는 두 개가 됩니다. 시드 42에서 두 차례의 주사에 총 498점을 씁니다.

## 긴 지팡이의 공격 방식 고르기

지팡이를 들고 **@ W**를 열면 자동 선택과 거리별 공격이 나옵니다. 아래 예제는 세 번째 항목을 입력한 상태로 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --shelter-item q_staff --replay 'w;12e@w3' --save staff-v054.json
cargo run --quiet --locked -- --load staff-v054.json --replay '.'
```

**.** 으로 확정하면 `equipment.weapon_attacks.selected`가 `BASH_REACH`로 바뀝니다. 선택에는 시간이 들지 않습니다. **@ W 1 .** 로 자동 선택으로 돌아갑니다.

## 저장된 불과 연기 확인하기

아래 예제는 북쪽 두 칸과 동쪽 한 칸에 불과 연기가 함께 있는 월드에서 실행했습니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/station/#Q1JUIEV4cGxvcmVy.sav' --replay 'w' --save smoke-v055.json
cargo run --quiet --locked -- --load smoke-v055.json --replay 'wd'
```

칸의 세기는 `fields`, 경과 시간은 `field_ages`에 나옵니다. 예제에 쓰인 지점에는 세기 2의 불과 세기 1의 연기가 있고 축전지에는 734kJ가 남아 있습니다. `bn_import.world.stored_kj`는 가져온 시점의 총량입니다. `grid.stored_kj`는 현재 위치와 연결된 축전지의 잔량만 셉니다.

## BN에서 쓰던 계단으로 지하에 내려가기

생존자가 계단 위에 있고 반대편 층도 저장된 BN 월드를 사용하세요. **[** 로 내려간 뒤 지하에서 저장하고 **]** 로 돌아옵니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/stairs/#Q1JUIEV4cGxvcmVy.sav' --replay '[' --save stairs-v056.json
cargo run --quiet --locked -- --load stairs-v056.json --replay ']'
```

예제 월드의 지하 계단은 지상 입구보다 동쪽으로 한 칸 떨어져 있습니다. `bn_import.current_position`은 지하에 내려가면 `[2401,2400,-1]`, 돌아오면 `[2400,2400,0]`이 됩니다.

## 스크롤로 고양이를 불러오기

북쪽 선반에서 고양이 소환 스크롤을 집고 **0 M**으로 배웁니다. 시드 42에서는 첫 두 번의 시전이 실패합니다. 세 번째 시전을 확정하기 전에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --shelter-item spell_scroll_summon_cats --replay 'w0m.0s.0s.0s' --save cat-v057.json
cargo run --quiet --locked -- --load cat-v057.json --replay '.'
```

재개해 **.** 을 누르면 우호적인 고양이 한 마리가 소환되고 마나는 735가 남습니다. `powers.magic.arcana.summons`에서 고양이의 식별자와 소환 종료 시각을 확인할 수 있습니다.

## 등각 타일로 길 찾기

```sh
cargo run --release --locked --features graphics -- --graphics --campaign --seed 42
```

기본 설정에서 **F6**을 세 번 누르면 `HitButton_iso`로 바뀝니다. 동쪽은 화면 오른쪽 위, 남쪽은 오른쪽 아래입니다.
목적지를 한 번 클릭해 경로를 확인하고 두 번 클릭해 이동하세요. **F5**는 카메라 고정과 추적을 전환합니다. 설정은 다음 실행에도 남습니다.

## 못판을 찾아 해체하기

아래 예제는 생존자 바로 동쪽에 못판이 있는 BN 저장을 사용합니다. **| 6**으로 동쪽 칸을 조사하고 **Y**로 해체 확인 화면을 엽니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/trap/test.sav' --seed 8 --replay '|6y' --save disarm-v059.json
cargo run --quiet --locked -- --load disarm-v059.json --replay '.'
```

해체를 준비하는 동안에는 시간이 흐르지 않습니다. **.** 으로 확정하면 100점을 쓰고 못판 한 개를 회수합니다. `traps.last`에서 결과와 회수 수량을 확인하세요.

## 주변과 몸의 방사선량 측정하기

**#** 으로 날씨 화면을 열고 **G**로 발밑, **S**로 몸과 소지품을 측정합니다. **B**는 체내 선량계를 사용하고 **#** 은 화면을 닫습니다.

```sh
cargo run --quiet --locked -- --campaign --profession hazmat_unit --hazard fd_nuke_gas:2 --replay '..'
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/radiation/#Q1JUIEV4cGxvcmVy.sav' --replay '#g' --save meter-v060.json
cargo run --quiet --locked -- --load meter-v060.json --replay 'sb#'
```

첫 예제에서는 방호복을 입은 대원이 핵가스에 노출됩니다. 다음 두 줄은 휴대 측정기와 체내 선량계가 있는 BN 캐릭터용입니다. 저장할 때 열어 둔 날씨 화면에서 바로 측정을 이어갈 수 있습니다.

## 체내 발전기 돌리기

`--implant-kit`의 전지에서 **0 F**로 일곱 회분을 옮기고 **0 B**로 발전기를 켭니다. 전원을 켠 직후에는 체내 저장 전력이 0J입니다.

```sh
cargo run --quiet --locked -- --campaign --implant-kit --replay '0f*7.0b.' --save implant-v061.json
cargo run --quiet --locked -- --load implant-v061.json --replay '...0b'
```

다시 불러와 3초를 기다리면 첫 1초는 예열에 쓰입니다. 나머지 2초 동안 2,000J를 얻고 체내 연료 다섯 회분이 남습니다.

## 저장한 인물의 남은 회복 시간 확인하기

첫 명령은 가져온 직후, 두 번째 명령은 한 번 기다린 뒤의 상태를 표시합니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/wounds/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save wounds-v062.json
cargo run --quiet --locked -- --load wounds-v062.json --replay '.'
```

`injuries.parts.arm_l.bleed_seconds`는 왼팔의 남은 출혈 시간입니다. 예제 인물은 넘어진 상태에서 2초를 써서 출혈 시간이 123초에서 121초로 줄어듭니다.

## 총성이 무리를 부르는지 비교하기

새 캠페인에서 `--wandering-hordes`를 지정하면 지역 밖의 무리도 소리를 좇아 움직입니다. 기본 설정에서는 꺼져 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --wandering-hordes --ranged-kit glock_19 --replay '~3'
cargo run --quiet --locked -- --campaign --seed 42 --wandering-hordes --ranged-kit glock_19 --replay ':*6.~3' --save noise-v063.json
cargo run --quiet --locked -- --load noise-v063.json --replay '~3'
```

같은 시드에서 첫 번째는 한 시간 조용히 기다리고, 두 번째는 동쪽으로 권총 한 발을 쏜 뒤 같은 시간 동안 기다립니다. 두 번째 결과의 `hordes`에는 남쪽 `[0,1]`에서 들려온 소문이 표시됩니다. 한 시간 더 기다리면 유입이 이어집니다.

새 캠페인에서는 도시 아래 하수도와 간선 도로 아래 지하철에도 무리가 돌아다닙니다. 같은 층의 소리를 따라가고, 그 층에 있을 때 나타납니다. 지역 지도에는 표시되지 않습니다.

## 주민의 여러 의뢰 중 하나를 완료하기

이 예에서는 부관 배지를 들고 있으며 같은 주민에게 진행 중인 의뢰 둘과 새 제안 하나가 있습니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/badge/#Q1JUIEV4cGxvcmVy.sav' --replay '."n' --save badge-v064.json
cargo run --quiet --locked -- --load badge-v064.json --replay 'c.'
```

**"** 로 대화를 열고 **N**으로 다음 의뢰를 봅니다. 선택한 배지 의뢰를 **C**와 **.** 으로 완료하면 주민의 외상 장부가 갱신됩니다. 다른 의뢰는 진행 중으로 남습니다.

## 마나 결정과 피로 효과 확인하기

`--magical-nights`로 시작해 두루마리를 주운 뒤 **0 M**으로 주문을 배웁니다. 아래 예제는 첫 시전에 실패한 뒤 두 번째 시전 직전에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --freeform --intelligence 20 --shelter-item spell_scroll_crystallize_mana --replay 'w0m.0s.0s' --save crystal-v065.json
cargo run --quiet --locked -- --load crystal-v065.json --replay '.'
```

시전을 확정하면 소지품에 `crystallized_mana` 한 회분이 생깁니다. `powers.magic.effects`에는 `mana_fatigue`가 60초 동안 남습니다.

## 연결된 배터리의 잔량 확인하기

`demo/circuit/` 예제에서는 서쪽 건물과 지하가 배선으로 연결되어 있습니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/circuit/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save grid-v066.json
cargo run --quiet --locked -- --load grid-v066.json --replay '.|w*4'
```

첫 결과의 `network.members`에는 연결된 세 구역이 나옵니다. **| W**로 배선 메뉴를 열어 `*4`로 서쪽을 고르면 현재 연결 상태를 확인할 수 있습니다. 전선이 이어지지 않은 북쪽 배터리는 합계에서 빠집니다.

## 눈보라 속에서 방한화의 효과 보기

겨울 새벽에 방한화 한 켤레를 챙겨 **; 12 E**로 신습니다. **~ 2**로 5분을 기다리고 **#** 로 날씨와 체온을 봅니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --start-day 95 --start-hour 2 --shelter-item boots_winter --replay 'w;12e~2#' --save boots-v067.json
cargo run --quiet --locked -- --load boots-v067.json --replay '#~2#'
```

예제에서는 지붕 아래에서 양발은 37.96°C, 맨손은 35.98°C입니다. 다시 5분을 기다린 뒤 `exposure.parts`에서 부위별 온도와 젖은 정도를 비교하세요.

## 자전거 바퀴가 못판을 밟았을 때

`demo/wheel/test.sav`는 자전거의 앞바퀴가 다음 칸에서 못판을 밟도록 배치한 BN 월드의 예입니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/wheel/test.sav' --seed 8 --replay '$b$ew' --save wheel-v068.json
cargo run --quiet --locked -- --load wheel-v068.json --replay ''
```

탑승해 동쪽으로 한 칸 진행하면 바퀴의 내구도가 40에서 0으로 떨어지고 자전거가 멈춥니다. 재개한 뒤 `wheel_hit`와 `vehicles`에서 바퀴와 짐을 확인하세요.

## 밀봉된 우유를 열고 다시 저장하기

`demo/pantry/`의 BN 월드에는 상한 사과와 병에 든 우유, 밀봉 우유가 있습니다. 첫 결과에서 `item_instances`의 `jar_glass_sealed` 번호를 찾으세요. 이 예제의 번호는 11입니다.

```sh
cargo run --quiet --locked --features bn-sqlite -- --import-bn-world 'demo/pantry/#Q1JUIEV4cGxvcmVy.sav' --replay '' --save milk-v069.json
cargo run --quiet --locked -- --load milk-v069.json --replay '.;11!'
```

우유를 한 번 마시면 밀봉 용기가 일반 유리병으로 바뀝니다. 병과 우유의 개별 번호는 각각 그대로이고 우유 한 회분이 남습니다.

## 카포에라 쓸어차기 조건 확인하기

피난소에서 교본을 챙기고 칼을 수납한 뒤 카포에라를 익힙니다. 한 걸음 이동하면 300 이동력 동안 쓸어차기를 쓸 수 있습니다. 예제는 기술 번호를 입력한 직후에 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --freeform --skill unarmed:5 --shelter-item manual_capoeira --replay 'w;21e@m.@s2.s@t3' --save sweep-v070.json
cargo run --quiet --locked -- --load sweep-v070.json --replay '....' --save wait-v070.json
cargo run --quiet --locked -- --load wait-v070.json --replay 'w@t'
```

첫 재개에서 선택을 확정하고 세 번 기다리면 효과가 끝납니다. 선택한 기술은 그대로 남습니다. 한 걸음 이동해 **@ T**를 열면 다시 활성화됩니다.

## 순간이동 앵커 설치하기

`--lua-mods`에 허용할 모드만 지정합니다. 아래 예에서는 순간이동과 부활 모드를 허용합니다. **0 U**에서 진열대의 첫 번째 앵커를 선택하고 재개한 뒤 현재 칸에 설치합니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --seed 42 --lua-mods teleportation_tech,resurrection_tech --shelter-item teleporter_anchor_undeployed --replay '0u1' --save anchor-v071.json
cargo run --quiet --locked --features lua -- --load anchor-v071.json --lua-mods teleportation_tech,resurrection_tech --replay '.'
```

다른 지역이나 층에서도 조종기로 이 앵커를 찾을 수 있습니다. 기본 설정에서 충전소는 시간당 1씩 충전되며 같은 구역의 전력망에서 1,000kJ씩 추가로 충전할 수 있습니다. 이동하려면 충전량이 이동 거리보다 커야 합니다.

## 정찰병의 승급 조건 확인하기

원본 `rpg_system`은 비활성 모드입니다. **0 U**로 직업 메뉴를 열어 정찰병을 선택한 뒤 관리 화면으로 돌아갑니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.1.4.0u1.1.' --save scout-v072.json
cargo run --quiet --locked --features lua -- --load scout-v072.json --lua-mods rpg_system --replay '1.'
```

레인저와 장인의 요구 조건이 표시됩니다. 이 예제에서는 레벨이 부족해 레인저가 될 수 없습니다. 거절된 선택에는 시간이 들지 않습니다. 세 번째 항목으로 직업을 포기하면 72시간 동안 약해집니다.

## 못판을 설치한 뒤 해체하기

북쪽 진열대에서 못판 두 개를 줍습니다. **| 2 O**로 남쪽 칸의 설치 도구를 열고 **J**로 두 번째 못판을 고릅니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item board_trap --replay 'w|2oj' --save board-v073.json
cargo run --quiet --locked -- --load board-v073.json --replay '.|2y.'
```

**.** 으로 설치한 뒤 **| 2 Y .** 으로 해체합니다. 350 이동력이 지나고 남쪽 칸에는 회수한 못판이 남습니다. 설치나 해체 메뉴에서 **5**로 발밑을 지정할 수도 있습니다.

## 카포에라 기술을 자동으로 고르기

교본을 읽고 이동한 뒤 **@ T K**로 자동 선택 행을 가리킵니다. **.** 으로 확정한 뒤 적에게 다가갑니다.

```sh
cargo run --quiet --locked -- --campaign --freeform --skill unarmed:5 --shelter-item manual_capoeira --replay 'w;21e@m.@s2.s@tk' --save auto-v074.json
cargo run --quiet --locked -- --load auto-v074.json --replay '.g>>'
```

재개 후 공격 결과의 `combat_report.attacks`에서 선택된 기술을 볼 수 있습니다. **@ T 1 .** 으로 기본 공격을 선택하면 자동 선택이 꺼집니다.

## 산성 액체 위에서 부식 확인하기

산성 액체 위에서 한 턴을 기다린 뒤 **#**으로 날씨 화면을 엽니다. 예제에서는 왼발과 오른발에 각각 2초의 부식이 남습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --hazard fd_acid:1 --replay '.#' --save acid-v075.json
cargo run --quiet --locked -- --load acid-v075.json --replay '#.#'
```

재개한 뒤 **#**으로 화면을 닫고 한 번 더 기다립니다. 다시 **#**을 누르면 두 발의 부식 시간이 각각 3초로 늘어납니다. 명령행 결과에서는 `field_exposure`와 `corrosion`을 확인하세요.

## 해치에서 아군 맨핵 꺼내기

아래 예제는 동쪽에 맨핵 해치를 설치할 수 있는 BN 저장을 사용합니다. **| 6 O**로 동쪽을 지정한 채 저장합니다.

```sh
cargo run --quiet --locked --features bn-sqlite,lua -- --import-bn-world 'demo/hatch/test.sav' --seed 8 --lua-mods bn --replay '|6o' --save hatch-v076.json
cargo run --quiet --locked --features lua -- --load hatch-v076.json --lua-mods bn --replay '.d'
```

재개한 뒤 **.** 으로 설치를 확정하고 **D**로 동쪽에 들어갑니다. 해치가 사라지고 가까운 빈 칸에 아군 맨핵이 나옵니다. 신뢰하는 데이터에만 `--lua-mods bn`을 사용하세요. 다시 열 때도 같은 승인이 필요합니다.

## 마법사의 마나 상한 비교하기

`--magical-nights`로 마법을 켜고 `rpg_system`의 직업 메뉴에서 마법사를 고릅니다. `powers.magic`에 마나 1,000과 상한 2,000이 표시됩니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --magical-nights --lua-mods rpg_system --replay '0u1.1.2.' --save mage-v077.json
cargo run --quiet --locked --features lua -- --load mage-v077.json --lua-mods rpg_system --replay '0u1.1.3.'
```

재개한 뒤 직업을 포기하면 남은 마나와 상한이 모두 600이 됩니다. 직업을 선택해도 늘어난 최대치만큼 마나가 즉시 채워지지는 않습니다.

## 첫 특성을 선택하고 초기화하기

처음에는 특성 한 개를 고를 수 있고 5레벨마다 한 칸이 더 열립니다. 아래 예제는 **0 U**에서 단말기를 열고 8번 `Efficient Metabolism`을 고릅니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.2.8.' --save trait-v078.json
cargo run --quiet --locked --features lua -- --load trait-v078.json --lua-mods rpg_system --replay '0u1.2.28.'
```

재개하면 28번으로 모든 특성을 초기화합니다. 빈 한 칸을 다시 쓸 수 있지만 72시간 동안 `damaged_soul`의 영향을 받습니다. 목록을 구경하거나 조건에 맞지 않는 항목을 고르면 시간이 지나지 않습니다.

## 순간이동 조종기의 충전 설정 바꾸기

**0 U**로 조종기를 열고 6번 설정에서 시간당 자연 충전량을 선택합니다. 아래 예제는 배율을 고르기 직전에 저장합니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --seed 42 --lua-mods teleportation_tech --shelter-item teleporter_controller --replay '0u1.6.1.' --save rates-v079.json
cargo run --quiet --locked --features lua -- --load rates-v079.json --lua-mods teleportation_tech --replay '3.0u1.6.2.2.0u1.5.'
```

재개하면 자연 충전량을 두 배로, 전력망 단가를 절반으로 바꿉니다. 5번 안내에 시간당 2회분과 회당 500kJ가 표시됩니다. **J**와 **K**로 본문을 읽고 **.** 으로 닫습니다. 4번은 같은 구역의 충전소나 앵커를 회수합니다.

## 겨울 피난소에서 사과 보관하기

겨울에 시작해 5분 기다리고 주변 물품에서 사과를 찾습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --start-day 105 --replay '~2,/apple.' --save cold-v080.json
cargo run --quiet --locked -- --load cold-v080.json --replay '!'
```

`item_instances`의 16번 사과는 영하 19도에서 부패가 멈춥니다. `food.temperature.rot_per_hour`는 0이고 남은 시간은 `null`입니다. 재개한 뒤 **!** 로 먹으면 위에 95kcal가 들어갑니다.

## RPG 레벨 보정 바꾸기

**0 U**로 단말기를 열고 도움말에서 레벨 보정 메뉴를 고릅니다. 첫 명령은 100%가 선택된 화면을 저장합니다.

```sh
cargo run --quiet --locked --features lua -- --campaign --include-obsolete --lua-mods rpg_system --replay '0u1.3.2.' --save scale-v081.json
cargo run --quiet --locked --features lua -- --load scale-v081.json --lua-mods rpg_system --replay '2.0u1.3.2.' --save half-v081.json
cargo run --quiet --locked --features lua -- --load half-v081.json --lua-mods rpg_system --replay '1.'
```

재개해 50%로 낮추면 `lua_rpg.level_scaling`이 50이 되고 체크 표시가 두 번째 줄로 이동합니다. 다음에는 0%로 낮춥니다. 변경할 때마다 이동력 100을 씁니다. 경험치, 이미 선택한 직업과 특성은 유지됩니다.

## 우물에서 물을 긷고 정수하기

시드 24에서 58번 병의 물을 한 잔 마시고 서쪽 펌프에서 다시 채웁니다. 거점 메뉴의 **F**는 물을 긷기 전에 오염 확률과 소요 시간을 표시합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 24 --shelter-item pur_tablets --replay 'aeddvawssssssssssssss;58!|4f.;58' --save pump-v082.json
cargo run --quiet --locked -- --load pump-v082.json --replay 'y' --save clean-v082.json
```

첫 명령은 오염도 4인 물 두 잔이 담긴 병을 선택한 채 저장합니다. 재개한 뒤 물품 화면에서 **Y**를 누르면 12번 묶음에서 정수제 한 알과 이동력 207을 씁니다. 59번 액체 500ml가 깨끗한 물로 바뀝니다. `water_clean` 제작법으로 끓일 수도 있습니다.

## 중단된 수리를 마치고 옷 분해하기

가까운 물건은 **,**, 소지품은 **;**에서 선택한 뒤 **M**으로 수리합니다. 첫 명령에서 위협이 다가오면 2번 방망이의 수리가 중단됩니다. 같은 장소에서 같은 도구와 방망이로 남은 작업을 마치세요.

```sh
cargo run --quiet --locked -- --campaign --weapon-wear always --replay 'aeddva ssssssswwwwww;2m' --save bench-v083.json
cargo run --quiet --locked -- --load bench-v083.json --replay ';2m;2m;2m'
cargo run --quiet --locked -- --campaign --replay '+/loincloth..' --save cloth-v083.json
cargo run --quiet --locked -- --load cloth-v083.json --replay ',100z'
```

수리에 필요한 이동력 1,000 중 처음 94만 쓴 상태로 저장됩니다. 이어서 세 번 더 작업하면 키트 충전량이 50에서 45로 줄고 방망이 손상은 2로 유지됩니다. 이때 나무 조각은 쓰지 않습니다. 다음 예제에서 만든 옷은 `craft_report.produced`의 100번입니다. **Z**로 분해하면 천 조각 네 개가 각각 새 번호로 돌아옵니다.

## 거미줄에서 벗어나기

시드 9에서 강도 3인 거미줄에 걸린 상태로 시작합니다. **.**으로 한 번 벗어나려 한 뒤 **@**로 전술 화면을 열고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 9 --hazard fd_web:3 --replay '.@' --save silk-v084.json
cargo run --quiet --locked -- --load silk-v084.json --replay 'g'
```

처음에는 거미줄이 바닥에서 사라지고 속도가 30 낮아집니다. 이동력 143을 쓴 뒤에도 몸에 거미줄이 남아 있습니다. 재개한 뒤 **G**로 벗어나면 총 286을 쓴 상태로 같은 칸에 서 있습니다.

## 실명과 거미줄이 남은 생존자 불러오기

앞에서 생성한 `demo/effects/test.sav`에 거미줄에 걸린 생존자와 좀비가 있습니다. 이동력 200만큼 실명한 상태로 시작합니다.

```sh
cargo run --quiet --locked -- --import-bn-world 'demo/effects/test.sav' --seed 9 --replay '' --save effects-v085.json
cargo run --quiet --locked -- --load effects-v085.json --replay '.' --save blink-v085.json
cargo run --quiet --locked -- --load blink-v085.json --replay '.'
```

한 번 기다리면 생존자는 거미줄을 벗어나고 실명은 46만큼 남습니다. 다시 불러와 한 번 더 기다리면 제자리에서 시야가 돌아옵니다. 옆 좀비는 여전히 거미줄에 묶여 있습니다. **@**에서 남은 실명과 투명화 시간을 확인하세요.

## 푸드트럭에 사과 싣기

앞에서 생성한 `demo/food_truck/test.sav`에서 시작합니다. **$**로 차량 화면을 열고 **K**로 냉동고를 켭니다. **O**로 물건을 고르고 **<** 또는 **>**로 적재칸을 바꿀 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world 'demo/food_truck/test.sav' --seed 42 --replay '$k$o1>>' --save cooler-v086.json
cargo run --quiet --locked -- --load cooler-v086.json --replay '.~2$t' --save cargo-v086.json
cargo run --quiet --locked -- --load cargo-v086.json --replay 'gk$y'
```

첫 명령은 두 번째 적재칸을 선택한 채 저장합니다. 다시 불러와 사과를 싣고 5분 뒤 **T**로 꺼내기 목록을 엽니다. 일반 바구니의 사과는 171초, 냉장고에서는 62초만큼 부패했습니다. 냉동고의 사과는 그대로입니다. 마지막 명령은 **G**로 돌아가 **K**와 **Y**로 냉동고와 냉장고를 끕니다.

## 옷 한 벌만 몸에 맞추기

**,** 또는 **;**로 물품 목록을 열고 옷 번호를 고릅니다. **M**은 손상이 있으면 수선하고, 치수를 조절할 수 있으면 맞추고, 그다음 보강을 시도합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 61 --shelter-item loincloth --replay ',12' --save sewing-v087.json
cargo run --quiet --locked -- --load sewing-v087.json --replay 'm' --save fitted-v087.json
cargo run --quiet --locked -- --load fitted-v087.json --replay ''
```

시드 61에서는 천 조각 하나와 실 한 번 분량을 써서 12번 옷만 맞춥니다. 13번 옷은 원래 치수를 유지합니다. 새로 만든 일반 맞춤형 의류는 이미 몸에 맞으므로 손상되지 않았다면 바로 보강할 수 있습니다.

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

## 거미줄에 걸린 동료 살피기

**"**로 대화 상대를 고르거나 **@**로 위협을 확인하면 동료의 얽힘 강도가 보입니다. 동료가 빠져나올 때까지 가까이서 기다리세요. 거미줄을 밟은 동료는 벗어나려고 이동력을 쓰지만 제자리에 서서 적을 공격할 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/residents/test.sav --seed 2 --replay '..' --save neighbor-v093.json
cargo run --quiet --locked -- --load neighbor-v093.json --replay '..'
```

시드 2의 예제에서 동료는 두 번 기다린 뒤에도 강도 3의 거미줄에 묶여 있습니다. 세 번째에 벗어나고 네 번째에 동쪽으로 한 칸 움직입니다. 옆에 있는 경비원은 거미줄에 면역입니다.

## 냉장고 한 대만 켜기

차량에서 **$ J**를 누르고 냉장 부품의 순번을 입력합니다. **.**으로 선택한 부품만 켜거나 끕니다. **Y**는 모든 냉장고, **K**는 모든 냉동고를 한꺼번에 전환합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/coolers/test.sav --seed 42 --replay '$j3' --save truck-v090.json
cargo run --quiet --locked -- --load truck-v090.json --replay '.$j1.~2$j'
```

첫 명령은 세 번째 장치를 고른 채 저장합니다. 이어서 그 장치를 켜고 첫 번째 장치를 끈 뒤 5분을 기다립니다. 작동 중인 부품 번호는 JSON 기준 8과 10이고 전지에는 77,320J가 남습니다.

## 작은 체격에 맞춰 옷 줄이기

앞에서 생성한 `demo/tailor.sav`를 사용합니다.

**;**에서 입고 있는 14번 후드티를 골라 **M**으로 수선합니다. 한 번은 몸에 맞추고 다시 한 번은 크기를 줄입니다.

```sh
cargo run --quiet --locked -- --import-bn demo/tailor.sav --seed 388 --replay ';14m' --save tailor-v091.json
cargo run --quiet --locked -- --load tailor-v091.json --replay ';14m'
```

후드티의 부담이 24에서 12로, 다시 6으로 줄어듭니다. 매번 이동력 1,000과 재봉 도구 1회분을 씁니다. 두 번째 수선 결과는 `downsized`입니다.

## 고기를 익힌 뒤 신선도 확인하기

대피소에서 생고기를 익히다 10분 뒤 저장합니다. 이어서 **+ >**로 남은 5분을 마칩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay '+/meat_cooked..' --save kitchen-v092.json
cargo run --quiet --locked -- --load kitchen-v092.json --replay '+>'
```

`item_instances`에서 남은 생고기 35번의 부패량은 279초, 익힌 고기 100번은 558초입니다. 익힌 고기의 보존 기간이 두 배라서 두 고기는 같은 비율만큼 상했습니다.

## 시체의 부패와 부활 확인하기

시드 42에서 부패한 좀비를 처치하고 **@ C**로 시체 목록을 엽니다. 옆에 있는 시체를 **X**로 짓이기면 부활을 막을 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay 'aeddvag>>>>>>>@c' --save body-v093.json
cargo run --quiet --locked -- --load body-v093.json --replay 'x..@c'
```

처음에는 `tactics.corpses[0].revive_at`에 부활 예정 시각이 있습니다. 다시 불러와 시체를 짓이기고 두 번 기다리면 부활 시각은 `null`이고 실온 기준 부패량인 `age_seconds`는 1초입니다. 부패량은 시체가 있는 칸의 온도에 따라 달라집니다.

## 권총에 조준기 달기

**;**로 소지품을 열고 부착물 번호를 입력한 뒤 **G**를 누릅니다. 분리할 때는 주무기를 고르고 **G**로 장착 목록을 엽니다. 부착물을 선택하고 다시 **G**를 누르세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit glock_19 --shelter-item red_dot_sight --replay ':w;12g' --save optics-v094.json
cargo run --quiet --locked -- --load optics-v094.json --replay ';14g12g'
cargo run --quiet --locked -- --ranged --item-info red_dot_sight
```

14번 권총에 12번 조준기를 달면 조준 분산이 30에서 26으로 줄어듭니다. 재개한 뒤 조준기를 떼면 다시 30이 됩니다. 15번 탄창에는 15발이 그대로 남습니다.

## 구충제와 항생제 복용하기

예제 생존자는 왼팔에 물린 상처가 있고 기생충과 식중독을 앓고 있습니다. **]**로 한 층을 올라가 2번 구충제를 선택한 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/illness/test.sav --seed 42 --replay '];2' --save clinic-v095.json
cargo run --quiet --locked -- --load clinic-v095.json --replay '!;3![i'
```

다시 불러와 **!**로 구충제를 먹고 3번 강한 항생제를 복용합니다. 아래층에 돌아와 **I**로 상태를 확인하세요. 두 약은 한 회분씩 남고 기생충은 사라집니다. 식중독은 16초 남았습니다.

## 우옌에게 붕대를 전달하고 다음 의뢰 받기

BN 저장 예제를 만든 뒤 우옌에게 말을 겁니다. 첫 명령은 붕대 전달을 확인하기 직전에 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/followup/test.sav --seed 42 --replay '"c' --save uyen-v096.json
cargo run --quiet --locked -- --load uyen-v096.json --replay '."na.'
cargo run --quiet --locked -- --mission-info MISSION_REFUGEE_Uyen_2
```

재개한 뒤 **.**으로 전달을 확정하고 다시 말을 겁니다. **N**으로 후속 의뢰를 골라 **A**와 **.**으로 수락합니다. 첫 의뢰의 번호는 7로 유지되고 피난민 만족도는 5에서 6이 됩니다.

## 지팡이를 든 채 발차기 자세로 전환하기

**@S**로 유파를 고릅니다. 시드 42에서는 12번 지팡이를 들고 두 번째 공격을 선택한 뒤 발차기 자세를 취할 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item q_staff --replay 'w;12e@w2.@s2.@w' --save kicks-v097.json
cargo run --quiet --locked -- --load kicks-v097.json --replay 's1.'
```

인접 공격의 예상 피해가 10에서 3으로 줄어듭니다. 다시 불러와 유파를 해제하면 10으로 돌아옵니다. 무기를 놓지 않아도 처음 선택한 지팡이 공격이 유지됩니다.

## 말을 타고 거미줄 빠져나가기

**_6M**으로 동쪽의 말에 올라탄 뒤 동쪽으로 한 칸 갑니다. 말이 거미줄에 걸린 상태로 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mounts/test.sav --seed 42 --replay '_6md' --save ride-v098.json
cargo run --quiet --locked -- --load ride-v098.json --replay '@gd_2d'
```

**@G**로 거미줄을 벗어난 다음 한 칸 더 갑니다. **_2D**로 남쪽에 내리면 말은 (51,48)에 남고 생존자는 (51,49)에 섭니다. 쓴 시간은 모두 1.96초입니다.

## 흡입기를 전달하고 보상 확인하기

**"**로 주민 화면을 열고 **A**와 **.**으로 의뢰를 수락합니다. 첫 명령은 수락 직후를 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a.' --save inhaler-v099.json
cargo run --quiet --locked -- --load inhaler-v099.json --replay '"c.' --save inhaler-v099.json
```

다시 말을 걸어 **C**와 **.**으로 흡입기를 건넵니다. 의뢰인은 다시 소리를 조사하러 다니고 거래에 쓸 수 있는 신용은 150,000센트가 됩니다. 같은 의뢰를 다시 보고해도 보상을 더 받을 수 없습니다.

## 소총에 양각대 달기

**;**에서 12번 양각대를 골라 **G**로 장착합니다. 장전한 소총을 든 채로 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit ar15 --shelter-item bipod --replay ':w;12g' --save bipod-v100.json
cargo run --quiet --locked -- --load bipod-v100.json --replay '_l'
```

다시 불러와 **_L**로 엎드리면 양각대를 받칠 수 있습니다. 한 발을 쐈을 때의 예상 반동이 750에서 250으로 줄어듭니다. 탄창에 든 .223 탄약 30발은 그대로입니다.

## 항독제가 다 떨어지기 전에 마비독 확인하기

**]**로 위층에 올라가 **@E**로 효과 목록을 엽니다. 세 번째 효과를 선택하는 도중 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/modifiers/test.sav --seed 42 --replay ']@e3' --save poison-v101.json
cargo run --quiet --locked -- --load poison-v101.json --replay '@..[@e'
```

처음에는 항독제가 마비독의 속도 감소량을 30에서 18로 줄여 줍니다. 다시 불러온 뒤 목록을 닫고 두 번 기다렸다가 아래층으로 돌아갑니다. 항독제가 끝나고 아드레날린 후유증이 시작되면 속도가 102에서 60으로, 운반 한도가 53kg에서 37kg으로 떨어집니다.

## 복합 감염 치료하고 사과 먹기

예제 생존자는 기생충 네 종류에 감염된 상태입니다. 한 턴 기다리면 갈증이 30에서 31로 오릅니다. **;2**로 구충제를 고른 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/parasites/test.sav --seed 42 --replay '.;2' --save parasites-v102.json
cargo run --quiet --locked -- --load parasites-v102.json --replay '!;3!'
```

다시 불러와 **!**로 약을 한 회분 복용합니다. 네 종류가 모두 사라지고 통증은 42가 됩니다. 이어서 3번 사과를 먹으면 위에 95kcal가 들어옵니다.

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

## 말에게 먹이를 주고 안장 채우기

사료와 안장을 든 채 동쪽의 말을 마주 봅니다. **_6T**로 사료를 주고 **_6H**로 안장을 채운 뒤 **_6M**으로 올라탑니다. 남쪽으로 내려 북쪽의 말을 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/taming/test.sav --seed 42 --replay '_6t_6h_6m_2d_8' --save taming-v104.json
cargo run --quiet --locked -- --load taming-v104.json --replay 'h_8h_8m'
```

재개하고 **H**로 안장을 벗깁니다. **_8H**로 같은 안장을 다시 채우고 **_8M**으로 말에 올라탑니다. 사료를 다시 줄 필요는 없습니다.

## 은행 위치를 저장하고 호위 의뢰 받기

첫 번째 캠페인은 은행에 도착하는 것이 목표입니다. 한 번 기다린 뒤 저장합니다. 다시 열면 계곡 동쪽 `(1,0)`의 은행과 대피소 주민의 의뢰가 따로 남아 있습니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_HEIST_DRIVER --replay '.' --save bank-v105.json
cargo run --quiet --locked -- --load bank-v105.json --replay ''
cargo run --quiet --locked -- --campaign --quest-id MISSION_REACH_FEMA_CAMP --replay '"a.' --save fema-v105.json
```

마지막 명령은 새 캠페인을 시작합니다. **"** 로 대화를 열고 **A**와 **.** 으로 호위 의뢰를 수락하면 주민이 따라옵니다. 재난관리청 캠프 입구와 농장이 동쪽 경로에 차례대로 표시됩니다.

## 연기를 들이마신 뒤 기침 시점 확인하기

첫 1초 동안 기침 억제제가 작용합니다. **.** 으로 기다리고 **@E**로 연기의 남은 시간과 발생 가능한 증상을 살핀 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/symptoms/test.sav --seed 36 --replay '.@e' --save smoke-v106.json
cargo run --quiet --locked -- --load smoke-v106.json --replay '@.'
```

다시 불러와 **@** 로 목록을 닫고 **.** 으로 기다립니다. 이 시드에서는 연기가 사라지는 마지막 1초에 기침하고 지구력이 줄어듭니다. 기침 때문에 0.8초가 더 걸려 경과 시간이 2.8초가 됩니다.

## 네 발 연사를 선택한 채 저장하기

**:** 로 장전하고 **\*** 로 조준합니다. 동쪽을 고른 뒤 **M**으로 사격 모드를 바꾸고 **+** 로 조준을 유지한 채 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --replay ':*dm+' --save aim-v107.json
cargo run --quiet --locked -- --load aim-v107.json --replay '.'
```

다시 불러와 **.** 으로 발사합니다. 이 예제의 M4A1은 네 발을 발사하고 탄창에 26발이 남습니다. `ranged_report.burst`에서 예정 발수와 실제 발수, 명중 수를 확인할 수 있습니다.

## 시제품 회수 의뢰 받기

**"** 로 대화를 열고 **A**와 **.** 으로 로봇 공장 인터폰의 의뢰를 수락합니다. 동쪽 벌판의 위치를 확인하고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_ROBOFAC_INTERCOM_1 --replay '"a.' --save prototype-v108.json
cargo run --quiet --locked -- --load prototype-v108.json --replay ''
```

현장에서 시제품을 쓰러뜨리면 입출력 기록기 한 개가 떨어집니다. 물건을 주워서 의뢰인에게 돌려줘야 합니다.

## 데이지를 타고 도시로 가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만든 뒤 에디와 함께 점토를 찾아옵니다. 동쪽 출구에서 데이지에게 안장을 얹고 올라타 도시로 건너갑니다.

```sh
cargo run --quiet --locked -- --import-bn demo/rider.sav --quest-id MISSION_ISHERWOOD_EDDIE_3 --seed 42 --replay '"a."f.adg>>>>>>>>"c._8h_8msd' --save rider-v109.json
cargo run --quiet --locked -- --load rider-v109.json --replay a
```

저장 파일을 불러와 **A**를 누르면 데이지를 탄 채 계곡으로 돌아옵니다.

## 기계 고장 뒤에 다시 쏘기

시드 899에서 M4A1의 첫 연사는 기계 고장으로 멈춥니다. `gun_event.failure`가 `mechanical`이고 탄창에는 30발이 그대로 남습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 899 --ranged-kit m4a1 --replay ':*dm+.' --save jam-v110.json
cargo run --quiet --locked -- --load jam-v110.json --replay '*d.'
```

재개해서 다시 쏘면 네 발이 나가고 26발이 남습니다.

## 비행 기록을 분석할 의뢰 받기

의뢰를 수락하면 발밑에 블랙박스가 한 개 놓입니다. 동쪽 연구소와 그다음 목적지를 확인하고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_BLACK_BOX_TRANSCRIPT --replay '"a.' --save recorder-v111.json
cargo run --quiet --locked -- --load recorder-v111.json --replay ''
```

실험실에서 파란 판 위에 블랙박스 한 개를 내려놓습니다. 판에서 두 칸 이내인 단말기 옆에서 **"** 와 **E**로 상태를 보고 **.** 으로 분석을 시도합니다.

## 사격 뒤에 정비 조건 살펴보기

네 발을 쏘고 소지품에서 M4A1을 찾은 뒤 **L**을 눌러 정비 목록을 엽니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --replay ':*dm+.;/m4a1.l' --save service-v112.json
cargo run --quiet --locked -- --load service-v112.json --replay ''
```

**W/S**로 방식을 고르고 **A/D**로 필요한 기술과 공구, 재료를 확인합니다. `equipment.ranged.maintenance`에서 소요 시간과 작업 가능 여부를 볼 수 있습니다.

## 사무실과 은행으로 가는 의뢰 받기

회계 서류를 찾아 달라는 의뢰를 받고 지도의 동쪽 경로를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_RECORD_ACCOUNTING --seed 42 --replay '"a.' --save office-v113.json
cargo run --quiet --locked -- --load office-v113.json --replay ''
```

사무실에서 `record_accounting`을 주워 의뢰인에게 전달합니다. 거래 신용 140,000을 받고 은행 대여 금고 의뢰로 이어집니다.

## 목장 감독관에게 안내서 요청하기

자유 상인의 세 번째 의뢰를 수락합니다. 목장과 피난민 센터 차고가 순서대로 표시됩니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_FREE_MERCHANTS_EVAC_3 --replay '"a.' --save ranch-v114.json
cargo run --quiet --locked -- --load ranch-v114.json --replay ''
```

목장 감독관 옆에서 **"** 로 대화를 열고 **I**와 **.** 으로 안내서를 요청합니다. 안내서를 직접 주워 상인에게 전달합니다.

## 원심분리기 구하기

의사가 보급품 투하 지점을 알려 줍니다. 의뢰를 수락하고 첫 세 목적지를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_SCIENCE_REP_1 --replay '"a.' --save supply-v115.json
cargo run --quiet --locked -- --load supply-v115.json --replay ''
```

열린 상자 다섯 개가 있는 벌판에서 수집가를 찾습니다. 대화 메뉴에서 **+**로 설득하거나 **H**로 위협하고 **.** 으로 확정합니다. **B**로 구매하는 방법도 있습니다.

## 네크로폴리스 원정에 합류하기

군인으로 시작해 대표의 의뢰를 수락합니다. 저장 파일을 열면 동쪽 목적지에 `Necropolis`가 표시됩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --profession soldier --freeform --quest-id MISSION_OLD_GUARD_REP_5 --replay '"a.' --save necropolis-v116.json
cargo run --quiet --locked -- --load necropolis-v116.json --replay ''
```

지하 2층 대장 옆에서 **"** 와 **I**를 누르고 **.** 으로 허가를 요청합니다. 군인과 연방 요원은 신분을 밝힐 수 있고 보안관은 배지를 착용해야 합니다.

## 보안 구역의 출입증 받기

과학자의 의뢰를 수락하면 출발 지점에 출입증 세 장이 놓입니다. 이 상태로 저장하고 다시 불러옵니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_TCL_CLEANUP_1 --replay '"a.' --save security-v117.json
cargo run --quiet --locked -- --load security-v117.json --replay ''
```

출입증을 챙겨 동쪽 연구소로 갑니다. 지하로 내려가 의뢰에 지정된 적을 찾아야 합니다.

## 병원에서 가져올 기록 확인하기

의사의 의뢰를 수락하고 지급품 두 개와 동쪽의 병원 위치를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_ZOMBIE_BLOOD_ANAL --replay '"a.' --save hospital-v118.json
cargo run --quiet --locked -- --load hospital-v118.json --replay ''
```

병원에서 **"** 와 **E**로 현장 메뉴를 엽니다. 단말기 목표를 마치면 기록이 든 USB를 의사에게 돌려줍니다.

## 호송대의 기록 회수하기

인터폰에서 의뢰를 받아 동쪽 도로와 본부의 위치를 확인합니다. 지급한 장비와 데이터 카드는 발밑에 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_2 --replay '"a.' --save convoy-v119.json
cargo run --quiet --locked -- --load convoy-v119.json --replay ''
```

두 물건을 챙겨 파손된 차량 세 대가 있는 도로로 갑니다. 시신 위에서 **"** 와 **E**를 누르고 **J/K**로 카드를 고릅니다. **.** 을 누를 때마다 최대 10분간 기록합니다. 도중에 다른 카드로 바꾸면 처음부터 다시 기록합니다.

## 광자 설계도 찾기

호송대 의뢰를 마치고 인터폰에서 다음 의뢰를 받거나 아래 명령으로 설계도 의뢰부터 시작합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_3 --replay '"a.' --save tower-v120.json
cargo run --quiet --locked -- --load tower-v120.json --replay ''
```

동쪽의 무너진 빌딩을 수색합니다. 계단에서 **[** 로 지하 1층에 내려가 설계도를 주운 뒤 **]** 로 올라옵니다. 인터폰에서 보고하면 본부 출입문과 승강기 제어판이 바뀝니다.

## 물리 연구소 지하 10층에 가기

인터폰에서 네 번째 의뢰를 받으면 동쪽 지하철역을 통해 연구소로 갈 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_ROBOFAC_INTERCOM_4 --replay '"a.' --save epsilon-v121.json
cargo run --quiet --locked -- --load epsilon-v121.json --replay ''
```

지하 2층과 4층에서 방화문 단말기 옆에 서서 **|**, 방향키, **Z**, **.** 순서로 조작합니다. 지하 6층에서 압력판을 밟아 두 번째 승강기를 찾습니다. 지하 10층에서 문서를 회수한 뒤 본부에 보고합니다.

## 소음기 마모 확인하기

M4A1을 장전하고 대피소에서 12번 소음기를 주워 장착합니다. 저장을 다시 열고 동쪽으로 한 발 쏩니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --ranged-kit m4a1 --shelter-item bottle_suppressor --replay ':w;12g' --save wear-v122.json
cargo run --quiet --locked -- --load wear-v122.json --replay '*d.'
cargo run --quiet --locked -- --ranged --item-info filter_suppressor
```

시드 42에서 첫 발에 소음기가 파손되고 탄창에 29발이 남습니다. `gun_event.attachment`에 파손된 부품의 번호가 나옵니다.

## 수집가와 대화하기 전에 저장하기

의사의 의뢰를 수락하고 전투용 칼을 든 채 수집가 옆까지 이동합니다. 예제는 **H**로 위협을 선택한 상태에서 멈춥니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_SCIENCE_REP_1 --shelter-item knife_combat --replay-file crates/docs/supply-drop.keys --save talk-v123.json
cargo run --quiet --locked -- --load talk-v123.json --replay '.'
```

재개한 뒤 **.** 으로 확정하면 원심분리기 한 개를 얻습니다. 힘 20에서 기본 점수는 40이며 칼로 5점이 추가됩니다.

## 기억한 계단으로 돌아가기

대피소 지하로 내려가 벽 뒤까지 걷습니다. **M**으로 지도를 연 뒤 **G**로 앞서 본 계단을 선택하고 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --replay 'y[dddddssssmg' --save stairs-v124.json
cargo run --quiet --locked -- --load stairs-v124.json --replay 'm>]'
```

재개한 뒤 **M**으로 지도를 닫고 **>** 로 계단까지 이동합니다. **]** 로 올라오면 길 안내가 해제됩니다.

## 보안동 안의 방 탐색하기

의사의 기밀 문서 의뢰를 수락하고 물류 기지의 위치를 확인합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_SCIENCE_REP_5 --replay '"a.' --save rooms-v125.json
cargo run --quiet --locked -- --load rooms-v125.json --replay ''
```

시드 42에서 지하 1층에 감방이 있고 지하 2층에는 개 사육장이 있습니다. 다른 시드에서 무기고가 나오면 전용 단말기 옆에서 **|**, 방향키, **Z**, **.** 순서로 문을 여세요.

## BN에서 마친 사냥을 보고하기

원본에서 이미 처치한 목표를 보고하려면 의뢰인의 지도와 `master.gsav`가 있는 월드에서 `--import-bn-world`로 생존자를 불러옵니다. 아래 명령으로 재버워크 사냥의 보상과 다음 사냥을 먼저 확인할 수 있습니다.

```sh
cargo run --quiet --locked -- --mission-info MISSION_KILL_JABBERWOCK
```

의뢰인 옆에서 **"**로 대화하고 **M**으로 의뢰를 확인합니다. **C**와 **.**으로 보고하면 신용 200,000을 받고 좀비 100마리 사냥을 제안받습니다. 원본에 진행 기록이 없거나 다른 주민이 맡긴 의뢰라면 보고할 수 없습니다.

## 목장 차고에서 문 열고 닫기

자유 상인의 세 번째 의뢰를 받고 목장 안내서를 전달합니다. 남쪽 도로를 따라 동쪽으로 가다가 북쪽으로 올라가면 (89, 182)에 감독관이 있습니다. 감독관이 내준 198번 안내서를 주워 상인에게 돌려주세요. 피난민 센터 차고의 안쪽 윈치로 문을 연 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_FREE_MERCHANTS_EVAC_3 --replay-file crates/docs/refugee-gate.keys --save gate-v127.json
cargo run --quiet --locked -- --load gate-v127.json --replay '88|6g.'
```

재개하면 **8**을 두 번 눌러 밖으로 나가고 **|**, **6**, **G**, **.** 순서로 바깥 윈치를 돌립니다. 안팎의 윈치는 같은 열 칸짜리 문을 움직입니다. 문 아래에 동료나 짐이 없는지 확인하세요.

## 의뢰가 시작되는 장소와 층 확인하기

다음 명령은 시드 42에서 네 번째 인터폰 의뢰를 시작하고 수락한 뒤, 저장한 상태를 메모리에서 다시 엽니다. 기존 저장 파일은 바뀌지 않습니다.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_INTERCOM_4 --seed 42
```

`missions`에서 의뢰 번호를 찾아 `route`와 `resumed`를 확인합니다. 물리 연구소의 지상과 지하 1·2·3·4·6·10층이 나옵니다. 모든 의뢰의 시작과 복원을 확인하려면 `--audit-missions --seed 42`를 사용하세요.

## 허브 01 본부의 승강기 이용하기

세 번째 인터폰 의뢰의 경로를 확인합니다. 동쪽 첫 구역에는 무너진 빌딩이 있고 그다음에는 본부가 있습니다.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_INTERCOM_3 --seed 42
```

광학 설계도를 찾아 인터폰에 반납한 뒤 본부로 가세요. 켜진 제어판 옆 승강기 바닥에 서서 **[** 로 내려가고 **]** 로 올라갑니다. 지하 2·3·4·6·7층에 차례로 섭니다. 영입한 경비원은 지상까지 따라옵니다.

## 원본에서 맡은 사냥과 자료 전달 이어가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 한 번 준비합니다. 첫 월드에서는 이미 끝낸 사냥을 보고합니다. 두 번째 월드에서는 단말기에서 의뢰인의 파일을 받습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/hunt/test.sav --seed 42 --replay '"m' --save hunt-v130.json
cargo run --quiet --locked -- --load hunt-v130.json --replay 'c.'
cargo run --quiet --locked -- --import-bn-world demo/workstation/test.sav --seed 42 --replay '"e.' --save usb-v130.json
cargo run --quiet --locked -- --load usb-v130.json --replay '"c.'
```

사냥 보상은 신용 200,000입니다. 두 번째 예제에서 **"**, **E**, **.** 으로 7번 의뢰의 파일을 USB에 저장합니다. 의뢰인에게 제출하면 신용 80,000을 받고 파일만 사라집니다. USB는 계속 사용할 수 있습니다.

## 이웃 구역에서 파일 가져오기

`demo/border`에서 동쪽 구역으로 건너가 자료를 내려받고 저장합니다. 돌아올 때는 서쪽으로 61칸을 걸어 의뢰인 옆에서 제출합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/border/test.sav --seed 42 --replay 'g>d"e.' --save border-v131.json
cargo run --quiet --locked -- --load border-v131.json --replay 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"c.'
```

`bn_import.current_position`은 출발할 때 `[2339,2400,0]`, 저장할 때 `[2400,2400,0]`입니다. 지상에서는 **G**와 **>**로 경계까지 간 뒤 방향키를 한 번 더 눌러 건너세요. 지하에서는 같은 키가 계단을 안내합니다.

## 의사에게 프로그램과 혈액 분석 자료 전달하기

`demo/doctor`의 USB에는 의뢰용 프로그램과 이미 얻어 둔 분석 자료가 있습니다. 프로그램을 건네고 **"**, **N**으로 다음 의뢰를 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/doctor/test.sav --seed 42 --replay '"c."n' --save doctor-v132.json
cargo run --quiet --locked -- --load doctor-v132.json --replay 'a."nc.'
```

첫 의뢰의 번호는 7이고 새 의뢰는 51입니다. 재개한 뒤 **A**, **.**으로 수락하고 두 번째 자료를 건넵니다. 신용은 80,000에서 330,000으로 늘어납니다. 원래 USB와 의사가 지급한 USB, 채혈관이 모두 소지품에 있습니다.

## 말과 전기자전거로 이웃 구역 다녀오기

지상에서는 말에 안장을 얹은 뒤 동쪽으로 건너갑니다. 지하 1층에서는 동료 리버를 태운 전기자전거를 몰아 경계를 넘습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/horse_border/test.sav --seed 42 --replay '_6h_6mg>d' --save horse-v133.json
cargo run --quiet --locked -- --load horse-v133.json --replay 'a'
cargo run --quiet --locked -- --import-bn-world demo/bike_border/test.sav --seed 42 --replay '$b$ewwww............5' --save bike-v133.json
cargo run --quiet --locked -- --load bike-v133.json --replay '5s'
```

재개한 뒤 말은 **A**로 서쪽으로 한 걸음 돌아옵니다. 자전거는 **5**로 제동하고 **S**로 후진합니다. 리버와 짐은 자전거에 그대로 있고 배터리는 234 kJ에서 231 kJ로 줄어듭니다.

## 후속 의뢰 확인과 교역 계약서 전달

목장 감독의 첫 의뢰를 조회하면 `missions` 안의 `chain`에 1번부터 17번까지 표시됩니다. 무전기 의뢰에는 기지로 돌아가는 `MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB`가 자동으로 이어집니다.

```sh
cargo run --quiet --locked -- --audit-mission MISSION_RANCH_FOREMAN_1 --seed 42
cargo run --quiet --locked -- --audit-mission MISSION_ROBOFAC_MERC_1_RADIO --seed 42
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_SCRAPPER_SET_TRADE_ROUTE --replay-file crates/docs/scrap-trade.keys --save trade-v134.json
```

마지막 명령은 폐품업자의 의뢰를 받고 피난민 센터 상인에게 계약서를 받아 돌아오는 키 입력을 재생합니다. 돌아온 뒤 `npcs[0].completed`에 의뢰가 한 번 기록되고 `credit`은 10,000입니다. 직접 플레이할 때는 상인과 대화를 열고 **I**, **.**으로 계약서를 받은 뒤 바닥에서 주워 가세요. 의뢰인 옆에서 **"**, **C**, **.**으로 제출합니다.

## 계단을 오르내리며 맞춤 옷 확인하기

`python3 crates/scripts/demo-worlds.py demo`로 예제 폴더를 한 번 만드세요. `demo/fitted`의 지상과 지하에는 같은 자리에 크기가 다른 후드티가 있습니다. **[**로 내려가 저장하고 **]**로 다시 올라옵니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/fitted/test.sav --seed 42 --replay '[' --save fitted-v135.json
cargo run --quiet --locked -- --load fitted-v135.json --replay ']'
```

`item_instances`에서 지하의 2번 후드티는 `undersize`, 지상의 1번은 `oversize`입니다. `npc_items`에서 경비원 테일러의 3번 바지는 두 층 모두 `alterations.fitted`가 참입니다.

## 주행 중인 자전거에서 이어 하기

`demo/driver`의 생존자는 시속 18km로 이동 중입니다. 키를 누르기 전에 저장한 뒤 **5**로 제동하세요. `demo/passenger`에서는 정지한 자전거의 같은 자리에 앉아 있지만 운전 권한이 없습니다. **$**, **B**로 내리세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/driver/test.sav --seed 42 --replay '' --save driver-v136.json
cargo run --quiet --locked -- --load driver-v136.json --replay '5'
cargo run --quiet --locked -- --import-bn-world demo/passenger/test.sav --seed 42 --replay '' --save passenger-v136.json
cargo run --quiet --locked -- --load passenger-v136.json --replay '$b'
```

첫 예제에서 속도는 3에서 1로 줄고 동쪽으로 한 칸 이동합니다. 리버는 옆 좌석에 남고 짐과 배터리 250,000J가 그대로입니다. 두 번째 예제에서 `passenger_only`는 하차 후 사라집니다.

## 의뢰인을 골라 강가까지 다녀오기

`--quest-giver`로 피난민을 고르면 강가에서 부들 줄기 20개를 구해 오는 임무로 시작합니다. 첫 명령은 수락부터 보고까지 키 입력 88개를 재생합니다. 두 번째 명령에서는 과학자에게 대피소에 준비한 원심분리기를 건네고 다음 의뢰를 수락합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --skill survival:2 --quest-giver NPC_homeless_survivor --replay-file crates/docs/jelly-return.keys --save jelly-v137.json
cargo run --quiet --locked -- --campaign --seed 42 --shelter-item microcentrifuge --quest-giver science_rep --replay '"a."c."a.' --save scientist-v137.json
```

첫 임무를 마치면 `community_recipes`에 `cattail_jelly`가 추가됩니다. 과학자의 경로는 `quest_route`에서 볼 수 있습니다. 들판 다음에 연구소가 나옵니다.

## 수납 공간 없이 의뢰 수락하기

`demo/empty_pockets`의 생존자는 물건을 넣을 주머니가 없습니다. 의사의 의뢰를 수락하기 직전에 저장한 뒤 **.**으로 확정하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/empty_pockets/test.sav --seed 42 --replay '"a' --save tube-v138.json
cargo run --quiet --locked -- --load tube-v138.json --replay '.'
```

`load.storage_ml`은 0입니다. `item_instances`에 있는 채혈관과 USB의 위치가 모두 생존자의 위치와 같습니다. 가죽 재킷을 입은 `demo/doctor`에서는 두 물건을 소지품에 넣습니다. 짐이 넘치면 기존 물건을 유지하고 새 물건을 내려놓습니다. 원본은 기존 물건도 무작위로 내려놓을 수 있습니다.

## 같은 보고에서 보상을 받거나 거절하기

흡입기를 건넬 준비가 되면 **U**로 무보수 보고를 선택합니다. 아래 예제는 확정 직전에 저장합니다. 같은 파일에서 **.**으로 확정하거나 **C**로 바꾼 뒤 **.**을 누르세요.

```sh
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --seed 42 --replay '"a."u' --save help-v139.json
cargo run --quiet --locked -- --load help-v139.json --replay '.'
cargo run --quiet --locked -- --load help-v139.json --replay 'c.'
```

두 경우 모두 흡입기를 건네고 의뢰인이 회복합니다. 무보수로 도우면 신용은 0이고 `volunteer_opinions`에 신뢰가 9 오른 것으로 나옵니다. **C**를 선택하면 150,000센트를 받습니다. 일반 보상이 있는 의뢰에서만 **U**가 나타납니다. 이미 받은 신용과 별도로 지급하는 물품은 유지합니다.

## 거절한 의뢰를 다시 수락하기

카를로스에게 말을 걸고 **O**로 제안을 거절한 상태를 저장합니다. **M**으로 다시 의뢰를 보고 **A**와 **.**으로 수락합니다. 모루를 건넨 뒤 다시 말을 걸고 **L**을 누르면 직전 의뢰의 답변을 읽을 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --shelter-item anvil --seed 42 --replay '"o' --save reply-v140.json
cargo run --quiet --locked -- --load reply-v140.json --replay 'ma."c."l'
cargo run --quiet --locked -- --campaign --quest-id MISSION_GET_INHALER --shelter-item inhaler --seed 42 --replay '"a."u."l' --save helped-v140.json
```

제안을 거절해도 시간은 지나지 않습니다. **X**로 진행 중인 의뢰를 포기하면 실패로 기록됩니다. **J/K**로 긴 답변을 스크롤하고 **M**으로 다음 의뢰를 확인하세요. 메뉴는 한국어와 영어를 지원하며 대사는 BN 데이터에 있는 언어로 나옵니다.

## 사냥을 마쳤다고 거짓말하기

사냥 의뢰를 수락한 뒤 목표를 채우기 전에 의뢰인에게 말을 거세요. **!**를 누르면 성공률과 발각 시 잃는 신뢰가 표시됩니다. **M**은 보고하지 않고 의뢰로 돌아갑니다. **.** 또는 **Enter**로 확정합니다. 대화를 다시 열고 **L**을 누르면 방금 들은 대답을 읽을 수 있습니다.

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 의뢰를 받기 전에 잡은 좀비가 16마리라서 전체 115마리 중 이번 의뢰에 해당하는 수는 99마리입니다. 성공률은 50%입니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/unfinished_hunt/test.sav --seed 1 --replay '"!' --save claim-v171.json
cargo run --quiet --locked -- --load claim-v171.json --replay '."l' --save believed-v171.json
cargo run --quiet --locked -- --import-bn-world demo/unfinished_hunt/test.sav --seed 42 --replay '"!."l' --save caught-v171.json
```

첫 줄은 판정 직전에 저장합니다. 둘째 줄에서 의뢰인이 보고를 믿어 거래 신용이 97에서 250,097로 늘고 화술 연습량이 5 오릅니다. 셋째 줄에서는 거짓말이 들켜 신용은 97로 유지되고 화술 연습량이 7 오릅니다. 두 경우 모두 실제 처치 수는 그대로입니다. 발각된 의뢰는 다시 보고할 수 없습니다.

## 산장에서 추적자 영입하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 사냥꾼에게 말을 걸어 추적자를 찾는 의뢰를 수락합니다. 산장이 있는 오버맵 칸에 별표가 나타납니다. 이 예제에서는 사냥꾼이 왼쪽에, 새로 만난 추적자가 오른쪽에 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tracker/test.sav --seed 317 --replay '"a."m' --save cabin-v172.json
cargo run --quiet --locked -- --load cabin-v172.json --replay '""]a."c."]c."n' --save recruited-v172.json
```

첫 명령은 산장 표시를 확인한 상태로 저장합니다. 둘째 명령은 대화를 닫고 다시 열어 **]**로 추적자를 고른 뒤 배지 의뢰를 수락합니다. 이때 추적자가 동료가 됩니다. 사냥꾼에게 영입을 보고한 다음 추적자에게 배지 한 개를 건네세요. 예제에 포함된 배지를 먼저 건넬 필요는 없습니다. 마지막 **N**은 사냥꾼의 다음 의뢰를 보여 줍니다.

## 호드 우두머리 찾기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `tracker_road`에는 산장에서 동쪽으로 이어지는 길과 숲이 있습니다. 추적자를 영입하고 배지를 전달하면 사냥꾼이 다음 의뢰를 제안합니다. 이 의뢰를 수락하면 지도에 숲의 오버맵 좌표와 현재 위치가 함께 표시됩니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/tracker_road/test.sav --seed 317 --replay '"a."]a."c."]c."na."nm' --save forest-v173.json
cargo run --quiet --locked -- --import-bn-world demo/horde/test.sav --seed 317 --replay 'd"m' --save decoy-v173.json
cargo run --quiet --locked -- --load decoy-v173.json --replay '"s"mc.' --save reported-v173.json
```

첫 명령에서 목적지는 (111, 100)이고 현재 위치는 (100, 100)입니다. 나머지 두 명령은 이미 숲에 도착한 별도의 예제입니다. 바로 옆에 이름이 같은 `Demonic Soul` 두 마리가 있습니다. 동쪽의 미끼를 처치하고 대화를 열면 여전히 0/1로 표시됩니다. 마지막 명령은 대화를 닫고 남쪽의 지정 표적을 처치한 뒤 사냥꾼에게 보고합니다.

## 늑대 사냥과 동물 구조

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 세 예제 모두 의뢰인 옆에서 시작합니다. 첫 명령은 늑대 네 마리가 있는 숲에서 의뢰 기록을 엽니다. 목표는 한 마리입니다. 두 번째 명령은 대화를 닫고 동쪽 늑대를 처치한 뒤 보고하고 다음 의뢰를 표시합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/wolves/test.sav --seed 317 --replay '"m' --save wolves-v174.json
cargo run --quiet --locked -- --load wolves-v174.json --replay '"d"mc."n' --save saddle-v174.json
cargo run --quiet --locked -- --import-bn-world demo/cats/test.sav --seed 317 --replay '"mc.' --save cats-v174.json
cargo run --quiet --locked -- --import-bn-world demo/dog/test.sav --seed 317 --replay '"mu.' --save dog-v174.json
```

세 번째 명령은 고양이들이 살아 있는 동안 클레어에게 보고하고 약초 치료 기록을 받습니다. 마지막 명령은 개를 찾은 뒤 보상을 사양합니다. 개 호루라기는 계속 가지고 있습니다. 같은 종류의 다른 동물이 있어도 지정된 동물이 죽으면 구조 의뢰는 실패합니다.

## 고양이를 닭장에 담아 데려오기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 의뢰를 수락하면 클레어가 닭장을 줍니다. 첫 명령은 산장까지 갑니다. 첫 시도에서 고양이가 달아나면 다시 시도해 남동쪽 고양이를 잡고 저장합니다. 두 번째 명령은 원래 의뢰인에게 돌아가 방생하고 보고합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_road/test.sav --seed 42 --replay-file crates/docs/retry-cat.keys --save cage-v175.json
cargo run --quiet --locked -- --load cage-v175.json --replay-file crates/docs/bring-cat.keys --save claire-v175.json
cargo run --quiet --locked -- --import-bn-world demo/wolves_road/test.sav --seed 42 --replay '"a."m' --save pack-v175.json
```

산장에 다섯 마리가 남고 클레어 옆에 한 마리가 나타납니다. 직접 진행할 때는 고양이 곁에서 **"**로 대화를 열고 **E**로 포획을 선택한 뒤 **Enter**로 확정하세요. 고양이가 달아나면 다시 시도하세요. 돌아온 뒤 같은 키로 고양이를 꺼내야 보고할 수 있습니다. 마지막 명령은 별도의 예제에서 제시의 첫 사냥을 수락해 숲의 좌표를 표시합니다.

## 도시에서 의뢰 대상 찾기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 각각 **"**로 대화를 열고 **A**와 **Enter**로 의뢰를 수락한 뒤 **"**와 **M**으로 목표를 확인합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/city_dog/test.sav --seed 42 --replay '"a."m' --save dog-v176.json
cargo run --quiet --locked -- --import-bn-world demo/city_mother/test.sav --seed 42 --replay '"a."m' --save mother-v176.json
cargo run --quiet --locked -- --import-bn-world demo/city_center/test.sav --seed 42 --replay '"a."m' --save center-v176.json
```

유실견을 찾을 때는 개 호루라기를 받습니다. 어머니를 찾아 달라는 의뢰에는 표적의 이름이 표시됩니다. 시드 42에서는 Mavis입니다. 두 의뢰의 목적지는 모두 `[116, 100, 0]`입니다. 세 번째 예제에서는 도시 안에 저장된 주택이 없어 도심 `[113, 100, 0]`이 표시됩니다.

## 유실견과 함께 돌아오기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 유실견 의뢰를 받고 집까지 걸어가서 개가 다가오기를 기다립니다. **;**로 소지품을 열고 호루라기 번호 **2**와 **A**를 눌러 개가 적을 쫓지 않게 한 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/city_dog/test.sav --seed 42 --replay-file crates/docs/find-dog.keys --save dog-trip-v177.json
cargo run --quiet --locked -- --load dog-trip-v177.json --replay-file crates/docs/lead-dog.keys --save dog-home-v177.json
```

두 번째 명령은 같은 개와 함께 세 구역 경계를 지나 의뢰인에게 돌아가 보고합니다. 개는 생존자를 보면 따라옵니다. 호루라기는 시간을 쓰지 않으며 다시 불면 공격을 허용합니다. 구역을 나설 때 개가 멀리 떨어져 있거나 움직일 수 없으면 먼저 돌아가서 기다려 주세요.

## 이미 받은 고양이 의뢰 이어가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 클레어가 이미 닭장을 건넸고 산장에 고양이가 한 마리 있습니다. 첫 명령은 동쪽으로 273칸, 남쪽으로 10칸 걸어가서 그 고양이를 잡은 뒤 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_assigned/test.sav --seed 42 --replay-file crates/docs/cage-cat.keys --save cat-v178.json
cargo run --quiet --locked -- --load cat-v178.json --replay-file crates/docs/bring-cat.keys --save claire-v178.json
```

두 번째 명령은 북쪽과 서쪽으로 돌아와 방생하고 보고합니다. 클레어가 약초책을 주고 닭장은 소지품에 남습니다. 이동 중 닭장을 내려놓았다면 같은 물건을 다시 주워야 합니다.

## 강아지 두 마리와 자정 맞이하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 자정 1초 전, 체력이 3인 강아지 두 마리 앞에서 시작합니다. 둘 다 우호적이고 배부르지만 두 번째 강아지만 반려동물입니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/puppies/test.sav --seed 42 --replay '' --save pup-v179.json
cargo run --quiet --locked -- --load pup-v179.json --replay . --save dog-v179.json
```

첫 명령은 시간을 보내지 않고 저장합니다. 두 번째 명령으로 한 턴을 기다리면 반려동물이 체력 11인 성견이 됩니다. 첫 번째 강아지는 그대로입니다. `monsters`에서 두 마리의 `id`, `hp`와 `evolution`을 비교할 수 있습니다.

## 이미 잡은 고양이 데려오기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 클레어의 고양이가 이미 닭장 안에 있습니다. 아래 명령으로 산장 앞에서 저장한 뒤 클레어에게 돌아갑니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_caged/test.sav --seed 42 --replay '' --save held-v180.json
cargo run --quiet --locked -- --load held-v180.json --replay-file crates/docs/bring-cat.keys --save home-v180.json
```

첫 번째 결과의 `item_instances`에서 2번 닭장의 `caged_cat`을 보세요. 고양이의 체력은 12이며 닭장을 합쳐 4.25kg입니다. 두 번째 결과에서는 고양이가 클레어 옆에 있고 빈 닭장은 250g입니다. 고양이와 닭장의 부피를 따로 더하지 않습니다.

## 고양이를 놓을 칸 고르기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 고양이를 데리고 산장에서 돌아온 뒤 서쪽에 놓으려 합니다. 그 칸에 클레어가 있어 고양이가 닭장에 남습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cats_caged/test.sav --seed 42 --replay-file crates/docs/blocked-cat.keys --save blocked-v181.json
cargo run --quiet --locked -- --load blocked-v181.json --replay '"el."c.' --save home-v181.json
```

두 번째 명령의 `"el.`은 동쪽 빈칸에 고양이를 놓고 `"c.`은 클레어에게 보고합니다. 직접 진행할 때는 **"**와 **E**를 누르고 **H**(서쪽), **L**(동쪽), **N**(남동쪽) 등으로 방향을 고른 뒤 **Enter**로 확정하세요. 잡으려던 고양이가 달아나면 한 턴이 지납니다. 방생할 칸이 막혔을 때는 시간이 지나지 않습니다.

## 위층에서 개 호루라기 불기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령에서 **]**로 위층에 올라가 `;2a`로 개 호루라기를 불고 네 턴 기다립니다. 아래층의 구조견과 반려견은 화면에 보이지 않아도 소리를 듣습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/dog_stairs/test.sav --seed 42 --replay '];2a....' --save upstairs-v182.json
cargo run --quiet --locked -- --load upstairs-v182.json --replay '["u.'
```

저장을 다시 열어 **[**로 내려가면 두 마리 모두 주인을 따라오며 먼저 공격하지 않습니다. `"u.`로 구조한 개를 돌려주면 의뢰가 끝납니다. 계단 위에 있던 개는 주변의 빈칸으로 비켜납니다. 비킬 곳이 없으면 제자리에서 시간이 흐르지 않습니다.

## 밧줄을 골라 개 이끌기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 **_**로 이동 메뉴를 열고 **6**으로 동쪽의 주니퍼를 고릅니다. **]**로 두 번째 밧줄을 고른 뒤 **J**로 채웁니다. `_6k`로 개를 묶고 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/dog_leash/test.sav --seed 42 --replay '_6]j_6k' --save tied-v183.json
cargo run --quiet --locked -- --load tied-v183.json --replay '_6e_6e_6j'
```

두 번째 명령은 `_6e`로 묶인 개를 풀어 이끌고, 같은 키로 이끌기를 멈춘 뒤 `_6j`로 줄을 회수합니다. 매번 같은 밧줄이 돌아옵니다. **K**로 묶거나 풀어도 줄은 개에게 남습니다. 옆에 있는 다른 개는 우호적이지만 반려견이 아니어서 목줄 메뉴가 열리지 않습니다.

## 이름을 입력하다가 저장하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령에서 **_**, **6**, **N**으로 동쪽 개의 이름 입력란을 열고 ‘온’까지 입력한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_orders/test.sav --seed 42 --replay '_6n온' --save name-v184.json
cargo run --quiet --locked -- --load name-v184.json --replay '빛._4o'
```

불러와서 ‘빛’을 입력하고 **Enter**로 확정하면 이름이 ‘온빛’으로 바뀝니다. 이어서 `_4o`로 서쪽의 스카우트 드론만 전투를 멈추게 합니다. 같은 명령으로 전투를 재개합니다. 개들은 개별 전투 명령 대신 호루라기에 반응합니다.

## 개에게 가방 달아 주기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **_**와 **6**으로 동쪽 개를 고른 뒤 **A**를 누르세요. **[**과 **]**로 착용 중인 배낭과 소지한 가방을 둘러볼 수 있습니다. 첫 명령은 세 번째 가방인 핸드백을 선택한 채 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_bag/test.sav --seed 42 --replay '_6a[' --save purse-v185.json
cargo run --quiet --locked -- --load purse-v185.json --replay '._6a.'
```

두 번째 명령은 선택한 핸드백을 개에게 달고 다시 벗깁니다. 장착과 해제에 각각 200행동점이 들고 같은 핸드백이 주인의 발밑에 놓입니다. 가방에 물건이 있으면 먼저 비우는 데 200행동점이 더 듭니다. 목줄은 그대로 남습니다.

## 반려견에게 짐 맡기기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **_**, **6**, **A**로 동쪽 개의 가방을 여세요. **S**로 넣기, **T**로 꺼내기, **D**로 전부 내려놓기를 고릅니다. **[**과 **]**로 물건을 골라 **Enter**로 확정하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_stash/test.sav --seed 42 --replay '_6as._6as._6at]' --save stash-v186.json
cargo run --quiet --locked -- --load stash-v186.json --replay '._6as._6ad.'
```

첫 명령은 돌과 밧줄을 맡기고 두 번째 물건을 선택한 채 저장합니다. 다음 명령은 밧줄만 꺼내 다시 넣고 두 물건을 모두 발밑에 내려놓습니다. 가방과 목줄은 개에게 남습니다.

## 목줄을 잡고 위층으로 가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 첫 명령은 시더의 목줄을 잡고 **]**로 올라갑니다. 네 턴 기다리고 서쪽으로 한 칸 움직인 뒤 다시 네 턴을 기다립니다. 이때 시더는 아직 아래층에 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/led_up/test.sav --seed 42 --replay ']....h....' --save led-v187.json
cargo run --quiet --locked -- --load led-v187.json --replay 'h'
```

저장한 게임을 열어 **H**로 한 칸 더 서쪽으로 가면 시더가 위층 계단에 나타납니다. `demo/led_down`에서 `[hh`로 내려가는 길도 확인할 수 있습니다. `demo/led_loose`에서는 `_6e`로 줄을 놓은 뒤 `]hh`를 누르면 시더가 아래층에 남습니다.

## 반려견에게 갑옷 입히기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 시더는 동쪽에 있습니다. **_**와 **6**으로 시더를 선택하고 **I**로 방어구 목록을 엽니다. **]**로 두 번째 갑옷을 고른 상태에서 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_armor/test.sav --seed 42 --replay '_6i]' --save suit-v188.json
cargo run --quiet --locked -- --load suit-v188.json --replay '.' --save fitted-v188.json
cargo run --quiet --locked -- --load fitted-v188.json --replay '_6i.'
```

첫 번째로 불러올 때 **.**으로 가죽 갑옷을 입힙니다. 두 번째로 불러와 `_6i.`를 누르면 갑옷이 시더의 발밑에 놓입니다. 가방 속 돌과 목줄은 그대로입니다. `demo/pet_burdened`에서는 남은 하중이 갑옷 무게와 같아 입힐 수 없습니다.

## 반려동물에게 먹이 주기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `_6w`로 동쪽에 있는 시더에게 줄 먹이를 고릅니다. **[**를 눌러 목록의 끝으로 가면 개 사료 두 개 중 4번이 선택됩니다. 첫 명령은 먹이를 건네기 전에 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_meal/test.sav --seed 42 --replay '_6w[' --save meal-v189.json
cargo run --quiet --locked -- --load meal-v189.json --replay '._6w'
```

저장한 게임을 열어 **.**으로 건네고 `_6w`로 목록을 다시 열면 3번 개 사료와 고양이 사료가 남아 있습니다. 다시 **]**와 **.**을 누르면 배부른 시더에게 더 줄지 묻습니다. **N**은 거절하고 **.**은 한 번 더 줍니다. 먹이 선택 중에 **Esc**를 누르면 시간을 쓰지 않고 돌아갑니다.

## 반려견과 놀기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `_6y`로 동쪽에 있는 시더에게 놀자고 합니다. **X**로 10초만 놀고 같은 메뉴를 다시 열어 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_play/test.sav --seed 42 --replay '_6yx_6y' --save play-v190.json
cargo run --quiet --locked -- --load play-v190.json --replay '._6y'
```

첫 명령이 끝나면 시더의 친밀도가 1이 되고 사기는 그대로입니다. 불러온 뒤 **.**을 누르면 남은 시간만큼 놀고 사기가 오릅니다. `demo/pet_playing`과 `demo/pet_paused`에서는 각각 진행 중이거나 중단해 둔 놀이를 `_6y.`로 마칠 수 있습니다.

## 반려동물 훈련하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 동쪽에 있는 시더는 배가 부른 상태입니다. `_6+`를 입력해 훈련 조건을 확인하세요. **X**를 누르면 최대 10초간 훈련하고 멈춥니다. 아래 첫 명령은 그때 훈련 화면을 다시 열고 저장합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_train/test.sav --seed 42 --replay '_6+x_6+' --save train-v191.json
cargo run --quiet --locked -- --load train-v191.json --replay '._6+'
```

이어서 **.**이나 **Enter**를 누르면 남은 훈련을 마칩니다. 이 예제에서 시더는 훈련 1레벨에 도달합니다. 현재 체력은 30이고 최대 체력은 36입니다. 원래 월드에서 중단한 훈련은 `demo/pet_lesson`에서, 유대를 맺은 개의 마지막 단계는 `demo/pet_bonded`에서 `_6+.`로 마칠 수 있습니다.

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

## 반려견에게 물건을 나눠 맡기기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. `_6am`으로 동쪽 반려견의 가방에서 여러 물건을 고릅니다. **[**과 **]**로 물건을 바꾸고 숫자로 수량을 입력하세요. **Backspace**는 마지막 숫자를 지웁니다. **X**나 공백으로 한 묶음 전체를 선택하거나 해제합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_multi/test.sav --seed 42 --replay '_6am2]1' --save pack-v194.json
cargo run --quiet --locked -- --load pack-v194.json --replay '2]x.'
cargo run --quiet --locked -- --import-bn-world demo/pet_limited/test.sav --seed 42 --replay '_6am2]x.'
```

첫 명령은 붕대 두 개를 고르고 탄약 수량에 첫 자리 **1**을 입력한 채 저장합니다. 이어서 **2**를 눌러 12발로 만들고, 다음 줄의 돌도 골라 **.**이나 **Enter**로 맡깁니다. 마지막 예제에서는 밧줄이 들어갈 자리가 없어 붕대만 옮깁니다. 확정 전에 **A**나 **Esc**를 누르면 짐을 옮기지 않고 가방 화면으로 돌아갑니다.

## 맡기던 짐 이어서 옮기기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. BN에서 저장할 때 돌, 탄약 일곱 발과 밧줄을 아직 가방에 넣지 못했습니다. **_**로 남은 물건과 행동력을 확인하세요. **X**로 한 턴을 진행하거나 **Y**, **Enter**, **.** 중 하나로 끝까지 옮길 수 있습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/pet_pending/test.sav --seed 42 --replay '_x_' --save pending-v195.json
cargo run --quiet --locked -- --load pending-v195.json --replay '.'
cargo run --quiet --locked -- --import-bn-world demo/pet_cancel/test.sav --seed 42 --replay '_n'
cargo run --quiet --locked -- --import-bn-world demo/pet_spill/test.sav --seed 42 --replay '_y'
```

첫 명령은 돌만 옮기고 남은 작업을 연 채 저장합니다. 이어서 탄약과 밧줄을 옮기면 주인에게 43발이 남습니다. **Esc**는 창만 닫고, 세 번째 명령의 **N**은 남은 작업을 취소합니다. 마지막 예제에서는 가방이 이미 가득 차서 못 넣은 물건이 개가 서 있는 칸에 놓입니다.

## 말 위에서 싸우기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. 윌로를 탄 채 **L**로 동쪽 좀비를 공격합니다. **?**로 전투 기록을 열고 저장한 뒤 다시 열어 한 번 더 공격하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/mount_strike/test.sav --seed 42 --replay 'l?' --save strike-v196.json
cargo run --quiet --locked -- --load strike-v196.json --replay '?l'
cargo run --quiet --locked -- --import-bn-world demo/mount_guard/test.sav --seed 42 --replay '.?'
cargo run --quiet --locked -- --import-bn-world demo/foot_guard/test.sav --seed 42 --replay '.?'
```

두 번 공격하면 좀비의 체력이 80에서 73으로, 다시 61로 줄어듭니다. 윌로는 제자리에 있고 체력은 90입니다. 마지막 두 명령에서는 같은 적의 공격을 말 위에서 한 번, 땅에서 한 번 받습니다. 적의 명중 굴림은 35입니다. 말 위에서는 회피 굴림이 20이라 피해 11을 받고, 걸을 때는 40이라 피합니다. **_**를 누르면 기승에 따른 회피 보정과 적용 시점을 볼 수 있습니다.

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

## 식료품 로봇에게 돈 내기

식료품 로봇을 선택하고 **-** 로 친선 관계 메뉴를 여세요. 현금 카드 10센트로 1분을 삽니다. 처음에는 살 수 있는 최대 분이 들어 있습니다. 숫자를 누르면 그 값을 지우고 새로 입력하며, Backspace는 한 자리를 지웁니다. **.** 으로 결제하세요. 결제에는 시간이 들지 않습니다. 현금이 없으면 연장할 수 없다고만 알려 줍니다. 0분은 취소입니다.
로봇은 산 시간이 끝날 때까지 따라옵니다. 그다음 자기 차례에 중립이 되고 가방 속 물건을 제 칸에 떨어뜨립니다. 가방, 방어구, 목줄과 이름은 로봇에 남습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/grocery_pay/test.sav --seed 42 --replay '_6-15._6-.'
cargo run --quiet --locked -- --import-bn-world demo/grocery_expire/test.sav --seed 42 --replay '...............................'
```

첫 예제는 $17.34 중 $1.50으로 15분을 사고, 남은 $15.84로 158분을 더 삽니다. 두 번째 예제의 로봇은 결제 시간이 30초 남았습니다. 31번째 대기에서 망치와 돌을 떨어뜨리고 중립이 됩니다.

## 우호 로봇 끄기

우호 로봇을 선택하고 **-** 로 끄기 메뉴를 여세요. 메뉴는 로봇이 바뀔 물품, 각 장비가 놓일 곳, 떨어질 탄약과 드는 행동력을 보여 줍니다. **.** 으로 끄세요. 배터리를 단 애완 기계는 배터리 줄이 먼저 나오므로 **]** 로 끄기 줄로 내려가세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/bot_off/test.sav --seed 42 --replay '_6-._2-.'
```

동쪽의 우호 경량 터렛은 100 행동력에 `bot_turret_light`가 되고, 9mm 탄 90발이 같은 칸에 떨어집니다. 남쪽의 애완 청소 로봇은 500 행동력이 듭니다. 돌과 가방은 발밑에 떨어지고 목줄은 소지품에 들어가며, `bot_hazmatbot`은 로봇 자리에 남습니다.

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

## 터렛의 조준과 사격

v0.202.0부터 새 캠페인과 새로 가져온 BN 월드에서는 터렛과 무장한 몬스터가 사격합니다. **적이 조준 중! 엄폐하세요**가 보이면 벽 뒤로 이동하세요. 이 경고는 보이는 적이 현재 위치를 조준할 때만 나옵니다. 조준 없이 쏘는 적도 있습니다. **?**로 최근 전투에서 사용한 총과 탄종, 탄착점과 피해를 확인하세요. 이전 저장은 당시의 사격 규칙을 유지합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/turret_hostile/test.sav --seed 317 --replay '.' --save aiming-v202.json
cargo run --quiet --locked -- --load aiming-v202.json --replay '..?'
cargo run --quiet --locked -- --import-bn-world demo/turret_friend/test.sav --seed 317 --replay '...?'
cargo run --quiet --locked -- --import-bn-world demo/turret_screen/test.sav --seed 317 --replay '...8..?'
```

첫 두 명령은 적 터렛이 조준할 때 저장하고, 두 턴을 더 기다려 마지막 한 발을 확인합니다. 세 번째 명령에서는 우호 터렛이 헐크에게 네 발을 쏘고 86발을 남깁니다. 마지막 예제에서는 생존자가 사선을 가려 세 턴 동안 쏘지 않습니다. **8**로 북쪽으로 비켜서면 터렛이 조준을 시작합니다.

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

- 지렁이를 한 번 공격하면 체력 20, 속도 80인 개체 두 마리가 남습니다. 첫 명령은 그중 두 번째 개체를 선택합니다.
- 큰 블롭은 체력과 속도가 58인 두 조각으로 나뉩니다. 두 번째 공격으로 한쪽 체력이 24가 된 상태에서 저장합니다. 다시 불러와 한 번 더 공격하면 다친 쪽만 분열합니다. 체력 58인 한 마리와 24인 두 마리, 점액 조각 두 개가 남습니다.
- 임시 아군 블롭의 두 조각은 우호 시간이 0.27초씩 남은 상태로 저장됩니다. 한 번 더 기다리면 둘 다 적으로 돌아섭니다.
- 마지막 예제에서는 임신한 거대 바퀴벌레가 죽은 자리에 시체가 남고, 체력 10인 약충 세 마리가 나타납니다.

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

- 첫 방호복 로봇을 쓰러뜨리면 뒤에 있는 두 번째 로봇도 터집니다. 첫 폭발이 여섯 부위에 피해를 주고, 두 번째 폭발이 다시 여섯 부위에 피해를 줍니다. 옆에 있던 군인 좀비는 체력 62, 더 멀리 있던 좀비는 65가 남습니다. 처치 수는 둘이 아니라 하나입니다.
- 두 번째 공격에 소형 전차가 파괴됩니다. 폭발이 옆 벽 한 칸을 뚫고 반대편 좀비의 체력을 25 줄입니다. 저장을 불러와 잔해가 있는 칸으로 간 다음 뚫린 곳으로 나가 보세요.
- 휘발유 좀비는 이미 불타고 있어 폭발하면서 주변 칸에 불을 퍼뜨립니다. **#** 으로 현재 칸의 불을 확인합니다.
- 다음 휘발유 좀비는 불이 붙지 않은 상태입니다. 죽을 때 불길에 휩싸이지만 폭발하지 않습니다. 시드가 다르면 불이 붙지 않고 끝날 수도 있습니다.
- 마지막 좀비는 불에서 나온 뒤에도 계속 탑니다. 저장할 때 체력이 67이고, 3초 뒤 불이 꺼질 때 50입니다. 불에 타 죽은 몬스터는 처치 수에 넣지 않습니다.

## 원래 월드에서 농가 방문 의뢰 이어가기

두 의뢰의 목적지를 확인해 보세요. 농가 방문은 현재 지형이 `farm_2`여야 합니다. 배리의 귀환은 저장된 낙농장 좌표까지의 거리가 오버맵 한 칸 이내여야 합니다.

```sh
cargo run --quiet --locked -- --mission-info MISSION_REACH_FARM_HOUSE
cargo run --quiet --locked -- --mission-info MISSION_ISHERWOOD_BARRY_1
```

의뢰가 진행 중인 BN 월드를 가져오면 대화 메뉴에서 **N**으로 의뢰를 바꿀 수 있습니다. `community.native_objective`는 이동이 더 필요할 때 `travel`, 현재 위치에서 조건을 충족하면 `ready`입니다. 해당 범위를 벗어나면 다시 이동해야 합니다. 의뢰인이 가까이 있을 때 **C**와 **.**으로 보고합니다.

## 상인에게 돌아가 뒤편 창고 열기

상인의 첫 의뢰를 수락하고 동쪽 창고의 적을 쓰러뜨린 뒤 대피소로 돌아와 보고합니다. 시드 42의 이동과 전투를 담은 입력 파일을 사용합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-giver evac_merchant --replay-file crates/docs/back-bay.keys --save bay-v142.json
```

마지막 적을 쓰러뜨려도 잠긴 금속문은 남아 있습니다. 상인에게 보고하면 문 두 칸이 바닥으로 바뀌고 신용 50,000과 교역권 25장을 받습니다. 이 예제에서는 교역권이 발밑에 놓입니다. 상인은 다음 의뢰를 제안합니다.

## 의사가 내린 두 의뢰의 평판 비교하기

`python3 crates/scripts/demo-worlds.py demo`로 예제 폴더를 한 번 만듭니다. 의료용 소프트웨어를 전달해 신용 80,000을 받은 뒤 의사의 두 번째 의뢰를 수락합니다. 보상 선택 직전의 같은 저장에서 무보수 보고와 유급 보고를 비교하세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/doctor/test.sav --seed 42 --replay '"c."na."nu' --save favor-v143.json
cargo run --quiet --locked -- --load favor-v143.json --replay '.'
cargo run --quiet --locked -- --load favor-v143.json --replay 'c.'
```

두 경우 모두 `mission_opinions`에 기록된 의사의 평가는 17, 분노는 −2입니다. `reputation`에서 소속 세력의 호감과 존중은 각각 9, 힘은 10입니다. 무보수로 보고하면 첫 의뢰의 신용만 남고, 유급으로 보고하면 신용이 330,000이 됩니다.

## 카를로스에게 배울 기술 살펴보기

주민과 대화 중에 **Y**로 기술 목록을 엽니다. **K**로 첫 줄에서 마지막 줄로 이동한 뒤 저장합니다. 재개 후 **J**로 첫 줄에 돌아가거나 **.**으로 목록을 닫으세요.

```sh
cargo run --quiet --locked -- --campaign --quest-giver isherwood_carlos --seed 42 --replay '"yk' --save tutor-v144.json
cargo run --quiet --locked -- --load tutor-v144.json --replay 'j'
cargo run --quiet --locked -- --load tutor-v144.json --replay '.'
```

시드 42에서 카를로스가 가르칠 수 있는 기술은 17개입니다. `community.teachable_skills`에는 학생과 교사의 현재 레벨이 나오고 `selected_skill`은 선택한 기술을 나타냅니다. 목록을 보는 동안 시간과 경험치, 신용은 변하지 않습니다.

## 삽을 전달하고 캠프의 화장실 찾아가기

다섯 번째 캠프 의뢰에서 시작합니다. 대피소의 삽을 건네고 저장한 뒤, 동쪽 캠프에 가서 남쪽 한 칸을 조사합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_BUILD_CAMP_5 --shelter-item shovel --replay '"a."c.' --save camp-v145.json
cargo run --quiet --locked -- --load camp-v145.json --replay 'aeddvag>>>>>>>>d888888666|2'
```

신용 2,500을 받고 숯 훈연기를 구해 달라는 다음 제안을 받습니다. `homestead`에 화장실의 닫힌 문(3, 7)이 표시됩니다. 이 단계부터 시작하면 앞선 의뢰의 방책은 생기지 않습니다.

## 농가에서 화술 수업 이어가기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만듭니다. 농가에 도착한 뒤 **"**로 대화를 열고 **Y**로 수업 목록을 봅니다. **J**로 화술을 고르고 **Z**와 **.**으로 의뢰 보상을 수업으로 받습니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/farm_lesson/test.sav --seed 42 --replay 'a"yjz.' --save speech-v146.json
cargo run --quiet --locked -- --load speech-v146.json --replay '"z."nc.'
```

첫 30초에 `mission_lessons`의 진행량은 3,000이고 아직 경험치는 없습니다. 다시 대화해 **Z**와 **.**으로 남은 25초를 마치면 화술이 1레벨이 됩니다. 다시 대화를 열고 **N**, **C**, **.**으로 배리의 의뢰를 골라 보고합니다. 이때 신용 20,000을 받습니다.

## 납품한 모루를 농장에서 확인하기

카를로스에게 모루 하나를 건넵니다. 오두막을 지나 동쪽 두 번째 지역인 말 농장에서 동쪽 한 칸을 조사한 채로 저장합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c.aeddvag>>>>>>>>d>>>>>>>>d66666|6' --save anvil-v147.json
cargo run --quiet --locked -- --load anvil-v147.json --replay ''
```

두 결과의 `homestead`에서 (6, 12)의 흙바닥 `t_dirtfloor`와 모루 `f_anvil`을 확인할 수 있습니다. 농장을 처음 방문하기 전에 전달해도 모루가 설치됩니다.

## 못을 구하러 가기 전에 제재소 둘러보기

못 6,800개를 요청하는 의뢰를 수락하고 동쪽으로 갑니다. 서쪽 입구에서 저장하고 지도를 다시 엽니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_LUMBERMILL_GET_6800_NAILS --replay '"a.aeddvag>>>>>>>>d' --save mill-v148.json
cargo run --quiet --locked -- --load mill-v148.json --replay ''
```

`Occupied Lumbermill`의 (0, 23)에서 시작합니다. 현장에는 벌목꾼 15명이 있고, 다음 목적지는 `evac_center_18`입니다. 이 예제에서는 의뢰만 수락했습니다. 못을 전달하면 외벽과 보강문이 생기고, 이어서 담요 여섯 장을 전달하면 침대 여섯 개가 있는 숙소와 지붕이 생깁니다.

## 진료소에 실험 도구 전달하기

간호사의 다섯 번째 의뢰를 수락하고 화학 실험 도구를 건넵니다. 동쪽으로 가서 목장에 들어간 뒤 저장합니다. 서쪽으로 나갔다가 곧바로 돌아옵니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_RANCH_NURSE_5 --strength 20 --dexterity 20 --melee 10 --shelter-item chemistry_set --replay '"a."c.' --save nurse-v149.json
cargo run --quiet --locked -- --load nurse-v149.json --replay 'aeddvag>>>>>>>>d' --save clinic-v149.json
cargo run --quiet --locked -- --load clinic-v149.json --replay 'ad'
```

간호사는 다음 의뢰를 제안합니다. 목장 서쪽 입구는 남쪽 도로 옆의 (0, 214)이고 진료소의 실험 도구는 (113, 141)에 있습니다. `item_instances`에서 두 방문의 `chemistry_set`을 비교하면 같은 물건 한 개가 남아 있습니다.

## 큰 망치를 들고 피난소 옥상에 오르기

상인의 태양광 패널 의뢰를 수락하고 대피소에서 큰 망치를 주워 장착합니다. 첫 명령은 동쪽 현장에 도착할 때까지, 두 번째 명령은 지상과 옥상에서 잠긴 금속문을 부수고 설치 예정지에 도착할 때까지 진행합니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --shelter-item hammer_sledge_heavy --quest-id MISSION_FREE_MERCHANTS_EVAC_4 --replay '"a.aeddvag,12.=>>>>>>>>d' --save solar-v150.json
cargo run --quiet --locked -- --load solar-v150.json --replay-file crates/docs/solar-roof.keys --save roof-v150.json
cargo run --quiet --locked -- --load roof-v150.json --replay ''
```

재개하면 72×72 옥상의 (21, 36)에 있습니다. 아직 패널을 납품하지 않은 상태입니다. 상인에게 태양광 패널 열 개를 전달하면 옥상 네 구역에 나뉘어 설치됩니다.

## 유도 자세를 유지하며 가라테 배우기

예제 월드 `demo/style_lesson`에서 농가로 이동하고 대화합니다. **Y**로 수업을 살펴보고 **J**로 두 번째 무술인 가라테를 골라 **Z**와 **.**으로 수련을 시작하세요. 이후에는 **"**로 다시 대화를 열고 **Z**와 **.**으로 최대 60초씩 수련합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/style_lesson/test.sav --seed 42 --replay 'a"yjz."z."z."z."z."z."z."z."z."z."z."z."z."z."z.' --save karate-v151.json
cargo run --quiet --locked -- --load karate-v151.json --replay '"z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."z."y'
```

첫 명령은 15분이 지난 지점에서 저장합니다. 영하의 날씨 때문에 이때까지의 진행량은 83,760입니다. 남은 20분 34초를 마치면 `tactics.styles`에 `style_karate`가 추가됩니다. 유도가 계속 선택되어 있고 교본 한 권과 기존 경험치 88은 그대로 남습니다. 교사가 가르칠 수 있는 다른 무술은 영춘권과 합기도입니다.

## 모루를 건네고 말 갑옷 받기

시드 42에서 카를로스의 첫 의뢰를 수락하고 모루를 건넵니다. 저장을 다시 열어 **"**와 **M**으로 다음 부탁을 확인하세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-giver isherwood_carlos --shelter-item anvil --replay '"a."c.' --save armor-v152.json
cargo run --quiet --locked -- --load armor-v152.json --replay '"m'
```

`leather_armor_medium_quadruped` 한 벌과 두 번째 의뢰가 남습니다. 첫 의뢰에 적힌 50,000센트는 평판 계산에 쓰입니다. 이 의뢰는 거래 신용을 지급하지 않으므로 카를로스와 거래할 때 잔액은 0입니다.

## 상인의 허가를 받고 데이브의 숙소에 들어가기

데이브의 옥상 의뢰를 직접 선택합니다. 첫 입력 파일은 동쪽 피난소에서 상인의 허가를 받고 멈춥니다. 이때는 옥상으로 가는 문이 잠겨 있습니다. 두 번째 파일로 데이브에게 돌아가 보고한 뒤 마지막 파일로 새 숙소에 들어가세요.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_BEGGAR_2_PERMISSION --replay-file crates/docs/dave-approval.keys --save permit-v153.json
cargo run --quiet --locked -- --load permit-v153.json --replay-file crates/docs/dave-report.keys --save reported-v153.json
cargo run --quiet --locked -- --load reported-v153.json --replay-file crates/docs/dave-roof.keys --save shelter-v153.json
cargo run --quiet --locked -- --load shelter-v153.json --replay ''
```

두 번째 동쪽 지역의 옥상 (26, 42)에서 재개합니다. 잠긴 문은 보고할 때 열 수 있게 바뀌고, 숙소와 차양이 한 번씩 설치됩니다. 데이브는 의뢰를 준 곳에 남습니다.

## 영입한 동료에게 흡입기 건네기

흡입기 의뢰를 수락하고 **F**와 **.**으로 환자를 동료로 영입합니다. 첫 예제는 **C**로 흡입기를 건네고, 두 번째 예제는 **Z**로 흡입기를 건네면서 궁술을 배웁니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a."f."c.' --save friend-v154.json
cargo run --quiet --locked -- --campaign --seed 42 --quest-id MISSION_GET_INHALER --shelter-item inhaler --replay '"a."f."z.' --save ally-v154.json
```

두 경우 모두 동료가 회복하고 거래 신용은 0입니다. 첫 예제에서 개인 신뢰가 9 올라갑니다. 두 번째 저장에는 궁술 5,900 중 3,000이 진행된 상태가 남습니다.

## 저장할 때 듣던 화술 수업 마치기

예제 월드 `demo/active_lesson`에는 화술 수업을 듣던 생존자와 교사가 있습니다. 교사 옆에서 **"**로 대화하고 **Z**와 **.**으로 수업을 잇습니다. 한 번에 30초까지 진행합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/active_lesson/test.sav --seed 42 --replay '"z.' --save active-v155.json
cargo run --quiet --locked -- --load active-v155.json --replay '"z."z.'
cargo run --quiet --locked -- --import-bn-world demo/paused_lesson/test.sav --seed 42 --replay '"z' --save paused-v155.json
cargo run --quiet --locked -- --load paused-v155.json --replay '.'
```

첫 파일은 30초가 지났을 때 저장합니다. 이어서 37초를 더 공부하면 화술 연습치가 73에서 273으로 오릅니다. `demo/paused_lesson` 예제는 수업을 중단한 채 저장한 경우입니다. 작업량이 21만 남아 다음 한 턴에 끝납니다. 두 예제 모두 교사와의 신용 5,000센트, 진행 중인 항생제 의뢰, 채혈관과 USB 메모리를 유지합니다.

## 이전 화술 레벨로 돌아가기

`demo/recover_lesson`의 생존자는 한때 화술 2레벨이었고 지금은 1레벨에 연습치 73입니다. 마지막 한 턴을 남겨 두고 저장한 뒤 수업을 마쳐 보세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/recover_lesson/test.sav --seed 42 --replay '"z' --save recover-v156.json
cargo run --quiet --locked -- --load recover-v156.json --replay '.'
```

화술 수업에서 400 경험치를 받아 2레벨로 복귀합니다. 레벨이 오르면 연습치가 0이 되고 `training.recovery`의 화술 항목이 사라집니다. 그 뒤의 수업에는 일반 경험치를 적용합니다.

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

## 도적 야영지와 송신탑 정찰하기

첫 명령으로 상인의 두 번째 의뢰를 수락하고 동쪽 들판의 야영지에 들어갑니다. 새 파일을 열면 밴 한 대, 사륜 오토바이 한 대와 오토바이 두 대가 원래 위치에 있습니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_FREE_MERCHANTS_EVAC_2 --replay '"a.aeddvag>>>>>>>>d' --save bandits-v158.json
cargo run --quiet --locked -- --load bandits-v158.json --replay ''
cargo run --quiet --locked -- --campaign --seed 42 --strength 20 --dexterity 20 --melee 10 --quest-id MISSION_ROBOFAC_MERC_1_RADIO --replay '"a.aeddvag>>>>>>>>d' --save tower-v158.json
```

마지막 명령은 별도 캠페인에서 로봇 공장의 무선 의뢰를 시작합니다. 송신탑 거머리 열 마리 중 `mon_leech_radio` 한 마리만 표적입니다.

## 기본 속도 80으로 수업 마치기

`demo/speed_lesson`은 화술 교습을 받던 생존자의 기본 속도가 80이고 저장 당시의 임시 속도 보너스가 19입니다. 변환 후 **Z**로 공부를 이어 보세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/speed_lesson/test.sav --seed 42 --replay '"z.' --save speed-v159.json
cargo run --quiet --locked -- --load speed-v159.json --replay '"z."z.'
```

수업을 30초 진행하면 남은 작업량이 6,681에서 3,981로 줄어듭니다. 두 번 더 계속하면 총 75초 만에 수업이 끝납니다. 원본의 임시 보너스는 이어받지 않고 현재 몸 상태와 장비에 맞춰 다시 계산합니다.

## 같은 종의 두 마리 중 표적 구별하기

구 경비대의 세 번째 의뢰를 고르고 들판에 들어갑니다. 그라보이드 두 마리 중 `Little Guy`라는 이름이 붙은 한 마리가 표적입니다.

```sh
cargo run --quiet --locked -- --campaign --seed 42 --strength 12 --dexterity 12 --melee 5 --quest-id MISSION_OLD_GUARD_REP_3 --replay '"a.aeddvag>>>>>>>>d' --save target-v160.json
cargo run --quiet --locked -- --load target-v160.json --replay ''
cargo run --quiet --locked -- --campaign --seed 42 --strength 12 --dexterity 12 --melee 5 --quest-id MISSION_ASSASSINATION --replay '"a.aeddvag>>>>>>>>d' --save airport-v160.json
```

저장 파일을 다시 열면 이름과 표적 정보가 같은 개체에 남습니다. 시야에 들어온 상대의 이름은 조준 화면에서도 확인할 수 있습니다. 공항 의뢰에서는 표적과 호위 네 명이 각각 다른 이름을 씁니다.

## 같은 수업을 계속하거나 다시 신청하기

`demo/reapply_lesson`에는 화술 수업을 중단한 생존자와 다시 신청할 수 있는 교사가 있습니다. 첫 명령으로 **W** 신청 화면을 저장합니다. 같은 파일에서 두 가지 선택을 비교해 보세요.

```sh
cargo run --quiet --locked -- --import-bn-world demo/reapply_lesson/test.sav --seed 42 --replay '"w' --save tuition-v161.json
cargo run --quiet --locked -- --load tuition-v161.json --replay 'z."z."z.' --save continued-v161.json
cargo run --quiet --locked -- --load tuition-v161.json --replay '."z."z.' --save paid-v161.json
```

두 번째 명령은 **Z**로 남은 67초를 무료로 마칩니다. 세 번째 명령은 **.**으로 재신청을 확인해 수업료 4,000센트를 내고 대화에 1초를 더 씁니다. 양쪽 모두 이전 작업량을 이어받아 화술 연습치 273으로 끝납니다. 의뢰도 그대로 유지됩니다.

## 데이브의 부탁을 수락하거나 미루기

`demo/dave.sav`의 생존자는 데이브가 부탁한 작은 상자, 접착테이프, 중간 상자, 플라스틱 시트와 큰 상자를 가지고 있습니다. 첫 명령은 다섯 의뢰를 차례로 수락해 물건을 건넨 뒤, **1.**로 상자의 용도를 묻고 **2.**로 동행을 제안합니다. 데이브의 대답을 들은 자리에서 저장합니다.

```sh
cargo run --quiet --locked -- --seed 42 --import-bn demo/dave.sav --quest-giver refugee_beggar2 --replay '"a."c."a."c."a."c."a."c."a."c."1.2.' --save dave-v162.json
cargo run --quiet --locked -- --load dave-v162.json --replay '4.' --save later-v162.json
cargo run --quiet --locked -- --load dave-v162.json --replay '3.' --save promise-v162.json
```

두 번째 명령은 **4.**로 결정을 미룹니다. 나중에 다시 **"**로 말을 걸고 **1.**로 계획을 물을 수 있습니다. 세 번째 명령은 처음 저장한 대화에서 **3.**으로 상인에게 허가를 구하겠다고 약속합니다. 이때 옥상 의뢰가 시작되고, 실제 허가는 상인을 만나야 받습니다.

## 주문 교습을 이어서 마치기

`--magical-nights`를 켜고 원본 교사의 마법 화살 수업을 불러옵니다. **"**로 대화를 열어 **Y**로 과목을 확인합니다. 주문이 무술과 기술보다 먼저 나옵니다. **Z**로 남은 수업을 무료로 이어가고, **W**로 새 수업을 신청하거나 중단한 수업을 다시 결제합니다. **.**을 누르면 한 번에 최대 300초 동안 공부합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_lesson/test.sav --magical-nights --seed 42 --replay '"z' --save spell-v163.json
cargo run --quiet --locked -- --load spell-v163.json --replay '.' --save learned-v163.json
cargo run --quiet --locked -- --import-bn-world demo/spell_practice/test.sav --magical-nights --seed 42 --replay '"w' --save practice-v163.json
cargo run --quiet --locked -- --load practice-v163.json --replay '."z.' --save trained-v163.json
```

첫 두 명령은 작업량이 21 남은 수업에서 마지막 1초를 보냅니다. 처음 배우는 마법 화살과 함께 MAGUS 클래스, `create_rune_magus`와 `crystallize_mana`를 얻습니다. 세 번째와 네 번째 명령은 레벨 2 학생이 레벨 5 교사에게 500센트를 내고 재신청합니다. 남은 수업을 마치면 이 시드에서 경험치는 6,632에서 6,635로 오릅니다. 기존 클래스의 잊어버린 주문은 다시 생기지 않습니다.

## 마법서에서 클래스 얻기

`--magical-nights`로 시작하면 대피소에서 마법 화살을 배울 수 있습니다. **W**로 북쪽의 밝은 곳에 가서 **0M**으로 교재를 열고 **.**으로 읽으세요. **0S**로 주문 목록을 열면 마법 화살이 첫 번째에 있습니다. **J**를 한 번씩 누르면 클래스 보너스로 받은 룬과 마나 결정화 주문을 차례로 볼 수 있습니다.

```sh
cargo run --quiet --locked -- --campaign --magical-nights --seed 42 --replay 'w0m.0s' --save book-v164.json
cargo run --quiet --locked -- --load book-v164.json --replay 'j' --save rune-v164.json
cargo run --quiet --locked -- --load rune-v164.json --replay 'j' --save crystal-v164.json
```

마지막 명령은 마나 결정화를 선택한 상태로 저장합니다. 처음 MAGUS가 되면 0레벨 주문 세 개를 얻습니다. 교사에게 먼저 배워도, 같은 클래스의 다른 책을 읽어도 클래스 보너스는 한 번만 받습니다.

## 원본에서 읽던 마법서 마저 읽기

BN에서 새 주문을 공부하던 중에 저장했다면 `--import-bn-world`와 `--magical-nights`로 불러오세요. 다른 행동으로 시간이 흐르기 전에 **0M**으로 마법서를 열고 **E**로 이어 읽기를 선택합니다. 남은 작업량과 예상 시간을 확인한 뒤 **.**을 누르세요. 예제 파일은 `python3 crates/scripts/demo-worlds.py demo`로 만듭니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_reading/test.sav --magical-nights --seed 42 --replay '0me' --save reading-v165.json
cargo run --quiet --locked -- --load reading-v165.json --replay '.' --save learned-v165.json
cargo run --quiet --locked -- --import-bn-world demo/spell_dark/test.sav --magical-nights --seed 42 --replay '0me.' --save dark-v165.json
cargo run --quiet --locked -- --import-bn-world demo/spell_implant/test.sav --magical-nights --seed 42 --replay '0b.0me.' --save light-v165.json
```

첫 예제는 속도 83에서 작업량 29만 남은 시점입니다. 한 턴 뒤 마법 화살과 MAGUS의 보너스 주문 두 개를 얻습니다. 두 번째 예제에서는 덮개를 씌운 램프가 빛을 내지 않아 한 턴 뒤 독서가 끝나고 주문을 얻지 못합니다. 마지막 예제에서는 **0B**와 **.**으로 이식 전등을 켜고 이어 읽습니다. 메뉴를 살펴보거나 저장해도 학습은 유지됩니다. 기다리거나 걸으면 취소됩니다.

## BN에서 수련하던 주문 마저 연습하기

이미 아는 주문을 연습하던 중에 저장했다면 **0M**과 **E**로 해당 수련을 선택하세요. 시간제는 남은 작업량과 예상 시간을 보여 줍니다. 승급 수련은 다음 주문 레벨에 도달하면 끝나므로 예상 시간이 없습니다. **.**으로 이어갑니다. 예제 파일은 `python3 crates/scripts/demo-worlds.py demo`로 만듭니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/spell_level/test.sav --magical-nights --seed 42 --replay '0me' --save level-v166.json
cargo run --quiet --locked -- --load level-v166.json --replay '.' --save promoted-v166.json
cargo run --quiet --locked -- --import-bn-world demo/spell_unlit/test.sav --magical-nights --seed 42 --replay '0me.' --save unlit-v166.json
cargo run --quiet --locked -- --import-bn-world demo/spell_disabled/test.sav --magical-nights --seed 42 --replay '0me.' --save disabled-v166.json
```

첫 예제에서 마법 화살의 경험치는 4,880점입니다. 1점을 더 얻으면 승급하고, 불러오기 전에 얻은 19점까지 합쳐 주문학 연습 20점을 받습니다. 두 번째 예제에서는 어두워서 수련이 끝납니다. 주문 경험치는 4,531점으로 유지되고 주문학에 31점이 반영됩니다. 마지막 예제는 주문학 연습을 꺼 둔 상태입니다. 주문은 승급하지만 기술 경험치와 집중력은 유지됩니다.

## 마법서 수련 시간 정하기

`python3 crates/scripts/demo-worlds.py demo`로 예제를 만드세요. **0M**으로 마법서를 열고 이미 아는 주문을 고릅니다. **;**를 누르면 30분에서 1시간, 2시간, 4시간, 8시간, 다음 승급까지 순서로 바뀝니다. **,**는 반대 방향입니다. **.**으로 시작합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/book_level/test.sav --magical-nights --seed 42 --replay '0m1,' --save book-v167.json
cargo run --quiet --locked -- --load book-v167.json --replay '.' --save raised-v167.json
cargo run --quiet --locked -- --import-bn-world demo/book_timed/test.sav --magical-nights --seed 42 --replay '0m1;.' --save timed-v167.json
```

첫 예제는 경험치가 4,880점인 마법 화살을 선택한 뒤 저장합니다. 다시 열고 1점을 얻으면 바로 승급해 수련이 끝납니다. 마지막 예제에서는 1시간을 지정합니다. 추위로 독서 속도가 느려져 실제로는 1시간 14분 56초가 걸립니다. 주문학 훈련을 꺼 두었으므로 주문 경험치만 오릅니다.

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

## 차량 두 대의 전지 연결하기

정차한 차량 옆에서 **$**로 차량 화면을 열고 **=**로 전력 케이블을 고릅니다. 연결할 차량과 케이블이 표시된 줄을 선택하고 **.**으로 확정합니다. **[** 또는 **]**로 다른 차량을 고를 수 있습니다. 연결을 끊으려면 양쪽 중 한 곳에서 연결된 줄을 다시 선택하세요. 전선을 담을 공간이 필요합니다.

`python3 crates/scripts/demo-worlds.py demo`로 만든 전기자전거 두 대를 연결합니다.

```sh
cargo run --quiet --locked -- --import-bn-world demo/cables/test.sav --seed 42 --replay '$=2.$]c1*40' --save cables-v169.json
cargo run --quiet --locked -- --load cables-v169.json --replay '.$]=1.' --save isolated-v169.json
```

두 번째 자전거에서 휴대 전지를 40kJ만큼 충전합니다. 이 자전거에서 30kJ, 첫 번째 자전거에서 10kJ를 가져옵니다. 케이블을 회수한 뒤 두 자전거의 잔량은 각각 240kJ와 0kJ입니다. 케이블을 연결한 채로 출발하면 출발 지점에 전선이 떨어집니다.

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

## 대피소에서 다른 구역으로 가기

생존 임무에 `--sector cave`를 붙이고 대피소에서 **>**를 누르면 동굴로 들어갑니다.
**G**로 돌아갈 길을 확인하고, 들어온 칸에서 **<**를 눌러 대피소로 돌아오세요. **M**은 계곡에서 대피소 위치를 보여 줍니다.
한 번 이동할 때 보통 1초가 지나며 송신 제한 시간도 줄어듭니다. 장비·부상·지구력은 그대로 이어집니다.
문과 바닥의 물건은 각 지도에 남고, 떠난 지도의 적은 다시 방문할 때까지 멈춥니다. 투척한 수류탄이 터지기 전에는 구역을 떠날 수 없습니다.

```sh
cargo run --locked -- --survival --sector cave --ranged-kit glock_19
cargo run --quiet --locked -- --survival --sector cave --ranged-kit glock_19 --replay ':>*+.;14.<' --save cave-v018.json
cargo run --quiet --locked -- --load cave-v018.json --replay '>,14.;14e<'
```

시드 42와 기본 대피소 보급품을 사용하면 한 발 쏜 뒤 14번 권총을 동굴 입구에 두고 귀환합니다.
저장한 파일로 다시 들어가 권총을 찾아오면 15번 탄창에 **14발**이 남아 있습니다.
`--list-maps --expanded`로 지도 ID 2,501개를 봅니다. 빈 시작 칸이 없으면 미리보기만 가능합니다.
`--sector`는 적이 없는 지도에도 들어갈 수 있습니다. 독립 탐험인 `--encounter`에는 몬스터가 필요합니다.

## 사격과 투척

`--ranged`를 켜면 주운 무기로 사격하거나 물건을 던질 수 있습니다.
`--ranged-kit ID`는 해당 무기와 탄약, 필요한 탄창 및 데이터에 수류탄이 있으면 수류탄도 지급합니다.
`glock_19`, `ar15`, `shortbow`, `longbow`, `sw_619`, `remington_870` 등으로 시작할 수 있습니다.

| 키                       | 동작                                                                                              |
| ------------------------ | ------------------------------------------------------------------------------------------------- |
| `:`                      | 장전합니다. 리볼버와 펌프식 산탄총은 한 발씩 넣습니다. 활은 사격할 때 바로 화살을 걸 수 있습니다. |
| `-`                      | 탄창을 뺍니다. 한 번 더 누르면 탄창을 비웁니다. 내장식은 바로 탄을 뺍니다.                        |
| `*`                      | 조준을 시작합니다. 이동 키로 표적을 옮기고 `[`와 `]`로 보이는 적을 고릅니다.                      |
| `+`                      | 최대 0.1초 동안 조준을 가다듬습니다. 그동안 적도 움직일 수 있습니다.                              |
| Enter 또는 `.`           | 쏘거나 던집니다. `*` 또는 Esc로 취소합니다.                                                       |
| `;` 뒤에 물건 번호와 `@` | 소지품을 골라 던집니다. 탄약 묶음을 고르면 한 발만 던집니다.                                      |
| `?`                      | 직전 전투 기록을 엽니다. `[`와 `]`로 페이지를 넘깁니다.                                           |

```sh
cargo run --quiet --locked -- --survival --ranged-kit glock_19 --replay ':*ddd+d' --save aim-v017.json
cargo run --quiet --locked -- --load aim-v017.json --replay '.-'
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --ranged-kit shortbow --replay '*.'
cargo run --quiet --locked -- --item-info glock_19 --ranged
```

사격을 켜면 `--combat`과 `--injuries`가 함께 적용됩니다. `--combat`만 켜도 명중·회피·치명타, 겹옷과 방어구 손상을 적용합니다.
공격이 빗나가도 시간과 지구력을 씁니다. `--survival --combat --replay aeddvdx`로 케블라 조끼 위에 가죽 재킷을 입거나
`--item-info kevlar --combat`으로 조끼의 피해 유형별 저항을 확인하세요.

## 부상 치료하기

`--survival`이나 `--encounter 지도ID`에 `--injuries`를 붙이면 머리, 몸통, 양팔과 양다리의 체력을 따로 관리합니다.
힘 8에서 각 부위는 **체력 84**로 시작합니다. 눈에 맞으면 머리가 다칩니다. 머리나 몸통의 체력이 0이 되면 사망합니다.
통증은 행동 속도를 낮춥니다. 다리를 다치면 걸음이 느려지고 다리가 부러지면 달릴 수 없습니다.

왼쪽 다리에 상처를 입은 상태로 치료를 시험해 보세요. `--wound`는 부상 규칙을 자동으로 켭니다.

```sh
cargo run --quiet --locked -- --survival --wound leg_l:cut:18 --replay sf --save leg-v015.json
cargo run --quiet --locked -- --load leg-v015.json --replay 5
```

시드 42에서 **S**로 붕대 세 개를 줍고 **F**로 치료 화면을 연 상태에서 저장합니다.
다시 불러와 **5**를 누르면 왼쪽 다리에 붕대를 감습니다. 이 예시에서는 출혈이 멎고 붕대 두 개가 남습니다.
총 **4.38초**가 지났고 다리 체력은 **66/84**입니다. 붕대는 최대 하루 동안 서서히 회복을 돕습니다.
한 번 감을 때마다 지혈 확률은 90%입니다. 부위를 고르기 전에 **F**나 **Esc**로 취소할 수 있습니다.

**1** 몸통, **2** 머리, **3** 왼팔, **4** 오른팔, **5** 왼쪽 다리, **6** 오른쪽 다리 순으로 고릅니다.
`--wound 부위:유형:피해량`에서 부위는 `torso`, `head`, `eyes`, `arm_l`, `arm_r`, `leg_l`, `leg_r` 중 하나입니다.
유형은 타격 `bash`, 절단 `cut`, 찌르기 `stab`, 총상 `bullet`, 깊은 교상 `bite` 중에서 고릅니다. 교상은 감염으로 진행할 수 있습니다.
리플레이의 `injuries.parts`에는 부위별 상태가 나옵니다. 최상위 `hp`는 머리와 몸통 중 낮은 쪽의 체력 백분율을 올림한 값입니다.

자동 경로는 출혈이 있으면 대피소에서 먼저 치료합니다. 자동 경로로 살아남을 수 없을 때도 직접 플레이할 수 있습니다.
이 경우 `--route`와 `--demo`는 완주 경로를 찾지 못했다고 알립니다.

## BN 구역 탐험하기

`--list-monsters`로 **몬스터 631종**을 확인하고 `--monster-info ID`로 한 종의 능력치와 초기 태도를 JSON으로 살펴보세요.
래브라도 강아지(`mon_dog_pup`)는 체력이 8이고 처음에는 생존자를 무시합니다. 토끼는 달아나고 죄수 좀비는 공격합니다.
공격하지 않고 뒤따라오거나 우호적으로 대하는 몬스터도 있습니다.

```sh
cargo run --quiet --locked -- --list-monsters
cargo run --quiet --locked -- --monster-info mon_dog_pup
cargo run --locked -- --encounter prison_1_b_9_hidden
```

`--encounter 지도ID`로 시작하면 [BN 지도](#bn-지도-미리보기)의 24×24 구역에서 첫 몬스터 근처에 등장합니다.
선택한 지도와 시드에서 몬스터를 한 마리 이상 배치할 수 있고 생존자가 시작할 빈칸이 있어야 합니다.
중계기, 제한 시간, 경로 안내, 대피소 추가 장비 없이 자유롭게 탐험합니다.
생존 규칙은 자동으로 적용되며 `--survival`을 함께 지정해도 됩니다.
탐험할 때는 `--overmap`, `--route`, `--demo`, `--shelter-item`, `--water-kit`, `--armor-kit`을 쓸 수 없습니다.

기본 시드 **42**에서 교도소의 시작 지점은 (20, 11)입니다. **S**를 세 번 누르면 남쪽 한 칸의 죄수 좀비를 **1.68초** 만에 처치합니다.
다시 **S**를 누르면 (20, 12)로 이동해 줄무늬 셔츠(`striped_shirt`, 25번)와 바지(`striped_pants`, 26번) 등 전리품을 줍습니다.
아래 명령으로 처치 직후에 저장한 다음, 이어서 한 걸음 이동해 전리품을 챙겨 보세요.

```sh
cargo run --quiet --locked -- --encounter prison_1_b_9_hidden --replay sss --save prison-v014.json
cargo run --quiet --locked -- --load prison-v014.json --replay s
```

리플레이 JSON의 `encounter`에는 지도 ID, `seed`와 `world_size`에는 시드와 지도 크기가 표시됩니다.
살아 있는 동안 `phase`는 `exploring`입니다. `monsters`의 각 항목에는 살아 있는 몬스터의 ID(`id`),
위치(`position`), 체력(`hp`), 태도(`attitude`)가 나옵니다. 배치 지점에서 반경 세 칸 안에 서식 조건에 맞는 빈칸이 없어
등장하지 못한 몬스터 수는 `unplaced_monsters`에 표시됩니다. 예를 들어 물고기는 수영할 수 있는 칸에만 나타납니다.
전리품 위치는 `item_instances`에서 확인하세요.

[생존자 능력치](#생존자-능력치와-지구력)와 [무기 마모](#무기-손상-확인하기)도 설정할 수 있습니다.
`--manual-pickup`을 쓰면 `,`로 주울 물건을 고릅니다. 처음에는 죄수복을 담을 수납 공간이 없습니다.
`--dangerous-pickups`를 추가하면 무게 한도가 늘어나며 수납 공간은 그대로입니다.

## 생존 모드 시작하기

**황혼 계곡 생존 모드**에서 생존자 `@`를 움직여 창고의 배터리 `*`를 챙기고 강 건너 중계탑 `>`에서 구조 신호를 보내세요.
대피소와 창고, 오두막에는 일반 좀비 `Z` 다섯 마리, 다리에는 부패한 좀비 `z` 두 마리,
중계탑에는 강인한 좀비 `B` 한 마리가 있습니다. 시간은 행동할 때만 흐릅니다.

```sh
cargo run --locked -- --survival
```

기본 시드는 **42**이고 기본 능력치에서 제한 시간은 284초입니다. E4 대피소에서 시작합니다.

1. `aeddva` 또는 `4e66v4`를 차례로 누르면 6초 만에 장비를 갖춥니다. 왼쪽으로 한 칸 이동해 방망이 `/`를 줍고
   **E**로 듭니다. 오른쪽으로 두 칸 이동해 재킷 `[`을 줍고 **V**로 입습니다. 왼쪽으로 한 칸 이동하면 출발 지점입니다.
2. `s`를 일곱 번 누르세요. 붕대 `!` 세 개를 줍고 남쪽 문을 열어 문턱으로 이동한 뒤 두 번 공격합니다.
   **13.06초** 만에 첫 좀비를 처치하면 **체력 94**, **지구력 9,680**이 남습니다.
3. **I**로 소지품을 열고 **F**를 누르면 붕대 한 개로 **체력을 100**까지 회복합니다.

다른 장비를 써 보려면 **R**로 다시 시작하세요. 왼쪽으로 두 칸 이동해 **T**로 곤봉 `)`을 들고,
거기서 오른쪽으로 네 칸 이동해 **X**로 케블라 조끼 `]`를 입으세요.
아래 명령으로 이 장비를 갖춘 첫 전투를 재생할 수 있습니다.

```sh
cargo run --quiet --locked -- --survival --replay "aa t dddd x aa sssssss"
```

장비 네 가지를 줍고 **16.64초** 만에 좀비 한 마리를 처치합니다. **체력은 95** 남습니다.

### 아이템 줍기와 내려놓기

기본 설정에서는 칸에 들어설 때 그곳에서 꺼낼 수 있는 물건을 모두 줍습니다. 직접 고르려면 `--manual-pickup`을 추가하세요.
발밑과 주변 여덟 칸에 있는 물건을 집을 수 있습니다. 옆 칸의 선반과 사물함에서도 물건을 꺼낼 수 있습니다.
잠금이 풀린 금고는 **O**를 누르고 방향을 지정해 여세요. 잠긴 금고 안의 물건은 꺼낼 수 없습니다.

```sh
cargo run --locked -- --survival --manual-pickup
cargo run --quiet --locked -- --survival --manual-pickup --replay ',2. ,5. ,10. ;10*1. ,14.'
```

시드 42에서 이 리플레이를 실행하면 제자리에서 방망이(2번), 가죽 재킷(5번), 붕대(10번)를 챙깁니다.
이어 붕대 1회분만 발밑에 내려놓았다가 다시 줍습니다. 2회분이 남은 묶음은 10번을 유지하고,
분리한 붕대에는 새 번호 14번이 붙습니다.

| 키                           | 동작                                                                                     |
| ---------------------------- | ---------------------------------------------------------------------------------------- |
| `,` / `;`                    | 주변 물건 / 소지한 물건 목록 열기. 같은 키나 Esc를 누르면 시간이 흐르지 않고 취소됩니다. |
| W / S, ↑ / ↓ 또는 번호       | 목록을 위아래로 이동하거나 개별 번호를 입력해 물건 선택                                  |
| Enter 또는 `.`               | 선택한 물건을 줍거나 발밑에 내려놓기                                                     |
| `*`와 숫자 또는 `+` / `-`    | 내려놓을 붕대의 사용 횟수 지정                                                           |
| D를 누른 뒤 방향키           | 인접한 칸에 내려놓기                                                                     |
| E                            | 생존 모드에서 소지한 물건 목록의 장비를 선택해 장착·해제                                 |
| `[` / `]`                    | 착용한 방패를 골라 왼팔 / 오른팔로 옮기기                                                |
| F                            | 물을 받을 용기 고르기                                                                    |
| C / U                        | 생존 모드에서 소지한 배터리를 골라 충전 / 방전                                           |
| `/`와 검색어를 입력한 뒤 `.` | BN ID 또는 영문 이름으로 검색                                                            |
| T                            | 번호, 이름, 무게, 부피 순으로 정렬 기준 전환                                             |

수동으로 줍는 생존 모드에서는 처음에 수납 공간이 없습니다. 첫 무기를 곧바로 손에 들고 재킷을 집어 입을 수 있습니다.
가죽 재킷을 입으면 **1,000ml**를 수납할 수 있습니다. 손에 든 무기와 입은 옷은 무게에 포함되며 수납 공간을 차지하지 않습니다.
창고의 임무용 배터리에는 **500ml**의 공간이 필요합니다. 이 배터리를 내려놓으면 목표 지점도 그 위치로 바뀝니다.

힘이 8이면 **45kg**까지 안전하게 운반할 수 있습니다. `--survival --manual-pickup`에 `--dangerous-pickups`를 추가하면
무게 한도의 네 배까지 허용합니다. 수납 공간은 그대로입니다. 과적하면 지구력을 더 쓰고 행동이 느려질 수 있습니다.
기본 속도에서 물건 하나를 줍는 데 1초가 걸립니다. 맨손으로 붕대 1회분을 내려놓는 데는 1.01초가 걸립니다.

시드 42에서 무게가 54kg인 모루를 들고 동쪽으로 한 칸 걸어 보세요.

```sh
cargo run --quiet --locked -- --survival --manual-pickup --dangerous-pickups --shelter-item anvil --replay ',12.d'
```

모루를 들면 속도가 100에서 95로 낮아집니다. 모루를 줍고 한 칸 걷는 데 총 **2.06초**가 걸립니다.

### 배터리 충전과 방전

대피소 출발 지점에서 북쪽 한 칸에 빈 소형 배터리 두 개를 놓고 시작해 보세요.

```sh
cargo run --locked -- --survival --manual-pickup --shelter-item light_battery_cell
cargo run --quiet --locked -- --survival --manual-pickup --shelter-item light_battery_cell --replay ',5.,12.,13.;12c.;12u40.'
cargo run --quiet --locked -- --item-info light_battery_cell
```

시드 42에서 `,5.,12.,13.`을 입력하면 재킷을 입고 배터리 두 개를 줍습니다. `;12c.`으로 12번을 가득 충전하고
`;12u40.`으로 40만큼 방전하세요. **I**로 소지품을 열면 12번은 **60/100**, 13번은 처음과 같은 **0/100**입니다.
리플레이 전체에 **5초**가 걸립니다.

`;`를 누르고 번호로 소지한 배터리를 고르세요. 대피소 출발 지점과 주변 여덟 칸에서는 **C**로 충전할 수 있습니다.
어디서든 **U**로 시험 방전할 수 있습니다. 원하는 양을 1 이상으로 입력하고 Enter 또는 `.`으로 확인하세요.
입력량을 비워 두거나 가능한 양보다 큰 수를 입력하면 최대한 충전하거나 남은 전력을 모두 씁니다.
확인 전에는 실제로 바뀔 양과 예상 잔량이 표시됩니다.
한 번에 100점(기본 속도에서 1초)이 들고 실패하거나 취소하면 시간이 흐르지 않습니다.

소형 일회용 배터리(`light_disposable_cell`)는 300/300으로 시작해 0/300이 되어도 소지품에 남습니다. 재충전은 할 수 없습니다.
원자력 배터리의 시간 경과에 따른 자동 충전과 전자기기에 전력을 공급하는 기능은 아직 지원하지 않습니다.
다른 배터리를 소지해도 송신에는 창고의 중형 배터리가 필요합니다. 잔량이 0/500이어도 송신할 수 있습니다.

### 물 옮겨 담기

`--survival --water-kit`으로 시작하면 북쪽 한 칸에 볼트 방망이 두 개 대신 깨끗한 물이 든 플라스틱 병(12번)과
빈 수액 주머니(13번)가 놓입니다. `--water-kit`, `--armor-kit`, `--shelter-item`은 하나만 선택하세요.

```sh
cargo run --locked -- --survival --manual-pickup --water-kit
cargo run --quiet --locked -- --survival --manual-pickup --water-kit --replay ',12f13. ,12f13. ,5. ,13. ;13. ,13.'
```

주변 물건(`,`)이나 소지한 물건(`;`) 목록에서 물이 든 용기를 고르고 **F**를 누르세요.
주변에 있거나 소지한 용기 중 물을 받을 용기를 고르고 Enter 또는 `.`을 누르면 **250ml**를 따릅니다.
기본 속도에서 한 번 따르는 데 1초가 걸립니다.

시드 42에서 처음 `,12f13.`을 입력하면 깨끗한 물(14번)이 병에 절반 남고 수액 주머니에 옮긴 물에는 새 번호 15번이 붙습니다.
한 번 더 입력하면 병에 남은 물도 15번에 합쳐집니다. 이어서 가죽 재킷(5번)을 입고 수액 주머니를 줍습니다.
내려놓았다가 다시 주워도 물 500ml가 그대로 들어 있습니다. 리플레이 전체에 **6.27초**가 걸립니다.

생존 모드에서 수동 습득(`--survival --manual-pickup`)을 사용하면 재킷의 수납 한도가 적용됩니다.
두 용기를 모두 재킷에 넣고 시작하면 한 번만 따를 수 있습니다. 병은 항상 500ml를 차지합니다.
수액 주머니는 50ml에서 300ml로 늘어나고 두 번째로 따르면 550ml가 됩니다.
두 용기를 합치면 1,050ml로 재킷의 수납 한도인 1,000ml를 넘습니다. 병을 내려놓고 나머지 물을 따르세요.

### 대피소 아이템 선택하기

기본 설정으로 새 생존 임무를 시작하고 **W**를 누르면 북쪽 한 칸에 있는 볼트 방망이(`bat_metal_bolted`) 두 개를 함께 줍습니다.
`=`를 눌러 하나를 들어도 **I**로 확인한 소지 수량은 두 개입니다. 다시 `=`를 누르면 가방에 넣습니다.
기본 능력치에 방어구가 없을 때 손상되지 않은 볼트 방망이의 공격력은 **73**입니다. 한 번 휘두르는 데 **0.87초**가 걸리고 지구력을 **103** 씁니다.

`--list-items`는 생성 가능한 BN 아이템의 ID를 정렬해 한 줄에 하나씩 출력합니다. `--item-info ID`로 `copy-from` 상속과 수치 보정을 적용한 결과를 확인하세요.
볼트 방망이는 `bat`와 `bat_metal`을 거쳐 부피 1,750ml를 물려받습니다. 무게는 850g, 타격 수치는 33, 명중 보정은 2입니다.
`weapon`은 무기의 기본 수치를 보여 주며 무기로 쓸 수 없으면 `null`입니다. 볼트 방망이의 기본 공격 비용은 107점이고,
기본 생존자가 방어구 없이 한 손으로 휘두르면 87점이 듭니다.

```sh
cargo run --quiet --locked -- --list-items
cargo run --quiet --locked -- --item-info bat_metal_bolted
cargo run --quiet --locked -- --survival --shelter-item bullwhip_razor --replay "w=s ssss /s /s"
```

마지막 명령은 북쪽 칸에 채찍(`bullwhip_razor`) 두 개를 놓습니다. 하나를 들고 출발 지점으로 돌아와 남쪽 문을 연 뒤
`/s`로 두 번 공격합니다. 시드 42에서는 **8.76초** 만에 체력 **100**으로 첫 좀비를 처치합니다.

`--shelter-item ID`는 새 생존 임무에서만 쓸 수 있습니다. 상속용 `abstract`와 창고에 있는 임무용 배터리는 선택할 수 없습니다.
추가한 아이템 중 무기로 쓸 수 있는 `GENERIC` 아이템은 `=`로 장착하고, 기존 장비와 붕대는 원래 키를 씁니다.
수동 습득에서는 디지털 파일처럼 용기가 필요한 물건(`NO_DROP`)을 낱개로 주울 수 없습니다.
절단 피해와 명중 판정은 `--combat`에서 적용합니다. 대부분의 아이템별 특수 효과와 제작은 이식 중입니다.

### 장갑과 방패 착용하기

새 생존 임무를 `--armor-kit`으로 시작하면 북쪽 한 칸에 볼트 방망이 두 개 대신 가죽 장갑(12번), 목제 방패(13번),
오른손 펜싱 장갑(14번), 강판(15번), 목제 대형 곤봉(16번)이 놓입니다.

```sh
cargo run --quiet --locked -- --survival --armor-kit --replay "w;14e;13e;13]"
```

시드 42에서 `w`로 다섯 개를 모두 줍습니다. `;14e`로 펜싱 장갑을 끼고 `;13e`로 방패를 착용하세요.
방패는 부담이 작은 쪽에 자동으로 착용하며, 양쪽이 같으면 왼쪽을 선택합니다. 오른손에 장갑을 꼈으므로 처음에는 왼팔에 방패를 찹니다.
`;13]`으로 오른팔로 옮기고 `;13[`로 왼팔로 되돌릴 수 있습니다. 기본 속도에서 한 번 옮기는 데 **2.50초**가 걸립니다.
위 리플레이는 총 **5.50초**가 걸립니다. 현재 착용한 쪽을 다시 선택하면 시간이 흐르지 않습니다.
장비를 벗으려면 `;`와 번호를 입력한 뒤 **E**를 다시 누르세요.

펜싱 장갑은 오른손에 부담 4를 더합니다. 목제 방패는 착용한 쪽의 팔과 손에 각각 부담 15를 더합니다.
방패를 오른쪽으로 옮기면 왼손과 오른손의 부담이 **15/4에서 0/19**로 바뀝니다.
한손 작업에는 부담이 작은 쪽의 값을 쓰므로 창고 배터리를 다루는 비용이 **129점에서 125점**으로 줄어듭니다.
양손 작업에는 양쪽 부담을 더하므로 강판을 다루는 비용은 **269점**으로 같습니다.
리플레이 끝에 `;15.`을 붙여 강판을 내려놓으면 총 **8.19초**가 걸립니다.

가죽 장갑은 양손을 각각 95% 덮고 손마다 부담 10을 더합니다. 목제 방패의 피복률은 한쪽 팔과 손에 90%입니다.
해당 팔에 맞으면 재킷과 별도로 피해를 최대 3 줄입니다. 목제 방패를 차면 대형 곤봉처럼 양손이 필요한 무기를 들 수 없습니다.
목제 소형 방패(`--shelter-item shield_targe_wooden`)는 한쪽 팔만 55% 덮어 양손을 모두 쓸 수 있습니다.
착용한 방어구의 손상은 `--combat`에서 적용합니다. 일반 근접 공격은 손을 직접 겨냥하지 않습니다. 새 캠페인에서는 [방패로 공격을 막을 수 있습니다](#진압-방패로-공격-막기).

### 무기 손상 확인하기

**I**로 손에 든 무기의 상태를 확인하세요. 같은 종류의 무기가 여러 개라면 `;`를 누르고 번호로 하나씩 골라 비교할 수 있습니다.
야구 방망이 두 개 중 두 번째 방망이를 들고 대피소 밖의 좀비를 한 번 때려 보세요.

```sh
cargo run --quiet --locked -- --item-info bat
cargo run --quiet --locked -- --survival --weapon-wear always --shelter-item bat --replay 'w;13esssssss'
```

시드 42에서 `w`로 방망이 두 개를 줍고 `;13e`로 13번을 듭니다. **S**를 일곱 번 누르면 **8.90초**(890점)가 지나고
**체력 91**이 남습니다. 13번의 손상은 **1/4**이고 타격 수치는 26에서 23으로 줄어듭니다.
다음 공격의 피해량은 맨손 피해 40을 더한 **63**입니다. 12번은 여전히 **0/4**입니다.

새 생존 임무를 시작할 때 무기 마모 방식을 고를 수 있습니다.

- 기본값인 `--weapon-wear normal`은 BN의 규칙에 따라 무기 재질과 플래그, 힘, 민첩, 근접 전투 기술로 손상 확률을 계산합니다.
  기본 능력치로 야구 방망이를 휘둘러 적을 맞히면 **480분의 1** 확률로 방망이가 손상됩니다.
  임무 시드에서 마모와 적의 공격 판정에 쓸 난수를 서로 독립적으로 생성합니다.
- `--weapon-wear always`에서는 적을 맞힐 때마다 무기가 손상됩니다. 마지막 일격과 사거리가 긴 무기의 공격에도 적용됩니다.
  `UNBREAKABLE_MELEE`가 붙은 무기는 손상되지 않습니다.
- `--weapon-wear off`로 마모를 끕니다.

손상 단계가 오를 때마다 무기의 원래 타격 수치에서 10%씩 깎입니다. 야구 방망이는 **26 → 23 → 20 → 18 → 15**로 낮아집니다.
손상이 **4/4**여도 휘두를 수 있습니다. 다음 손상 판정이 나면 현재 타격 수치로 피해를 준 뒤 방망이가 부서집니다.
다른 무기를 직접 들기 전까지는 맨손으로 싸웁니다. 캠페인에서는 부서지기 전에 수리할 수 있습니다. 이미 부서진 무기에서 부품을 회수할 수는 없습니다.

### 걷기와 달리기

처음에는 걷습니다. 이동 화면에서 `!`를 누르면 달리고, 다시 누르면 걷습니다. 전환에는 시간이 들지 않습니다.
달리려면 지구력이 최대치의 **10%를 넘어야** 합니다. 한 걸음을 옮긴 뒤 지구력이 10% 이하면
그 턴의 지구력을 회복하기 전에 걷기로 돌아갑니다. 충분히 회복한 뒤 `!`를 누르면 다시 달릴 수 있습니다.

지구력이 가득 차고 짐이 안전 무게 한도 이내일 때 대피소 바닥을 직선으로 한 칸 걸으면 1초와 지구력 15가 듭니다.
달리면 0.50초와 지구력 105가 듭니다. 두 값 모두 자연 회복량을 제외한 소모량입니다.
달리는 중에도 문 열기와 장비 교체, 공격에 드는 시간은 각각의 기존 규칙을 따릅니다.

이번에는 달려서 첫 전투를 치러 보세요. 셸에서 `!`가 그대로 전달되도록 입력을 작은따옴표로 감쌉니다.

```sh
cargo run --quiet --locked -- --survival --replay '!aeddva sssssss'
```

**9.06초** 만에 전투를 마치면 **체력 95**, **지구력 8,996**이 남습니다.
같은 경로를 걸었을 때보다 4초가 짧아지고 지구력은 684만큼 더 씁니다.

### 대피소 안에서 도리깨로 공격하기

**R**로 다시 시작하세요. 서쪽으로 세 칸 이동해 **Z**로 목제 도리깨 `}`를 든 다음, 동쪽으로 세 칸 돌아오세요.
`s`를 네 번 눌러 남쪽 문을 열고 `/`와 `s`를 차례로 누르면 남쪽으로 두 칸 떨어진 좀비를 공격합니다.
체력이 10 남은 좀비가 한 칸 다가오면 `/s`를 한 번 더 눌러 처치하세요.

```sh
cargo run --quiet --locked -- --survival --replay "aaa z ddd ssss /s /s"
```

두 번 모두 대피소 안에서 제자리 공격을 합니다. **12.98초** 만에 **체력 100**으로 전투를 마칩니다.
도리깨는 대각선을 포함한 여덟 방향 중 선택한 방향에서 가장 가까운 적을 공격합니다.
닫힌 문이나 창문 같은 장애물 너머로는 공격할 수 없습니다. 공격할 대상이 없으면 시간이 흐르지 않습니다.

### 보급품을 챙기고 구조 신호 보내기

기본 체력 규칙에서는 붕대를 쓰면 체력을 즉시 최대 20 회복합니다. 기본 속도에서 치료에는 3초가 걸리며 그동안 좀비가 공격할 수 있습니다.
오두막 세 채에도 붕대가 각각 세 개씩 있습니다.
출발 지점에서 맨해튼 거리가 가장 짧은 오두막에는 붕대와 함께 여분의 무기나 방어구가 하나 있습니다.
지역 지도에서 `&`를 찾으세요. 시드 42의 C4 오두막 안에는 붕대 세 개와 방망이가 있습니다.
기본 설정에서는 `&` 칸에 들어서면 모두 줍습니다. 수동 습득에서는 근처에서 `,`를 눌러 고르세요.

**M**으로 지역 지도를 열고 B4 창고와 E2 중계탑을 찾으세요. **M**으로 지도를 닫고 **G**를 누르면
다음 목표까지의 도보 경로와 현재 이동 방식으로 걸리는 시간이 표시됩니다.
예상 시간에는 문을 여는 시간, 과적에 따른 속도 감소와 도중에 걷기로 돌아가는 경우(`달리기→걷기`)가 반영됩니다.
수동 습득, 장비 교체, 전투, 치료에 걸리는 시간은 따로 계산하세요.
기본 설정에서는 배터리 `*` 칸에 들어서면 자동으로 줍습니다. 수동으로 주울 때는 `,`를 사용하세요.
배터리를 가지고 중계기 `>`에 도착하면 배터리 하나를 사용해 송신합니다.

### 생존자 능력치와 지구력

`--survival`이나 `--encounter 지도ID`로 시작할 때 아래 옵션을 골라 쓸 수 있습니다.

| 옵션          | 범위                         | 기본값       | 효과                                                                   |
| ------------- | ---------------------------- | ------------ | ---------------------------------------------------------------------- |
| `--strength`  | 1~20                         | 8            | 힘이 높으면 지구력을 덜 쓰고 무거운 무기를 더 빨리 휘두를 수 있습니다. |
| `--dexterity` | 1~20                         | 8            | 민첩이 높으면 공격 시간이 짧아집니다.                                  |
| `--melee`     | 0~10                         | 0            | 근접 전투 기술이 높으면 공격 시간과 지구력 소모가 줄어듭니다.          |
| `--stamina`   | 0부터 BN 데이터의 최댓값까지 | 10,000(최대) | 시작 지구력을 정합니다.                                                |

지구력이 **25% 미만**(기본 데이터에서 2,500 미만)이면 화면에 **부족**이 표시되고 공격이 느려집니다.
지구력이 0이어도 공격할 수 있습니다. 이동하거나 공격하면 지구력을 쓰고, 이동 중에도 게임 시간이 1초 지날 때마다
20씩 회복합니다. 제자리에서 회복하려면 **.** 또는 **5**로 대기하세요.

근접 전투에 능숙하지만 지구력이 낮은 생존자로 첫 전투를 재생해 보세요.

```sh
cargo run --quiet --locked -- --survival --strength 12 --dexterity 14 --melee 6 --stamina 1250 --replay "aeddva sssssss"
```

**13.13초** 만에 전투를 마치면 **지구력 1,174**가 남습니다. 다음 공격에는 1.11초가 걸리고 지구력을 136 씁니다.

**I**로 소지품을 열면 현재 능력치와 방어구를 기준으로 무기를 비교할 수 있습니다.
아래 표는 손상되지 않은 무기의 피해량과 공격 한 번에 드는 **시간(초) / 지구력**입니다.
기본 능력치와 기본 속도에서 장갑과 방패를 착용하지 않고 지구력이 25% 이상일 때의 값입니다.
자연 회복량은 제외했습니다. 가죽 재킷은 팔을 보호하지만 무기를 휘두를 때 지구력이 더 많이 듭니다.

| 무기        | 피해 | 방어구 없음 | 가죽 재킷  | 케블라 조끼 |
| ----------- | ---- | ----------- | ---------- | ----------- |
| 맨손        | 40   | 0.56 / 50   | 0.71 / 110 | 0.66 / 50   |
| 야구 방망이 | 66   | 0.90 / 120  | 1.03 / 180 | 0.99 / 120  |
| 볼트 방망이 | 73   | 0.87 / 103  | 1.00 / 163 | 0.96 / 103  |
| 곤봉        | 48   | 0.72 / 75   | 0.87 / 135 | 0.82 / 75   |
| 목제 도리깨 | 70   | 0.99 / 150  | 1.12 / 210 | 1.08 / 150  |

### 조작법과 방어구

| 키                           | 동작                                                             |
| ---------------------------- | ---------------------------------------------------------------- |
| 방향키, WASD, hjkl, 숫자패드 | 이동. 닫힌 문은 한 번 밀어 열고 다시 이동하면 통과합니다.        |
| 7/9/1/3 또는 y/u/b/n         | 대각선 이동                                                      |
| `!`                          | 생존 모드에서 걷기와 달리기 전환                                 |
| 인접한 좀비 쪽으로 이동      | 제자리에서 근접 공격                                             |
| O 또는 C를 누른 뒤 방향키    | 문 열기 또는 닫기. Esc로 취소                                    |
| M / G                        | 황혼 계곡에서 지역 지도 열기·닫기 / 경로 안내 켜기·끄기          |
| I                            | 소지품 열기·닫기. 시간을 멈추며 Esc로도 닫을 수 있습니다.        |
| `,` / `;`                    | 주변 물건을 골라 줍기 / 소지한 물건을 내려놓거나 장착하기        |
| E                            | 야구 방망이 `/` 들기·넣기                                        |
| T                            | 곤봉 `)` 들기·넣기                                               |
| Z                            | 목제 도리깨 `}` 들기·넣기                                        |
| `=`                          | 대피소 북쪽 칸에서 주운 추가 근접 무기 들기·넣기                 |
| `/`를 누른 뒤 방향키         | 사거리가 긴 무기로 공격. Esc로 취소                              |
| V                            | 가죽 재킷 `[` 입기·벗기. 몸통과 양팔 피복률 90%, 최대 3 방어     |
| X                            | 케블라 조끼 `]` 입기·벗기. 몸통 피복률 85%, 최대 6 방어          |
| F                            | `,`와 `;` 목록에서 물 따르기. 그 외에는 붕대 사용 또는 부위 선택 |
| `;` 목록에서 C / U           | 생존 모드에서 선택한 배터리 충전 / 방전                          |
| P                            | 현재 임무 저장                                                   |
| . 또는 5                     | 100점 동안 대기(기본 속도에서 1초)                               |
| R / Q                        | 확인 후 같은 지도로 다시 시작 / 종료                             |

생존 모드에서는 소지품 화면에서도 **E**, **T**, **Z**, `=`, **V**, **X**, **F**를 쓸 수 있습니다.
무기, 재킷 또는 조끼, 장갑, 방패를 각각 하나씩 장착할 수 있습니다. 방망이를 들고 가방에 곤봉이 있을 때 **T**를 누르면 곤봉으로 바꿔 듭니다.
**T**를 다시 누르면 곤봉을 가방에 넣습니다.
기본 속도에서 장착·교체·해제에는 각각 1초가 걸립니다. 없는 장비의 키를 누르면 시간이 흐르지 않고 기존 장비도 그대로 유지됩니다.

좀비에게 맞을 때마다 몸통, 머리, 눈, 왼팔, 오른팔, 왼다리, 오른다리 중 한 부위가 선택됩니다.
방어구가 덮는 부위에 맞으면 피복률에 따라 매번 방어 여부를 판정합니다.
예를 들어 팔에 맞았을 때 가죽 재킷은 90% 확률로 피해를 최대 3 줄입니다. 케블라 조끼는 팔을 보호하지 않습니다.
기본 규칙에서는 어느 부위에 맞아도 같은 체력 표시줄에서 피해량만큼 체력이 줄어듭니다.

<details>
<summary>v0.5 방망이와 재킷을 장착하고 좀비 세 종류를 돌파하는 과정 보기 (24초)</summary>

![대피소에서 장비를 갖추고 첫 좀비를 처치한 뒤 창고와 다리를 거쳐 중계탑에서 송신하는 모습](crates/docs/gear.ko.webp)

시드 42에서 대피소 앞 좀비를 처치하고 붕대 하나를 썼습니다. 다리의 부패한 좀비와 중계탑의 강인한 좀비를 지나
208.06초 만에 체력 68, 처치 3마리로 송신에 성공했습니다.

</details>

<details>
<summary>v0.4 소지품 화면에서 저장하고 다시 불러와 치료하는 과정 보기 (19.2초)</summary>

![대피소에서 붕대를 줍고 첫 전투 뒤 저장한 다음 게임을 다시 열어 치료하고 배터리를 전달하는 모습](crates/docs/inventory.ko.webp)

시드 42에서 첫 좀비를 처치한 뒤 소지품 화면에서 저장했습니다.
다시 불러와 붕대 한 개를 쓰고 배터리를 전달해 204.06초 만에 체력 62로 송신에 성공했습니다.

</details>

<details>
<summary>v0.3 시드 42에서 첫 전투부터 구조 신호 송신까지 보기 (16.5초)</summary>

![대피소 문 앞의 좀비를 처치하고 창고에서 배터리를 챙긴 뒤 다리를 건너 중계탑에서 송신하는 과정](crates/docs/survival.ko.webp)

이 플레이에서는 대피소 앞 좀비까지 처치해 201.06초 동안 4마리를 잡았습니다.
`--route`로 얻은 경로는 첫 좀비를 피해 199.06초 동안 3마리를 잡습니다. 두 경우 모두 체력이 53 남습니다.

</details>

## 저장하고 이어서 플레이하기

물건을 검색 중이라면 먼저 `.`으로 입력을 마쳐야 **P**와 **Q**를 명령으로 쓸 수 있습니다.
**P**를 누르면 현재 폴더에 `crt-save.json`을 만듭니다. **Q**로 종료한 다음 아래 명령으로 이어서 플레이하세요.

```sh
cargo run --locked -- --load crt-save.json
```

불러온 뒤 **P**를 누르면 같은 파일에 저장합니다. `--save 경로`를 지정하면 **P**도 그 경로를 쓰고,
정상 종료할 때 자동으로 저장합니다. 대화형 터미널이 없을 때는 출력한 화면의 상태를, `--replay`에서는 마지막 입력까지 진행한 상태를 저장합니다.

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

CRT v0.211.0은 최대 32 MiB까지 월드와 캐릭터 상태를 직접 저장하며 v0.13.0~v0.210.0 저장 파일을 이어서 불러올 수 있습니다. 새 버전에서 이어 해도 게임을 시작한 버전의 규칙을 유지합니다.
v0.13.0~v0.18.0 저장 파일은 최대 1 MiB까지 저장 당시의 BN 데이터로 행동을 재생하고, 다시 저장할 때 새 형식으로 바꿉니다.
v0.13.0부터 v0.13.2까지의 임무는 무기 마모가 계속 `off`로 유지되고, 이후 임무는 저장한 마모 설정을 그대로 씁니다. 이전 저장본은 공통 체력 규칙을 유지합니다.
**v0.12와 그 이전 버전의 저장 파일은 불러오거나 덮어쓰지 않습니다.** 해당 버전의 `crt-save.json`이 있다면 새 경로를 지정해 시작하세요.

```sh
cargo run --locked -- --survival --save crt-v013.json
```

대화형 터미널 없이 저장과 불러오기를 시험하려면 다음 두 명령을 실행하세요.

```sh
cargo run --quiet --locked -- --survival --replay "w=i" --save demo-v013.json
cargo run --quiet --locked -- --load demo-v013.json --replay "="
```

첫 명령은 볼트 방망이 하나를 들고 소지품을 연 상태로 저장합니다. 두 번째 명령은 소지품 화면에서 이어서 방망이를 가방에 넣습니다.
방망이 두 개의 개별 번호와 소지 수량은 그대로이고 공격력은 73에서 40으로 돌아옵니다.
두 번째 명령에서는 `--save`를 생략했으므로 `demo-v013.json`은 그대로입니다.

`--load`, `--save`, `--autosave`는 일반 플레이와 `--replay`에서만 사용할 수 있습니다.
`--load`는 시드, 모드, 생존자 능력치, 지구력, 이동·습득 방식과 각 아이템의 번호·위치·수량·장착 상태를 복원합니다.
방패를 착용한 쪽, 무기 마모 설정과 무기별 손상 상태, 용기 속 내용물과 배터리별 잔량도 복원합니다.
물을 받을 용기를 고르거나 충전·방전할 양을 입력하다가 저장해도 그 화면에서 이어집니다.
**R**로 다시 시작하면 처음 지구력으로 돌아가 걷습니다. 플레이 중에는 먼저 확인을 묻고, `--replay`의 `r`은 묻지 않고 다시 시작합니다.
`--load`에는 `--seed`, `--survival`, `--campaign`, `--encounter`, `--sector`, `--ranged`, `--ranged-kit`, `--combat`, `--injuries`, `--wound`, `--shelter-item`, `--water-kit`, `--armor-kit`, `--weapon-wear`, 습득 옵션 두 가지 및 생존자 옵션 네 가지를 함께 지정할 수 없습니다.
저장 파일을 열 때는 저장 당시와 같은 BN 데이터를 사용하세요. CRT는 손상 여부를 확인한 뒤 구역별 지형 변화와 생존자, 적의 상태를 복원합니다.
저장 경로에 이미 파일이 있다면 유효한 CRT 저장 파일일 때만 교체합니다.
JSON 저장 파일은 BN 데이터 폴더 밖에 있는 기존 폴더에 만드세요.

## 다른 계곡과 평화 모드

```sh
cargo run --locked -- --survival --seed random
cargo run --locked -- --seed 42
cargo run --locked
```

첫 번째 명령은 새로운 120×120 계곡에서 생존 모드를 시작합니다. 같은 빌드와 데이터에서 화면의 시드 번호를
`random` 대신 입력하면 같은 계곡을 다시 플레이할 수 있습니다. 두 번째 명령은 좀비 없는 시드 42의 **평화 모드**입니다.
마지막 명령은 제한 시간 38초의 24×14 고정 임무 **황혼 중계소**를 시작합니다.
영어 화면은 `--lang en`으로 선택합니다. 대화형 터미널이 없으면 첫 화면만 출력하고 종료합니다.

<details>
<summary>v0.2 시드 42의 평화 모드 플레이 화면 보기</summary>

![지역 지도에서 경로를 확인하고 창고에서 배터리를 챙겨 중계탑에서 송신하는 과정](crates/docs/valley.ko.webp)

</details>

## 지도와 완주 경로 확인하기

```sh
cargo run --locked -- --help
cargo run --locked -- --survival --overmap
cargo run --locked -- --survival --demo
keys=$(cargo run --quiet --locked -- --survival --route)
cargo run --quiet --locked -- --survival --replay "$keys"
```

`--help`로 옵션과 조작법을 확인합니다. `--overmap`은 지역 지도를, `--demo`는 완주한 뒤의 화면을 보여 줍니다.
`--route`는 걸어서 완주하는 키 입력을 장비 장착과 전투까지 포함해 출력하고 시드 번호와 생존 모드 표시는 표준 오류로 보냅니다.
시드 42에서 기본 능력치로 이 경로를 따르면 **202.85초** 만에 좀비 두 마리를 처치하고 **체력 59**, 붕대 세 개를 남긴 채 송신합니다.

`--route`나 `--demo`에 `--manual-pickup`을 추가하면 물건을 직접 줍는 입력도 완주 경로에 포함됩니다.
시드 42에서 수동 습득 경로로 완주하면 **199.85초** 만에 좀비 두 마리를 처치하고 **체력 49**로 송신합니다.
모드, 습득 옵션, 시드와 시작 능력치를 같게 설정하고 `--replay`에 키 입력을 넘기면 최종 상태가 JSON으로 출력됩니다.
`--weapon-wear`, `--shelter-item ID`, `--water-kit`, `--armor-kit`을 사용했다면 같은 설정을 지정하세요.
생존 모드의 `survivor`에는 힘, 민첩, 근접 전투 기술, 현재 지구력(`stamina`)과 최대 지구력(`stamina_max`)이 나옵니다.
`load`에는 소지 무게와 한도(mg), 수납한 부피와 수납 한도(ml), 현재 속도가 나옵니다.
`movement.mode`는 걷기(`walk`) 또는 달리기(`run`)입니다. `movement.can_run`은 현재 달리기를 시작할 수 있는지,
`movement.auto_stopped`는 마지막 행동에서 자동으로 걷기로 돌아갔는지 나타냅니다.
예를 들어 `--survival --stamina 1116 --replay '!ad'`의 두 번째 걸음에서 지구력이 정확히 1,000이 되어 걷기로 바뀝니다.
이후 20을 회복해 지구력이 1,020이 되므로 두 값 모두 `true`입니다.
`equipment`에는 무기와 방어구, 공격력과 방어력, 다음 공격의 시간(`attack_cost`)과 지구력 소모량(`stamina_cost`)이 나옵니다.
무기의 사거리(`reach`)는 칸 수로, 재킷이나 조끼의 보호 부위(`covers`)는 목록으로, 피복률(`coverage`)은 백분율로 표시합니다.
공격 비용 `equipment.attack_cost`와 경과 시간 `elapsed_moves`는 100점이 게임 시간 1초입니다.
마지막 행동 중에 맞았다면 `last_hit.part`에 마지막으로 맞은 부위가, `last_hit.blocked`에 그때 막은 피해량이 나옵니다.
예를 들어 `--survival --replay "aeddva ssssss"`의 결과는 왼팔(`arm_l`)과 `3`입니다.
여기서 `s`를 한 번 더 누르면 반격받지 않고 좀비를 처치하므로 `last_hit`이 생략됩니다.
`zombies`에는 살아 있는 좀비마다 BN ID와 위치, 체력이 표시됩니다.
소지품이 있으면 `inventory`에 장착한 장비를 포함해 BN ID별 수량이 나옵니다.
생존 모드 또는 수동 습득을 사용할 때는 `item_instances`에 개별 물건마다 고유 번호(`instance`), BN 종류(`id`), 위치(`position`), 수량(`count`), 장착 여부(`equipped`)가 표시됩니다.
소지한 물건의 위치는 `null`이며 붕대 묶음의 수량은 남은 사용 횟수입니다.

`--armor-kit`을 사용하면 결과에 `"armor_kit": true`가 표시됩니다. 장갑이나 방패가 있는 임무에서는
`equipment.gloves`와 `equipment.shield`에 착용한 장비의 BN ID가 나옵니다.
방패를 착용하면 `equipment.shield_side`에 `left` 또는 `right`가 표시됩니다.
`equipment.encumbrance`에는 양손과 양팔의 부담이 `hand_l`, `hand_r`, `arm_l`, `arm_r`로 나옵니다.

생존 모드에서 `item_instances[].handling_cost`는 속도를 반영하기 전의 취급 비용입니다.
`two_handed`는 생존자가 그 물건을 다룰 때 양손이 필요한지 나타냅니다.
방어구는 `--item-info ID`와 `item_instances[].armor`에서 장착 위치(`slot`), 보호 부위(`covers`),
피복률(`coverage`), 방어력(`protection`), 부담(`encumbrance`)을 볼 수 있습니다.
예를 들어 목제 방패의 보호 부위는 착용 전에는 `arm_either`와 `hand_either`,
[방패 리플레이](#장갑과-방패-착용하기)처럼 오른쪽에 착용하면 `arm_r`와 `hand_r`입니다.

무기를 `--item-info ID`로 조회하면 손상 한도(`durability.max_damage`)와 재질의 손상 저항(`durability.chip_resistance`)이 나옵니다.
생존 리플레이의 `weapon_wear`는 마모 설정을 나타냅니다. `item_instances[].weapon_condition`에는 무기별 손상 횟수(`damage`),
한도(`max_damage`), 손상 단계(`level`, 0~4)와 현재 타격 수치(`bashing`)가 표시됩니다.
같은 항목의 `wear_one_in`이 480이면 적을 한 번 맞힐 때마다 480분의 1 확률로 손상되며, `null`이면 마모되지 않습니다.
마지막 행동에서 무기가 손상됐다면 `last_weapon_wear`에 종류(`id`), 번호(`instance`), 파괴 여부(`destroyed`)가 나옵니다.

배터리를 `--item-info ID`로 조회하면 `battery`에 용량(`capacity`), 초기 잔량(`initial`), 충전 가능 여부(`rechargeable`)가 나옵니다.
리플레이의 `item_instances[].battery`에는 개별 배터리의 `capacity`, 현재 잔량(`charges`), `rechargeable`이 표시됩니다.
최상위 `battery`는 임무용 배터리가 마지막으로 바닥에 놓였던 좌표입니다.

`--water-kit`을 사용하면 결과에 `"water_kit": true`가 표시됩니다. `item_instances`의 용기에는 용량(`capacity_ml`),
내용물을 포함한 무게(`weight_mg`), 용기가 차지하는 부피(`volume_ml`)가 나옵니다. 빈 용기의 `contents`는 `null`입니다.
액체가 들어 있으면 `contents`에 액체의 `instance`, `id`, `charges`(남은 횟수), `volume_ml`, `weight_mg`가 나옵니다.
`inventory`에는 액체를 별도로 집계하지 않습니다.

## BN 지도 미리보기

`--list-maps`에서 ID를 골라 `--mapgen`에 넘기면 24×24 구역의 지형과 가구를 볼 수 있습니다.
이 저장소의 BN 데이터에서 **이름 있는 아이템 그룹 2,828개**와 **기본 지도 생성 레코드 1,281개**를 읽습니다.
기본 목록의 **지도 ID는 2,261개**입니다. 중첩·회전 등을 지원하는 레코드 232개에서 ID 240개를 추가로 읽습니다. 기본 시드는 0입니다.

```sh
cargo run --locked -- --list-maps
cargo run --locked -- --mapgen radio_tower --seed 42
cargo run --locked -- --mapgen shipwreck_river_3 --seed 42 --spawns map
cargo run --locked -- --mapgen lab_escape_cells --spawns json
```

BN의 개별 배치(`item`, `monster`, `place_item`, `place_monster`)와 그룹 배치(`items`, `monsters`, `place_items`, `place_monsters`),
전리품 배치(`place_loot`)를 읽습니다. [탐험할 구역](#bn-구역-탐험하기)을 미리 보려면 같은 지도 ID와 시드를 쓰세요.
탐험의 기본 시드에 맞추려면 `--mapgen`에 `--seed 42`를 추가하세요. 미리보기에서 한 칸에 겹친 몬스터는
탐험을 시작하면 빈자리가 있는 만큼 주변으로 흩어집니다. 물건을 놓을 수 없는 벽 안에 표시된 아이템은
최대 두 칸 떨어진 곳으로 옮겨질 수 있습니다.

- `--spawns map`은 지도에 아이템과 몬스터를 표시하고 지도 아래에 각 배치의 상세 정보를 보여 줍니다.
  난파선 예시에서 (12, 9)의 `&`는 `razorclaw_roe × 5`와 `mon_razorclaw × 1`이 한 칸에 겹쳐 있다는 뜻입니다.
- `--spawns json`은 `spawns` 배열에 각 배치의 종류, BN ID, 위치, 수량을 기록합니다.
  왼쪽 위가 `[0, 0]`이며 오른쪽으로 갈수록 x가, 아래로 갈수록 y가 커집니다.
  아이템의 용기, 충전량, 손상 상태는 표시하지 않습니다.

```sh
cargo run --locked -- --check-data
cargo test --workspace --locked
```

`--data-dir 경로`로 다른 BN `data/json` 폴더를 지정할 수 있습니다.
[BN 빌드 환경](docs/en/dev/building/cmake.md)과 [just](https://just.systems/)가 있으면
`just crt-compare`로 C++ 엔진과 Rust 구현의 결과를 대조할 수 있습니다.
**전체 131,592건**에는 개체별 몬스터 플래그 번호 148건, 총기와 부품 7,877건, 일시 효과 39종의 능력치와 속도 보정 1,890건, 증상 규칙 648건, 제작법 42,055건, 분해법 8,828건, 캐릭터 생성 1,627건, 집중력과 기술 성장 165건, 음식과 음료 992종, 달력과 광량 2,285건, 지도 11곳의 지형과 가구 6,336칸, 근접 전투와 방어구 41,522건, 원거리 전투 1,186건, 부위별 체력·다리 부상과 이동·출혈·붕대에 관한 220건, 몬스터 631종의 능력치·종 분류·플래그·진영·시체 보존 기간과 초기 태도에 관한 10,727건,
사망 시 전리품 그룹과 죄수 좀비가 항상 떨어뜨리는 옷에 관한 7건,
장갑과 방패의 피복률·착용 방향·부담·물건 취급 비용·무기 장착 가능 여부·공격 비용에 관한 291건,
BN 무기 6종과 테스트용 무기 3종의 재질별 손상 저항·손상 단계·타격 수치·파괴와 예비 무기 상태에 관한 209건,
배터리 24종의 정의와 충전·방전 동작에 관한 109건,
용기의 용량·무게·부피와 담을 수 있는 액체, 수납 공간에 관한 42건,
물건에 손이 닿는 범위와 줍기·내려놓기 시간, 운반 한도와 과적 효과 93건,
아이템 8종의 상속 결과와 무기 성능 72건, 생존자 능력치·방어구·무기를 조합한 96가지 경우의 공격 시간과 지구력 소모량,
걷기·달리기의 소요 시간과 지구력 소모, 자연 회복과 자동 걷기 전환, 무기 피해량과 사거리, 부위별 피격 가중치, 방어구 두께와 피복률,
BN 지도 7개와 JSON으로 만든 임시 지도 2개의 고정 아이템·몬스터 배치 34건이 포함됩니다.

캠페인에서는 여러 층을 탐험하고 차량으로 이동하며 주민과 만나거나 전투를 벌입니다.
[BN 캐릭터와 모드](#bn-생존자를-데려오고-모드-사용하기)는 일부 기능을 지원합니다. 월드 생성과 전투에는 BN과 다른 규칙이 있습니다.
Rust 코드와 임무에는 Cataclysm 및 Bright Nights 기여자들의 원본과 같은
[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)을 적용합니다.
구성 요소별 별도 라이선스는 [LICENSE.txt](LICENSE.txt)에 있습니다.

## Rusty Twilight에 기여하기

이곳의 코드는 AI가 쓰고, 무엇을 만들지는 사람이 정합니다. AI가 작성한 PR을 권장하고, 사람이 직접 작성한 코드는 권장하지 않습니다. 사람은 목표를 정하고, 바뀐 게임을 플레이하고, 리뷰하고, 병합을 결정합니다. 정책과 실행할 검사는 [CONTRIBUTING.ko.md](CONTRIBUTING.ko.md)에 있습니다.

<details>
<summary>원본 Bright Nights 소개, 다운로드 및 C++ 빌드 안내</summary>

# 카타클리즘: 밝은 밤

<header align="center">
  <a><img src="docs/en/contribute/img/readme-title.png" title="우측 위부터 시계방향으로 Chaosvolt (x2), ExecutorBill, scarf005의 스크린샷"></a>

[![en][icon-en]][en] [![ko][icon-ko]][ko] [![ja][icon-ja]][ja]

</header>

[en]: ./README.md
[icon-en]: https://img.shields.io/badge/lang-en-red?style=flat-square
[ko]: ./README.ko.md
[icon-ko]: https://img.shields.io/badge/lang-ko-orange?style=flat-square
[ja]: ./README.ja.md
[icon-ja]: https://img.shields.io/badge/lang-ja-green?style=flat-square

카타클리즘: 밝은 밤은 포스트 아포칼립스 세계에서 벌어지는 공상과학 로그라이크입니다.

"좀비 게임"이라 불리기도 하지만, 그뿐만이 아닙니다. 험난하고, 절차적으로 생성되는 세계에서
살아남아야 합니다. 이제는 죽어버린 문명의 잔해를 뒤져 음식, 장비, 운이 좋다면 연료가 가득 찬 차량을
찾아 탈출하세요.

좀비, 거대 곤충, 킬러 로봇, 더 이상하고 치명적인 것들, 그리고 당신이 가진 것을 노리는 이들까지,
강력한 괴물들과 싸우거나 도망치세요.

카타클리즘을 멈출 방법을 찾거나.... 가장 강력한 괴물 중 하나가 되세요.

> 카타클리즘: 밝은 밤(Cataclysm: Bright Nights)은 카타클리즘: 어두운 나날(Cataclysm: Dark Days
> Ahead)의 포크입니다. [위키](https://docs.cataclysmbn.org/ko/game/changelog/)에서 어떤 차이가
> 있는지 확인하세요.

## 다운로드

### 실행 파일

[![Stable][stable-releases-badge]][stable-releases] [![Recent][all-releases-badge]][all-releases] [![Experiemental][experimental-badge]][experimental-releases]

### 소스 코드

[![Source Code][source-badge]][source] [![Zip Archive][clone-badge]][clone]

[stable-releases]: https://github.com/cataclysmbn/Cataclysm-BN/releases/latest "안정판 실행 파일 내려받기"
[stable-releases-badge]: https://img.shields.io/github/v/release/cataclysmbn/Cataclysm-BN?style=for-the-badge&color=success&label=안정판
[all-releases]: https://github.com/cataclysmbn/Cataclysm-BN/releases?q=prerelease%3Atrue&expanded=true "실험판 실행 파일 내려받기"
[all-releases-badge]: https://img.shields.io/github/v/release/cataclysmbn/Cataclysm-BN?style=for-the-badge&color=important&label=최신%20실험판&include_prereleases&sort=date
[experimental-releases]: https://github.com/cataclysmbn/Cataclysm-BN/releases/tag/experimental
[experimental-badge]: https://img.shields.io/github/v/release/cataclysmbn/Cataclysm-BN?style=for-the-badge&color=salmon&label=Experimental%20Release&include_prereleases&sort=date
[source]: https://github.com/cataclysmbn/Cataclysm-BN/archive/master.zip "소스 코드를 .zip 아카이브로 다운로드할 수 있습니다"
[source-badge]: https://img.shields.io/badge/ZIP%20아카이브로%20내려받기-black?style=for-the-badge&logo=github
[clone]: https://github.com/cataclysmbn/Cataclysm-BN/ "GitHub 저장소에서 클론할 수 있습니다"
[clone-badge]: https://img.shields.io/badge/저장소에서%20클론하기-black?style=for-the-badge&logo=github

## 빌드하기

- [Linux](docs/en/dev/building/cmake.md#unix-environment)와 [macOS](docs/en/dev/building/cmake.md#macos-environment)용 개발 환경을 준비합니다.
- [MSYS2](docs/en/dev/building/cmake.md#windows-environment-msys2)
- [vcpkg](docs/en/dev/building/vs_vcpkg.md)
- [CMake](docs/en/dev/building/cmake.md)

자세한 내용은 [공식 문서](https://docs.cataclysmbn.org/dev/building/cmake.html)를
참고해주세요.

## 기여하기

> 카타클리즘: 밝은 밤은 크리에이티브 커먼즈 저작자표시-동일조건변경허락 3.0 라이선스로 개발되고
> 있습니다. 소스 코드와 게임 내용물은 어떠한 목적으로든 사용, 수정, 재배포가 가능합니다. 자세한
> 내용은 <http://creativecommons.org/licenses/by-sa/3.0/>를 참고하세요. 일부 코드는 프로젝트와 함께
> 배포되지만, 다른 소프트웨어 라이선스에 따라 배포됩니다. 다른 소프트웨어 라이선스에 따라 배포되는
> 파일들은 각 파일에 라이선스 공지가 포함되어 있습니다.

[공식 사이트](https://docs.cataclysmbn.org/ko/contribute/contributing/)에서 자세한 내용을 확인할 수
있습니다. 이는 Bright Nights의 규칙이며, 이 저장소에는 [별도의 정책](CONTRIBUTING.ko.md)이 적용됩니다.

## 공식 사이트

게임플레이 및 개발 가이드는 [doc](./docs/) 디렉토리에 마크다운으로 작성되어
있습니다. 또는

- [공식 문서 사이트](https://docs.cataclysmbn.org/ko/)를 방문하거나
- [로컬에서 사이트를 빌드하고 실행](./docs/en/contribute/docs.md)할 수 있습니다.

## 커뮤니티

[![공식 문서](https://img.shields.io/badge/Docs-LightGray?style=for-the-badge&logo=astro)][docs]
[![Discussions](https://img.shields.io/badge/포럼에서%20토론하기-black?style=for-the-badge&logo=github)][discussion]
[![Discord](https://img.shields.io/discord/830879262763909202?style=for-the-badge&logo=discord&label=공식%20디스코드%20서버)][discord]
[![Discussions](https://img.shields.io/badge/CDDA%20모딩%20커뮤니티-green?style=for-the-badge&logo=discord)][modding]

[discussion]: https://github.com/cataclysmbn/cataclysm-BN/discussions
[discord]: https://discord.gg/XW7XhXuZ89
[modding]: https://discord.gg/B5q4XCa "비공식 DDA모딩 커뮤니티에도 BN 채널이 있습니다."
[docs]: https://docs.cataclysmbn.org "공식 BN 개발문서"

## 자주 묻는 질문

#### 튜토리얼이 있나요?

메인 메뉴의 **Special** 메뉴에서 찾을 수 있습니다. (코드 변경으로 인해 튜토리얼이 작동하지 않을 수
있습니다.) 게임 내에서도 `?` 키를 눌러 도움 메뉴에 접근할 수 있습니다.

#### 단축키를 어떻게 바꾸나요?

`?` 키를 누르고 `1` 키를 눌러 전체 단축키 목록을 확인할 수 있습니다. `+` 키를 눌러 단축키를 추가할
수 있고, `a-w` 키를 눌러 해당 행동을 선택한 후, 할당할 키를 누르면 됩니다.

#### 새 세계를 어떻게 시작하나요?

**World** 메뉴에서 새 세계를 생성할 수 있습니다. **Create World**를 선택하세요.

#### 버그를 발견했어요. 어떻게 해야 하나요?

디버그 메뉴에서
[버그 리포트](https://github.com/cataclysmbn/cataclysm-BN/issues/new?template=bug_report.yml)를
제출할 수 있습니다.

게임 내에서 `Submit a bug report on github`를 실행하여 이슈를 제출할 수 있습니다.

|      1. 옵션 (ESC) -> 디버그 메뉴 (a)       |                 2. 정보 (i)                 |
| :-----------------------------------------: | :-----------------------------------------: |
| ![](docs/en/contribute/img/readme-bug1.png) | ![](docs/en/contribute/img/readme-bug2.png) |
|           3. 버그 리포트 제출 (U)           |          4. 이슈 링크가 생성됩니다          |
| ![](docs/en/contribute/img/readme-bug3.png) | ![](docs/en/contribute/img/readme-bug4.png) |

`버전 및 환경 설정(Version and configuration)` 항목이 채워진 이슈가 브라우저에서 열립니다.

#### 제안을 하고 싶어요. 어떻게 해야 하나요?

[토론 페이지](https://github.com/cataclysmbn/cataclysm-BN/discussions/categories/ideas)에서
아이디어를 제안할 수 있습니다. 새 기능, 포팅 요청, 모드 아이디어, 무엇이든지요!

</details>
