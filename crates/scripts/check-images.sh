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
