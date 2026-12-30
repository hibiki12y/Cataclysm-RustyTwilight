# crt.dream-journey.io 게스트 서비스

[게스트용 Compose](../../docker-compose.guest.yml)는 게임 서버 `guest`와 Cloudflare 커넥터 `tunnel`을 함께 실행합니다.
[공개 게스트 로비](https://crt.dream-journey.io/)에서 가입이나 로그인 없이 게임을 시작할 수 있습니다.

- **U 직접 만들기**에서 시나리오와 직업, 시작 위치, 능력치와 특성을 고릅니다. **개요**에서 이름과 장비를 확인한 뒤 **게임 시작**을 누르세요.
- **P**로 이 브라우저에 저장한 캐릭터 프리셋을 불러옵니다. **R**로 시나리오와 캐릭터를 무작위로 뽑아 수정할 수도 있습니다.
- **D**는 기본 시나리오, **O**는 무작위 시나리오에서 새 생존자로 바로 시작합니다.
- **Esc → 저장 후 종료**로 로비에 돌아옵니다. 같은 브라우저에서 **L 이어하기**를 눌러 캐릭터를 고르세요.

## 운영 구성

[대시보드 관리형 터널 토큰](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/remote-tunnel-permissions/)으로
커넥터를 실행할 수 있습니다. 공개 경로와 DNS는 대시보드에서 별도로 등록합니다.

```text
브라우저 → HTTPS / WSS → Cloudflare → Tunnel → cloudflared 컨테이너
                                              ↓
                                     127.0.0.1:8080 → CRT 게스트 컨테이너
```

## 1. Compose 실행

Linux 호스트에서 Docker Compose와 Python 3를 사용합니다. 아래 명령은 저장소 루트에서 Bash로 실행합니다.
`.env`에 `CLOUDFLARE_TOKEN`이 이미 있다면 같은 파일을 사용하세요.
새로 설치할 때는 [Networking → Tunnels](https://dash.cloudflare.com/?to=/:account/tunnels)에서
**Create a tunnel**로 이 게임 전용 터널을 만들고, **Overview → Tunnel token**에서 복사한 토큰만
`CLOUDFLARE_TOKEN` 값으로 저장합니다. 토큰에 접근할 수 있는 사람은 누구나 커넥터를 실행할 수 있습니다.
환경 파일의 읽기 권한을 제한하고 채팅, 명령행, Git과 로그에 값을 남기지 마세요.

```bash
unset CLOUDFLARE_TOKEN CRT_PUBLIC_HOST CRT_GUEST_MAX_USERS
env_file="$PWD/.env"
compose=(docker compose --env-file "$env_file" -f "$PWD/docker-compose.guest.yml")
"${compose[@]}" config --quiet
"${compose[@]}" up --build -d --wait --wait-timeout 120
"${compose[@]}" ps
python3 docker/guests/check-origin.py
```

환경 파일이 다른 작업 디렉터리에 있으면 위의 `env_file`에 그 파일의 절대 경로를 지정합니다.
이미 실행 중인 서비스는 `ps`와 점검 명령만 실행하세요. **게임 컨테이너가 재생성되면 임시 저장이 사라집니다.**

- `guest`와 `tunnel`이 모두 healthy인지 확인합니다. `tunnel`의 상태 검사는 Cloudflare 연결을 확인합니다.
  도메인과 경로가 등록되기 전에도 healthy가 될 수 있습니다. 공개 확인은 4단계에서 합니다.
- 호스트에는 게임 포트 **127.0.0.1:8080**만 열립니다. 기본 검사에서 `/`와 `/api/lobby/status`는
  HTTP 200, `/ws/lobby`는 101을 반환합니다. 검사는 게임이나 저장 파일을 만들지 않습니다.
  8080을 이미 사용 중인 서비스가 있다면 임의로 중단하지 마세요. 외부 포트 포워딩은 필요 없습니다.
- 두 컨테이너는 `network_mode: service:guest`로 같은 네트워크를 사용합니다.
  커넥터는 컨테이너 내부의 127.0.0.1:8080으로 원본에 접속합니다.
  상태 검사 포트 2000은 이 네트워크 내부에서만 열립니다. 별도의 호스트 커넥터는 필요 없습니다.
- Compose는 `CLOUDFLARE_TOKEN`을 커넥터에만 `/run/secrets/tunnel_token` 파일로 제공합니다.
  실행 계정은 UID 65532이고 권한은 0400입니다. 토큰을 실행 인자나 컨테이너 환경 변수에 넣지 않습니다.
  환경 변수 기반 시크릿을 생성하기 위해 커넥터의 파일 시스템은 쓰기가 가능합니다.
  Docker 관리자에게는 파일을 읽을 수 있는 권한이 있으므로 컨테이너 내보내기와 `config --environment` 출력 공유를 피하세요.
- 게임은 읽기 전용 루트에서 `--lobby --lobby-guests`로 실행합니다. `private-world` 이미지는
  타일셋과 음원을 포함하지 않습니다. 게스트용 Compose가 호스트의 `./gfx`와 `./sound`를 읽기 전용으로 연결합니다. 첫 접속을 빠르게 하려면
  `docker build --target tile-export --output type=local,dest=out/tiles .`로 WebP를 더한 사본을 만들고 `CRT_TILES=./out/tiles`로 실행합니다. 개인용 `--web`, 계정 로비, 인증서
  게이트웨이와 QA 좌석은 이 터널에 연결하지 마세요.
- 토큰 없이 로컬 원본만 시험할 때는 `docker compose --env-file /dev/null -f docker-compose.guest.yml up --build -d --wait guest`를 사용합니다.
  실제 게스트 플레이에는 HTTPS가 필요합니다. `CRT_PUBLIC_HOST`를 변경하는 경우 포트와 경로 없이
  DNS 이름 하나만 지정하고, 공개 경로와 검사 시 `--hostname`에도 같은 이름을 사용합니다.

## 2. Cloudflare Access와 에지 설정

[Zero Trust](https://one.dash.cloudflare.com/)에서 **Access controls → Access settings**의
**Block traffic to all domains in this account**와 **Applications**의 호스트 및 경로 정책을 확인합니다.

| 현재 정책 | 처리 방법 |
| --- | --- |
| 계정 전체 차단이 꺼져 있고 해당 주소와 일치하는 앱이 없음 | 이 주소에는 Access 앱을 추가하지 않습니다. |
| 계정 전체 차단이 켜져 있거나 `*.dream-journey.io`에 보호 정책이 있음 | 기존 보호를 유지하고 게임 주소 한 개에만 아래 예외를 만듭니다. |
| 같은 주소에 앱이 이미 있음 | 이 앱이 게임 전용인지 확인합니다. 공유 앱의 다른 호스트나 관리용 경로는 공개하지 마세요. |

예외가 필요한 경우 **Access controls → Applications → Create new application → Self-hosted and private**
에서 **Add public hostname**을 선택합니다. Subdomain에 `crt`, Domain에 `dream-journey.io`를 입력하고
Path를 비웁니다. 이 앱 전용 정책에 **Action → Bypass**, **Include → Everyone**을 지정합니다.
이 정책은 Access 인증과 Access 요청 기록을 건너뜁니다. 기존 경로별 앱이 더 우선할 수 있으므로
`/play`, `/api/`, `/ws/`와 정적 파일 경로에서 로그인을 요구하는 앱이 있는지 확인합니다.

- 이 호스트에만 HTTP → HTTPS 리디렉션을 적용합니다. 유효한 에지 인증서와 WebSockets 사용 설정을 확인합니다.
- **Caching → Cache Rules**에서 `http.host eq "crt.dream-journey.io"` 조건으로 **Bypass cache**를 적용합니다.
- **Security rules → Rate limiting rules**에서 게임 시작 경로에 요청 제한을 둡니다.
  지원되는 요금제에서는 `(http.host eq "crt.dream-journey.io" and http.request.uri.path eq "/api/lobby/play")`를
  사용하세요. 경로만 선택할 수 있으면 같은 영역의 다른 서비스에 미칠 영향을 먼저 확인하세요.
  초기 예시로 IP당 10초에 10건을 넘으면 10초간 차단하고 공유 네트워크에서의 오탐과 서버 부하를 관찰합니다.
  WebSocket 연결이 성립한 뒤의 게임 명령은 Cloudflare WAF의 검사 범위 밖입니다.

## 3. 대시보드에서 공개 경로 등록

[Networking → Tunnels](https://dash.cloudflare.com/?to=/:account/tunnels)에서 **위 토큰을 발급한 터널**을
선택합니다. 다른 서버에 같은 커넥터가 있다면 거기로도 요청이 전달될 수 있습니다.
원본 주소와 Access 정책이 이 게임용인지 먼저 확인하세요.

터널이 연결되면 **Routes → Add route → Published application**에서 아래 값을 입력합니다.
게임 주소의 기존 레코드를 덮어쓰지 마세요. 경로와 DNS를 적용하면 외부에서 접속할 수 있습니다.

| 항목 | 값 |
| --- | --- |
| Subdomain | `crt` |
| Domain | `dream-journey.io` |
| Path | 비움 |
| Service Type / URL | `HTTP` / `127.0.0.1:8080` |
| HTTP Host Header | `crt.dream-journey.io` |
| Disable Chunked Encoding | **On 권장**. CRT는 요청 본문을 Content-Length로 읽습니다. |
| Protect with Access | **Off**. 익명 방문자에게 Access JWT를 요구하지 않습니다. |

[검사용 경로 규칙](cloudflared.yml)은 위 호스트와 원본 주소를 로컬에서 확인하기 위한 예시입니다.
대시보드에서 관리하는 터널에는 대시보드에 저장한 경로가 적용됩니다. 파일을 업로드할 필요가 없습니다.

공개 경로가 정상이라면 `/ws/lobby`와 `/ws/room/…`에 별도 호스트나 포트가 필요 없습니다.
DNS가 자동 생성되지 않으면 기존 레코드와 충돌하는지 대시보드에서 확인합니다.

## 4. 실제 공개 확인과 중지

```sh
python3 docker/guests/check-origin.py --public
```

이 옵션은 공개 DNS와 신뢰할 수 있는 TLS 인증서를 사용합니다. HTTP에서 같은 호스트의 HTTPS로
이동하는지 검사하며 로그인 페이지로의 리디렉션을 따라가지 않습니다. 브라우저 보호 헤더, 게스트 쿠키 없이
열람 가능한 로비, 상태 응답의 `no-store`와 WebSocket 연결을 확인합니다. 점검은 임시 저장을 만들지 않습니다.
외부 네트워크의 새 브라우저에서 게임 시작, 관전, 저장, 로비로 돌아온 뒤 이어하기와 임시 저장 삭제를 확인합니다.
게임 화면에서도 `/ws/room/…`에 WSS 연결이 성립해야 합니다.

| 증상 | 확인할 항목 |
| --- | --- |
| 로그인 또는 1050 오류 | Access의 계정 전체 차단, 게임 앱의 Bypass, 더 구체적인 경로 정책 |
| 502 또는 1033 | 터널 커넥터 상태, 호스트의 8080 포트와 원본 검사 결과 |
| 페이지는 열리지만 시작 실패 | HTTPS, 쿠키 허용 여부, Host와 Origin, Disable Chunked Encoding, WAF 이벤트 |
| 503 | 게임 방과 소켓 정원, 임시 저장 사용량, 메모리 한도 |

### 공개 중단과 토큰 교체

1단계에서 설정한 Bash 배열을 그대로 사용합니다. 이 터널이 게임 전용이면
커넥터만 멈춰 공개 연결을 차단하고, 게임 서버와 임시 저장은 만료 시간까지 유지할 수 있습니다.
호스트가 여러 개라면 해당 터널의 다른 커넥터로도 요청이 전달되는지 먼저 확인하세요.

```bash
"${compose[@]}" stop tunnel
"${compose[@]}" up -d --no-deps --wait tunnel
```

토큰을 교체할 때는 발급한 새 값을 비공개 환경 파일에 저장하고 커넥터만 재생성합니다.
환경 변수 기반 시크릿은 기존 컨테이너를 단순히 다시 시작하면 변경되지 않을 수 있습니다.

```bash
"${compose[@]}" up -d --no-deps --force-recreate --wait tunnel
```

영구적으로 공개를 중단하려면 대시보드에서 이 게임의 공개 경로와 전용 DNS 레코드만 해제합니다.
**`"${compose[@]}" down`으로 게임까지 종료하면 모든 임시 저장이 사라집니다.**

## 이용자 데이터와 한도

- 로비를 열거나 캐릭터를 미리 보는 동안에는 세션 쿠키를 발급하지 않습니다. 첫 저장이 성공한 뒤 발급하는 `__Host-crt_guest`는
  Secure, HttpOnly, SameSite=Strict 속성이 있는 브라우저 세션 쿠키입니다. 쿠키는 다른 사람에게 공유하지 마세요.
- 최초 플레이 연결을 하지 않으면 60초 후 세션이 만료됩니다. 플레이어 연결이 끊기면 같은 브라우저와 쿠키로
  30분간 이어할 수 있습니다. 유휴 방은 5분 뒤 닫히지만, 세션이 만료될 때까지 **L 이어하기**에서 저장한 캐릭터를 다시 열 수 있습니다.
  로비 탭이나 관전자 연결은 저장 기한을 연장하지 않습니다. 쿠키를 지우면 복구할 수 없습니다.
- 세션마다 캐릭터를 4명까지 임시 저장할 수 있습니다. 한도에 도달하면 기존 캐릭터로 이어가거나 임시 저장을 모두 삭제한 후 새 게임을 시작하세요.
- **임시 저장 삭제**를 누르면 해당 세션의 모든 캐릭터를 삭제하고 열려 있는 방의 연결을 종료합니다.
  마지막 저장 작업이 끝나면 그 사용자의 디렉터리를 제거합니다. 관전은 공개되며 채팅 쓰기는 꺼져 있습니다.
  **개요 → 프리셋 저장**으로 브라우저에 보관한 설정은 그대로 남습니다. 공용 기기에서는 **P**로 프리셋 목록을 열어 따로 삭제하세요.
  방 이름, 생존자 이름, 진행 정보와 최근 결과가 로비에 표시됩니다. 최근 결과 목록은 최대 50개이며 서버 재시작 시 비워집니다.
- 기본 정원은 로비 탭, 플레이어와 관전자를 합한 WebSocket 32개입니다. 보관 중인 게스트 세션은 최대 128개입니다.
  정원이 처리 성능을 보장하지는 않습니다. 필요하면 `CRT_GUEST_MAX_USERS`를 1~32 사이로 낮춥니다.
- 서버는 `/var/lib/crt`의 512 MiB tmpfs만 저장 공간으로 사용합니다. 영구 저장 볼륨은 연결하지 않습니다.
  실행 중인 컨테이너의 메모리와 임시 저장량을 관찰하세요. 재시작이나 업데이트 전에 접속자에게 안내합니다.

## 라이선스

Cataclysm과 Bright Nights 기여자들의 원본을 바탕으로 만든 Rusty Twilight의 게임 코드와 임무에는
[CC BY-SA 3.0](https://creativecommons.org/licenses/by-sa/3.0/)이 적용됩니다.
구성 요소별 조건은 [LICENSE.txt](../../LICENSE.txt)에서 확인할 수 있습니다.

## Cloudflare 공식 참고 문서

[공개 경로](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/get-started/create-remote-tunnel/) ·
[원본 옵션](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/origin-parameters/) ·
[전체 차단과 예외](https://developers.cloudflare.com/cloudflare-one/access-controls/access-settings/require-access-protection/) ·
[Bypass](https://developers.cloudflare.com/cloudflare-one/access-controls/policies/#bypass) ·
[적용 경로 우선순위](https://developers.cloudflare.com/cloudflare-one/access-controls/policies/app-paths/) ·
[WebSocket](https://developers.cloudflare.com/network/websockets/) ·
[요청 제한](https://developers.cloudflare.com/waf/rate-limiting-rules/)
