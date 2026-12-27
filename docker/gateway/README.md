# Rusty Twilight 개인 월드 게이트웨이

등록된 사람만 플레이하거나 관전할 수 있는 별도 실행 구성입니다. 기본 `crt --web`이나 `docker-compose.yml`은 계속 개인 기기에서 쓰는 로컬 서버입니다. 이 문서의 구성도 호스트의 루프백에만 포트를 엽니다. 실제 도메인, 인증서 발급·회수 절차, 호스트 방화벽과 콘텐츠 권리를 검토하기 전에는 인터넷에 공개하지 마세요.

## 구성과 신뢰 범위

- 월드 하나에 게이트웨이 하나와 CRT 프로세스 하나를 둡니다. [Compose 설정](../../docker-compose.gateway.yml)은 게이트웨이의 HTTPS 포트만 호스트 `127.0.0.1`에 연결합니다. 게임은 이 두 컨테이너가 공유하는 네트워크 안의 `127.0.0.1:8080`에서만 대기합니다. 게임 포트를 추가로 게시하거나 이 네트워크 공간을 다른 컨테이너에 공유하지 마세요.
- TLS 1.3에서 클라이언트 인증서의 발급 체인을 확인합니다. 로그인하려면 해당 인증서의 SHA-256 지문이 이 월드의 권한 파일에도 있어야 합니다. 그 뒤에는 같은 인증서와 로그인 쿠키가 모두 필요합니다. 인증서가 없는 방문자에게는 게임 정보가 없는 로그인 안내만 표시합니다.
- 게이트웨이는 페이지·스크립트·상태 API·WebSocket에 같은 권한을 적용합니다. 브라우저의 호스트와 요청 출처를 확인하고, 승인한 역할로만 고정된 게임에 접속합니다. 게임으로 쿠키, 인증 헤더, 전달 헤더를 보내지 않습니다. 로그인과 로그아웃은 같은 출처의 POST로만 처리합니다. 초대 변경용 웹 API는 없습니다.
- 소유자는 플레이 또는 관전을 선택할 수 있습니다. 소유자가 `/?role=watch`에서 로그인하면 관전으로 돌아갑니다. 플레이어가 이미 있으면 새 플레이 요청에 `409`를 반환하고 기존 플레이어를 유지합니다. 초대받은 관전자는 관전만 가능합니다. 관전 링크 자체로는 입장할 수 없습니다.
- 기본 설정에서는 월드를 다시 실행해도 시작 메뉴가 열립니다. 소유자는 시나리오와 직업, 시작 위치를 선택해 새 캐릭터를 만들거나 **L**로 기존 게임을 이어갈 수 있습니다. 관전자는 대기 화면에서 기다리다가 게임이 시작되면 자동으로 합류합니다. 캐릭터 생성 목록, 미리보기, 게임 시작은 소유자에게만 허용합니다. 이어하기는 수동 저장과 자동 저장 중 더 최근 파일을 엽니다.
- 관전 화면은 지도와 기억한 지형, 보이는 사물·생물, 플레이어 위치, 체력, 동작 번호와 언어, 직접 요청한 조사 결과를 공유합니다. 지도에는 화면에 쓰는 스프라이트 식별자도 포함됩니다. 월드와 주민의 시드, 플레이어 장비 배열, 조준·부상·붙잡힘 정보, 경로·표식, 화면 메뉴·슬롯·로그를 덜어 냅니다. 관전자는 조사와 언어 변경만 게임에 전달할 수 있습니다. 다른 조작은 `read_only`로 거절합니다. CRT 자체의 관전자 권한 검사도 유지합니다.
- 게임 이미지는 `private-world` 단계를 사용하며 기본 기능만 빌드합니다. 브라우저는 문자로 지도를 그립니다. 게임 데이터에서는 JSON과 JSONC 파일만 복사합니다. `data/json` 아래의 추가 스프라이트, `data/mods`의 선택 모드, 타일셋과 음원 팩은 이 이미지와 게이트웨이 응답에서 제외합니다. 선택 모드가 필요한 저장은 기존 로컬 환경에서 재개하세요. 기존 로컬 이미지의 타일셋 배포 권리는 별도로 확인해야 합니다.

## 준비

Linux의 Docker Engine, Compose 플러그인, OpenSSL, `setfacl`을 사용합니다. 아래 명령은 저장소 루트에서 같은 Bash 세션으로 실행합니다. 예시는 사용자 네임스페이스 재매핑을 쓰지 않는 Docker를 기준으로 합니다. 재매핑된 환경은 컨테이너 UID 10002에 대응하는 호스트 UID를 사용하세요.

조직 또는 개인용 전용 발급 기관에서 다음 파일을 준비하세요. 예시의 `$HOME/crt-identity`는 저장소 밖의 개인 보관 디렉터리입니다. 시험용 인증서를 운영에 사용하지 마세요.

| 파일 | 용도 |
| --- | --- |
| `server.crt`, `server.key` | 서버 인증서 체인과 대응하는 개인 키. 아래 주소로 시험하려면 SAN에 `IP:127.0.0.1`이 필요합니다. |
| `clients.crt` | 클라이언트 인증서를 검증하는 전용 CA 공개 인증서 묶음 |
| `owner.crt` | 소유자 브라우저에 설치한 개인 인증서의 공개 부분 |
| `viewer.crt` | 초대할 관전자 인증서의 공개 부분. 관전자가 없으면 생략합니다. |

각 사용자는 자기 브라우저에 클라이언트 인증서와 대응하는 개인 키를 설치하고 서버 발급 기관을 신뢰해야 합니다. 클라이언트 키나 CA 개인 키는 서버 설정 폴더로 복사하지 마세요. 같은 호스트의 다른 포트에도 브라우저 쿠키가 전송될 수 있으므로 신뢰 범위가 다른 서비스는 서로 다른 호스트 이름을 사용하세요.

## 첫 월드 만들기

최초 한 번만 새 설정 폴더를 만듭니다. `alpha`와 `18443`은 아직 사용하지 않는 이름과 포트로 정하세요. 월드 이름은 볼륨과 프로젝트 이름에도 쓰이므로 다른 월드의 이름을 재사용하지 마세요. 아래 예시는 클라이언트 CA가 소유자와 관전자 인증서를 직접 발급한 경우입니다. 중간 인증 기관을 사용한다면 `openssl verify`에 신뢰하는 중간 체인을 `-untrusted`로 지정하세요. 검증은 OpenSSL 3에서 진행했습니다.

```bash
set -eu -o pipefail
umask 077
identity="$HOME/crt-identity"
export CRT_GATEWAY_WORLD=alpha
export CRT_GATEWAY_PORT=18443
export CRT_GATEWAY_AUTHORITY="127.0.0.1:$CRT_GATEWAY_PORT"
cfg=$(mktemp -d "$HOME/.crt-gateway.XXXXXXXX") || exit 1
export CRT_GATEWAY_CONFIG="$cfg"
openssl verify -purpose sslclient -CAfile "$identity/clients.crt" -no-CApath -no-CAstore "$identity/owner.crt" >/dev/null
install -m 0600 "$identity"/{server.crt,server.key,clients.crt} "$cfg/"
owner=$(openssl x509 -in "$identity/owner.crt" -outform DER | sha256sum | cut -d ' ' -f1)
printf 'world %s\nowner %s owner1 -\n' "$CRT_GATEWAY_WORLD" "$owner" > "$cfg/access"
setfacl -m u:10002:rx "$cfg"
setfacl -m u:10002:r "$cfg"/{server.crt,server.key,clients.crt,access}
compose=(docker compose --env-file /dev/null -p "crt-gateway-$CRT_GATEWAY_WORLD" -f docker-compose.gateway.yml)
"${compose[@]}" config --quiet
"${compose[@]}" up --build -d
"${compose[@]}" ps
```

설정 폴더 경로와 네 환경 변수는 다음 실행을 위해 개인 보관소에 기록하세요. 재시작할 때는 기존 설정과 같은 월드 이름으로 `up -d`를 실행합니다. `world`가 정상 상태가 되면 `https://127.0.0.1:18443/`에서 개인 인증서를 선택하고 로그인합니다. `-authority`는 브라우저에서 쓰는 소문자 호스트와 포트입니다. 표준 HTTPS 포트 443은 생략합니다. TLS를 중간에서 종료하는 프록시는 이 구성이 요구하는 브라우저 인증서를 대체할 수 없습니다.

## 관전 초대와 회수

권한 파일 `access`는 64 KiB 이하의 로컬 일반 파일입니다. 첫 줄은 `world alpha`처럼 월드를 선언합니다. 소유자는 정확히 한 명입니다. 한 인증서에 한 가지 역할만 부여합니다. 모든 지문은 소문자 16진수 64자리이고 파일 안에서 중복될 수 없습니다. 월드와 권한 ID에는 소문자 영문자 또는 숫자로 시작하는 1~48자의 영문 소문자·숫자·밑줄·하이픈을 사용할 수 있습니다. 각 권한의 ID는 달라야 합니다. 소유자 행은 `owner 지문 ID -`이고 관전 행은 `watch 지문 초대ID 만료시각`입니다. 만료는 RFC 3339를 사용합니다.

아래는 관전자 한 명을 2시간 초대하는 예시입니다. 같은 폴더에서 새 파일을 완성하고 읽기 권한을 준 뒤 이름을 바꿉니다. 원본을 열어 둔 채 조금씩 쓰면 불완전한 정책으로 판단해 연결이 종료될 수 있습니다. 이미 검증된 정책에서 시작하고 한 번에 한 명만 편집하세요. `invite1`은 처음 쓸 ID로 바꾸고, 취소할 때는 같은 ID를 확인합니다. 파일 대조와 교체는 하나의 트랜잭션이 아닙니다.

```bash
(
  set -euo pipefail
  umask 077
  test -f "$cfg/access" && test ! -L "$cfg/access" || exit 1
  openssl verify -purpose sslclient -CAfile "$cfg/clients.crt" -no-CApath -no-CAstore "$identity/viewer.crt" >/dev/null
  viewer=$(openssl x509 -in "$identity/viewer.crt" -outform DER | sha256sum | cut -d ' ' -f1)
  expiry=$(date -u --date='2 hours' +%FT%TZ)
  prior=$(sha256sum < "$cfg/access")
  next=$(mktemp "$cfg/.access.XXXXXXXX")
  trap 'rm -f -- "$next"' EXIT
  awk -v world="$CRT_GATEWAY_WORLD" -v fp="$viewer" -v grant=invite1 -v expiry="$expiry" '
    NR == 1 { if ($0 != "world " world) exit 1; print; next }
    NF == 0 { next }
    NF != 4 || ($1 != "owner" && $1 != "watch") || $2 == fp || $3 == grant { exit 1 }
    $1 == "owner" { owners++ }
    { print }
    END { if (owners != 1) exit 1; print "watch", fp, grant, expiry }
  ' "$cfg/access" > "$next"
  test "$(wc -c < "$next")" -le 65536
  setfacl -m u:10002:r "$next"
  test "$(sha256sum < "$cfg/access")" = "$prior"
  mv -T "$next" "$cfg/access"
)
```

초대를 취소하면 해당 관전자의 기존 연결도 종료됩니다. 다른 월드의 탭에는 영향을 주지 않습니다. 같은 월드에서 같은 브라우저 세션을 공유하는 탭들은 로그아웃하면 함께 종료됩니다. 재초대 때에는 새 초대 ID를 사용하세요. 기존에 받은 정보까지 회수할 수는 없습니다.

```bash
(
  set -euo pipefail
  umask 077
  test -f "$cfg/access" && test ! -L "$cfg/access" || exit 1
  prior=$(sha256sum < "$cfg/access")
  next=$(mktemp "$cfg/.access.XXXXXXXX")
  trap 'rm -f -- "$next"' EXIT
  awk -v world="$CRT_GATEWAY_WORLD" -v grant=invite1 '
    NR == 1 { if ($0 != "world " world) exit 1; print; next }
    NF == 0 { next }
    NF != 4 || ($1 != "owner" && $1 != "watch") { exit 1 }
    $1 == "owner" { owners++ }
    $1 == "watch" && $3 == grant { removed++; next }
    { print }
    END { if (owners != 1 || removed != 1) exit 1 }
  ' "$cfg/access" > "$next"
  setfacl -m u:10002:r "$next"
  test "$(sha256sum < "$cfg/access")" = "$prior"
  mv -T "$next" "$cfg/access"
)
```

## 세션과 장애 처리

- 세션은 메모리에서 관리합니다. 월드별 `__Host-crt-<world>` 쿠키에 `Secure`, `HttpOnly`, `SameSite=Strict`와 `Path=/`를 지정합니다. 기본 수명은 1시간이고 인증서나 초대의 만료 시한을 넘지 못합니다. 인증서당 최대 8개, 월드당 최대 256개 로그인 세션을 허용합니다. 한도에 도달하면 `429`를 반환합니다.
- 요청과 양방향 메시지를 전달하기 전에 권한을 다시 읽습니다. 유휴 연결도 250 ms 간격으로 검사합니다. 폐기한 세션은 권한 파일이 복구되거나 관전자를 다시 등록해도 되살아나지 않습니다. 브라우저는 자동 재시도를 중단하고 이전 게임 화면을 지웁니다. 권한 파일은 응답 지연이 긴 네트워크 파일 시스템에 두지 마세요.
- 로그아웃 때 게임 쪽 연결은 바로 끊습니다. 브라우저 쪽에서는 이미 쓴 메시지의 처리를 마친 뒤 종료 코드를 보냅니다. 아직 쓰지 못한 데이터는 전송을 중단합니다. 실제 전송 도중에 네트워크가 끊어지면 종료 코드가 전달되지 않을 수 있습니다. 이 경우 클라이언트는 상태 API로 접근 권한을 다시 확인합니다.
- 페이지와 정적 파일은 게임 서버가 응답을 시작하기 전에 시간 초과가 발생하면 권한을 다시 확인하고 한 번만 더 요청합니다. 두 시도에는 합계 10초의 제한을 적용합니다. 상태 조회, 캐릭터 생성, 인증 요청과 WebSocket 연결은 이 방식으로 재시도하지 않습니다. 미리보기와 게임 시작에는 같은 출처에서 보낸 4 KiB 이하의 JSON만 허용합니다. 다른 탭에서 이미 게임을 시작하는 중이면 `409`를 반환합니다.
- 서버 인증서와 CA 묶음은 기동 시 읽습니다. 개인 인증서를 분실한 경우 해당 지문을 바로 삭제하거나 교체하세요. 발급 기관·서버 키 교체 시에는 두 서비스를 함께 재기동하고 재로그인과 저장 복구를 확인하세요.
- 게이트웨이는 1분 단위로 연결 수, HTTP 거부 상태별 건수, 회수와 과부하 건수, 플레이어가 받은 자동 저장 실패와 슬롯 오류 건수를 집계합니다. 종료 시 쓰기 실패처럼 브라우저에 전달되지 않은 오류는 이 집계에 들어가지 않습니다. 게임 컨테이너는 로컬 파일 진단이 로그 수집기로 전송되지 않도록 구성했습니다. 운영자는 디스크 여유 공간, 프로세스 종료 상태와 별도 백업을 점검해야 합니다.

| 상황 | 새 요청 | 열린 WebSocket |
| --- | --- | --- |
| 로그아웃·세션 만료 | `401` | `4401` |
| 초대 만료·철회·역할 변경 | 권한이 없으면 `403` | `4403` |
| 권한 파일 누락·오류·월드 불일치 | `503` | `4503` |
| 플레이어 중복 | `409` | 기존 연결 유지 |

## 저장과 복구

자동 저장에서 재개하면 수동 저장·불러오기에 성공할 때까지 수동 슬롯을 보호합니다. 이 경우 마지막 입력이 자동 저장에만 남을 수 있습니다. 아래 예제는 기본 수동 슬롯 하나를 확인합니다. 다른 슬롯과 자동 저장, 각 백업은 별도의 새 경로에서 독립적으로 검증하세요.

월드 이름별로 `crt-gateway-<world>-saves` 볼륨을 사용합니다. `private-world`는 저장 디렉터리의 `flock`을 먼저 획득해야 실행됩니다. 같은 볼륨에 두 번째 작성자가 진입하면 시작에 실패합니다. 이 잠금은 같은 규칙을 따르는 프로세스 사이에서만 유효합니다. 관리자 권한으로 파일을 직접 편집하거나 잠금을 생략한 다른 이미지를 같은 볼륨에 연결하지 마세요.

1. 접근을 중단할 때에는 `"${compose[@]}" stop`으로 게임이 마지막 입력을 저장할 시간을 줍니다. 컨테이너와 볼륨을 제거하지 마세요.
2. 수동 슬롯, 추가 슬롯, 자동 저장과 각 `.bak`를 모두 같은 시점에 복사합니다. 원본은 보존하고 별도의 복사본으로 재개를 검사합니다.
3. 손상된 파일을 `--load`하면 유효한 백업을 읽을 수 있습니다. 출력은 항상 비어 있는 새 경로로 지정합니다. 기존 파일을 덮어쓰는 시도는 거부될 수 있습니다. 지원하지 않는 저장 버전이나 다른 게임 데이터는 원래의 실행 환경을 먼저 복구해야 합니다.

```bash
"${compose[@]}" stop
copy=$(mktemp -d)
mkdir "$copy/snapshot"
container=$("${compose[@]}" ps -aq world)
docker cp "$container:/var/lib/crt/." "$copy/snapshot/"
(cd "$copy/snapshot" && sha256sum -- * > "$copy/before.sha256")
cargo build --locked --release --bin crt
target/release/crt --data-dir data/json --load "$copy/snapshot/campaign.json" \
  --replay '' --save "$copy/recovered.json" >/dev/null
(cd "$copy/snapshot" && sha256sum --check "$copy/before.sha256")
```

검증한 저장만 새 월드의 비어 있는 볼륨으로 옮기고 소유자와 권한을 확인하세요. 일반 종료에는 `"${compose[@]}" down`을 사용합니다. `down -v`는 저장 볼륨도 삭제하므로 실제 월드에는 사용하지 마세요. 게임 안에서 종료를 선택한 뒤 다시 플레이할 때는 `"${compose[@]}" up -d`로 게임을 시작하세요.

## 개발용 검증

별도 Go 모듈을 사용하므로 로컬 Rust 클라이언트에는 Go가 필요하지 않습니다. 게이트웨이 검증에는 Go 1.27.5, Linux와 C 컴파일러가 필요합니다. 아래 명령은 테스트마다 임시 인증서와 별도 합성 월드를 만들고, 지정된 게임 데이터만 읽습니다. `CRT_TEST_BIN`과 `CRT_TEST_DATA`를 모두 생략하면 실제 게임에서 캐릭터를 생성하고 두 월드의 저장을 확인하는 연동 시험을 건너뜁니다.

```bash
cargo build --locked --release --bin crt
export CRT_TEST_BIN="$PWD/target/release/crt"
export CRT_TEST_DATA="$PWD/data/json"
gateway_dir=$(mktemp -d)
(
  cd docker/gateway
  go mod verify
  go vet -mod=readonly ./...
  go test -race -mod=readonly -count=1 -timeout=4m -v ./...
  go build -mod=readonly -trimpath -o "$gateway_dir/gateway" .
)
bash crates/scripts/check-web.sh
```

브라우저 검증에는 Node.js 24, OpenSSL, Playwright와 Chromium·Firefox·WebKit이 필요합니다. `CRT_PLAYWRIGHT_DIR`에 Playwright 패키지의 절대 경로를 지정합니다. 설치된 Chrome을 쓰려면 `CRT_CHROME_BIN`도 지정합니다.

```bash
export CRT_PLAYWRIGHT_DIR="${CRT_PLAYWRIGHT_DIR:-$PWD/crates/scripts/ci/node_modules/playwright}"
node crates/scripts/check-web-gateway.mjs "$CRT_TEST_BIN" "$gateway_dir/gateway"
node crates/scripts/check-web-slots.mjs "$CRT_TEST_BIN"
```
