#!/usr/bin/env bash
# Build temporary, local-only images. Never publish a port or reuse a user's volume.
set -euo pipefail
cd "$(dirname "$0")/../.."

scratch=$(mktemp -d)
tag="crt-ci:${scratch##*/}"
images=()
containers=()
cleanup() {
    if (( ${#containers[@]} )); then docker rm -fv "${containers[@]}" >/dev/null || true; fi
    if (( ${#images[@]} )); then docker image rm "${images[@]}" >/dev/null || true; fi
    rmdir "$scratch"
}
trap cleanup EXIT

# Test the actual Docker ignore rules with disposable files. Image inspection
# alone cannot detect files sent to the builder but left out of the last stage.
check_contexts() (
    probe=$(mktemp -d "$scratch/context.XXXXXXXX")
    trap 'rm -rf -- "$probe"' EXIT
    mkdir -p "$probe/web"/{crates/scripts/ci/node_modules,lang/po,lang/mo/ko/LC_MESSAGES,data/json} "$probe/gateway"
    mkdir -p "$probe/web"/crates/crt/{data,src/web,tests,web/tests} "$probe/web"/crates/crt-core/examples
    cp .dockerignore "$probe/web/"
    cp docker/gateway/.dockerignore "$probe/gateway/"
    cd "$probe"
    touch web/{Cargo.toml,.env,crates/.env.local,crates/scripts/ci/node_modules/test.js,data/json/test.pem}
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
for file in docker-compose.yml docker-compose.lobby.yml docker-compose.gateway.yml; do
    docker compose --env-file /dev/null -f "$file" config --quiet
done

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

# Each run gets its own anonymous save volume, removed along with the container.
check_service() {
    local image=$1 mode=$2 id
    id=$(docker run --detach --network none --read-only --cap-drop ALL \
        --security-opt no-new-privileges --tmpfs /tmp:noexec,nosuid,nodev,size=64m \
        --env CRT_BIND=127.0.0.1 --env "CRT_MODE=$mode" "$image")
    containers+=("$id")
    for ((attempt=0; attempt<90; ++attempt)); do
        if docker exec "$id" /usr/local/bin/crt-healthcheck.sh 2>/dev/null; then
            echo "$image $mode passed its loopback health check"
            docker stop --time 30 "$id" >/dev/null
            test "$(docker inspect --format '{{.State.ExitCode}}' "$id")" = 0
            return
        fi
        [[ $(docker inspect --format '{{.State.Running}}' "$id") == true ]] || break
        sleep 1
    done
    echo "$image $mode did not become healthy" >&2
    return 1
}
check_service "$tag-runtime" campaign
check_service "$tag-runtime" lobby
check_service "$tag-private" campaign
