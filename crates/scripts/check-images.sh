#!/usr/bin/env bash
# Build temporary, local-only images. Never publish a port or reuse a user's volume.
set -euo pipefail
cd "$(dirname "$0")/../.."

destination=
if (( $# )); then
    if [[ $# != 2 || $1 != --export-clients || -z ${2-} ]]; then
        echo 'Usage: check-images.sh [--export-clients NEW_DIRECTORY]' >&2
        exit 2
    fi
    destination=${2%/}
    if [[ -z $destination || -e $destination || -L $destination ]]; then
        echo 'Choose a new directory for the two clients' >&2
        exit 2
    fi
fi

clients=
scratch=$(mktemp -d)
tag="crt-ci:${scratch##*/}"
images=()
containers=()
cleanup() {
    if (( ${#containers[@]} )); then docker rm -fv "${containers[@]}" >/dev/null || true; fi
    if (( ${#images[@]} )); then docker image rm "${images[@]}" >/dev/null || true; fi
    if [[ -n $clients ]]; then rm -rf -- "$clients"; fi
    rmdir "$scratch"
}
trap cleanup EXIT
if [[ -n $destination ]]; then
    # Stage beside the destination. A failed check must leave no usable half of a pair.
    clients=$(mktemp -d -- "$destination.XXXXXXXX")
fi

# Test the actual Docker ignore rules with disposable files. Image inspection
# alone cannot detect files sent to the builder but left out of the last stage.
check_contexts() (
    probe=$(mktemp -d "$scratch/context.XXXXXXXX")
    trap 'rm -rf -- "$probe"' EXIT
    mkdir -p "$probe/web"/{crates/scripts/ci/node_modules,crates/.cloudflared,lang/po,lang/mo/ko/LC_MESSAGES,data/json} "$probe/gateway"
    mkdir -p "$probe/web"/crates/crt/{data,src/web,tests,web/tests} "$probe/web"/crates/crt-core/examples
    cp .dockerignore "$probe/web/"
    cp docker/gateway/.dockerignore "$probe/gateway/"
    cd "$probe"
    touch web/{Cargo.toml,.env,crates/.env.local,crates/scripts/ci/node_modules/test.js,data/json/test.pem}
    touch web/crates/.cloudflared/{credentials.json,cert.pem}
    touch web/crates/{README.md,crt-core/examples/test.rs,crt/tests/test.rs,crt/web/tests/app.test.mjs}
    touch web/crates/crt/{Cargo.toml,src/web/http.rs,data/relay.json,web/index.html}
    touch web/lang/po/{ko.po,cataclysm-bn.pot,ko.po.bak} web/lang/mo/ko/LC_MESSAGES/{cataclysm-bn.mo,test.mo}
    touch gateway/{go.mod,go.sum,main.go,.env,access.json,server.key}
    for context in web gateway; do
        printf 'FROM scratch\nCOPY . /\n' > "$context/Dockerfile"
        docker build --network none --output "type=local,dest=$context-files" "$context"
    done
    diff -u <(printf '%s\n' Cargo.toml crates/crt/{Cargo.toml,data/relay.json,src/web/http.rs,web/index.html} \
        lang/mo/ko/LC_MESSAGES/cataclysm-bn.mo lang/po/ko.po) \
        <(find web-files -type f -printf '%P\n' | LC_ALL=C sort)
    diff -u <(printf '%s\n' go.mod go.sum main.go) \
        <(find gateway-files -type f -printf '%P\n' | LC_ALL=C sort)
)
check_contexts

export CRT_GATEWAY_WORLD=ci CRT_GATEWAY_CONFIG="$scratch" CRT_GATEWAY_AUTHORITY=127.0.0.1:18443
unset CRT_PUBLIC_HOST CRT_GUEST_MAX_USERS CRT_TILES CLOUDFLARE_TOKEN
for file in docker-compose.yml docker-compose.lobby.yml docker-compose.gateway.yml docker-compose.guest.yml; do
    docker compose --env-file /dev/null -f "$file" config --quiet
done

# Keep the public entry point on loopback and temporary storage even if
# another Compose project on the host has a persistent lobby volume.
CLOUDFLARE_TOKEN=ci-connector-placeholder docker compose --env-file /dev/null \
    -f docker-compose.guest.yml config --format json |
    python3 -c '
import json, sys
from pathlib import Path
raw = sys.stdin.read()
assert "ci-connector-placeholder" not in raw
stack = json.loads(raw)
guest = stack["services"]["guest"]
tunnel = stack["services"]["tunnel"]
assert not guest.get("secrets") and not tunnel.get("ports") and not tunnel.get("environment")
assert tunnel["network_mode"] == "service:guest" and tunnel["depends_on"]["guest"]["condition"] == "service_healthy"
assert "@sha256:" in tunnel["image"] and tunnel["user"] == "65532:65532"
assert tunnel["command"][-2:] == ["--token-file", "/run/secrets/tunnel_token"]
secret, = tunnel["secrets"]
# Compose versions render a file mode as octal text or its numeric value.
assert secret["source"] == "tunnel_token" and secret["mode"] in ("0400", 0o400)
assert str(secret["uid"]) == str(secret["gid"]) == "65532"
assert stack["secrets"]["tunnel_token"]["environment"] == "CLOUDFLARE_TOKEN"
env = guest["environment"]
assert env["CRT_MODE"] == "guest" and env["CRT_LOBBY_SECURE_COOKIE"] == "1"
assert env["CRT_WEB_ALLOWED_HOSTS"] == "crt.dream-journey.io"
assert guest["build"]["target"] == "private-world" and guest["read_only"]
# The media and bundled mods are read-only host mounts. Player files stay on tmpfs.
mounts = guest["volumes"]
expected_mounts = {
    "/opt/crt/gfx": Path.cwd() / "gfx", "/opt/crt/sound": Path.cwd() / "sound",
    "/opt/crt/data/json/external_tileset": Path.cwd() / "data/json/external_tileset",
    "/opt/crt/data/mods": Path.cwd() / "data/mods",
}
assert len(mounts) == len(expected_mounts)
assert all(m["type"] == "bind" and m["read_only"] for m in mounts)
assert {m["target"]: Path(m["source"]) for m in mounts} == expected_mounts
assert env["CRT_LOBBY_DIR"] == "/var/lib/crt/guests"
assert any(p.startswith("/var/lib/crt:") for p in guest["tmpfs"])
port, = guest["ports"]
assert port["host_ip"] == "127.0.0.1" and str(port["published"]) == "8080" and port["target"] == 8080
'

build_image() {
    local image="$tag-$1"
    shift
    docker build --load --tag "$image" "$@"
    images+=("$image")
}
build_image runtime --target runtime .
build_image private --target private-world --build-arg CRT_FEATURES= .
build_image gateway docker/gateway

python3 crates/scripts/check-image-layers.py --runtime-image "$tag-runtime" \
    --world-image "$tag-private" --gateway-image "$tag-gateway"

# Each run uses isolated storage, including a tmpfs for the guest service.
check_service() {
    local image=$1 mode=$2 id
    local -a options=()
    # Exercise the actual image default on an empty volume.
    if [[ "$mode" != new ]]; then options+=(--env "CRT_MODE=$mode"); fi
    if [[ "$mode" == guest ]]; then
        options+=(--env CRT_WEB_ALLOWED_HOSTS=guest.invalid --env CRT_LOBBY_SECURE_COOKIE=1
            --env CRT_LOBBY_DIR=/var/lib/crt/guests
            --tmpfs /var/lib/crt:noexec,nosuid,nodev,size=512m,uid=10001,gid=10001,mode=0700)
    fi
    id=$(docker run --detach --network none --read-only --cap-drop ALL \
        --security-opt no-new-privileges --tmpfs /tmp:noexec,nosuid,nodev,size=64m \
        --env CRT_BIND=127.0.0.1 "${options[@]}" "$image")
    containers+=("$id")
    for ((attempt=0; attempt<90; ++attempt)); do
        if docker exec "$id" /usr/local/bin/crt-healthcheck.sh 2>/dev/null; then
            echo "$image $mode passed its loopback health check"
            if [[ "$mode" != campaign ]]; then
                python3 crates/scripts/check-image-creation.py "$id" "$mode"
            fi
            docker stop --time 30 "$id" >/dev/null
            test "$(docker inspect --format '{{.State.ExitCode}}' "$id")" = 0
            if [[ -n $clients && -n ${3-} ]]; then
                docker cp "$id:/usr/local/bin/crt" "$clients/$3"
                test -x "$clients/$3"
            fi
            return
        fi
        [[ $(docker inspect --format '{{.State.Running}}' "$id") == true ]] || break
        sleep 1
    done
    echo "$image $mode did not become healthy" >&2
    return 1
}
check_service "$tag-runtime" new
check_service "$tag-runtime" campaign crt-runtime
check_service "$tag-runtime" lobby
check_service "$tag-private" new
check_service "$tag-private" campaign crt
check_service "$tag-private" guest

if [[ -n $clients ]]; then
    # Do not overwrite a directory that appeared while the images were building.
    mv -nT -- "$clients" "$destination"
    if [[ -d $clients ]]; then
        echo 'The client destination appeared during the checks' >&2
        exit 1
    fi
    clients=
fi
