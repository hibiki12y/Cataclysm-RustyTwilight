# syntax=docker/dockerfile:1
# Pin both image indexes. Review these digests together when applying security updates.
ARG RUST_IMAGE=rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d
ARG RUNTIME_IMAGE=debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c

FROM ${RUST_IMAGE} AS builder
ARG CRT_FEATURES=lua,bn-sqlite,asm-kernels

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
# Web assets go straight into the runtime. CSS and JavaScript edits should
# reuse the Rust binary, while edits to crates/crt/src/web still rebuild it.
COPY --exclude=crt/web crates/ ./crates/
COPY data/names/en.json data/names/ko.json ./data/names/

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=tmpfs,target=/src/target \
    set -eu; \
    export TMPDIR=/src/target; \
    if [ -n "${CRT_FEATURES}" ]; then \
      cargo build --release --locked --features "${CRT_FEATURES}" -p cataclysm-rusty-twilight --bin crt; \
    else \
      cargo build --release --locked -p cataclysm-rusty-twilight --bin crt; \
    fi; \
    mkdir -p /out; \
    cp /src/target/release/crt /out/crt; \
    strip /out/crt

# Export the same Linux client for mod and upgrade checks on a compatible host.
# docker build --target client-export --build-arg CRT_FEATURES= --output type=local,dest=out/client .
FROM scratch AS client-export
COPY --from=builder --chmod=0755 /out/crt /crt

# Like Catalog::is_data_file, keep only game records. Even data/json/
# contains additional sprite sheets. They must never enter a world layer.
FROM ${RUNTIME_IMAGE} AS private-data
RUN --mount=type=bind,source=data/json,target=/catalog \
    set -eu; \
    mkdir /records; \
    cd /catalog; \
    find . -type f \( -name '*.json' -o -name '*.jsonc' \) \
        -exec cp --parents --target-directory=/records {} +

# A lossless WebP beside each tile sheet makes the first load of the browser
# shorter. Each source has its own step, as the largest sheets rarely change.
FROM ${RUNTIME_IMAGE} AS tile-pictures
RUN apt-get update && \
    apt-get install -y --no-install-recommends webp && \
    rm -rf /var/lib/apt/lists/*
COPY --chmod=0755 docker/tile-pictures.sh /usr/local/bin/tile-pictures
COPY gfx /tiles/gfx
RUN tile-pictures /tiles/gfx
COPY data/json/external_tileset /tiles/data/json/external_tileset
RUN tile-pictures /tiles/data/json/external_tileset
COPY data/mods /tiles/data/mods
RUN tile-pictures /tiles/data/mods

# The public server mounts its pictures. Write them, with their WebP copies, to
# a folder that Git ignores:
# docker build --target tile-export --output type=local,dest=out/tiles .
FROM scratch AS tile-export
COPY --from=tile-pictures /tiles/gfx /gfx
COPY --from=tile-pictures /tiles/data/json/external_tileset /data/json/external_tileset
COPY --from=tile-pictures /tiles/data/mods /data/mods

FROM ${RUNTIME_IMAGE} AS web-base

LABEL org.opencontainers.image.title="Cataclysm: Rusty Twilight" \
      org.opencontainers.image.description="Headless web server for Cataclysm: Rusty Twilight (pure-Rust HTTP/WebSocket client)" \
      org.opencontainers.image.source="https://github.com/hibiki12y/Cataclysm-RustyTwilight" \
      org.opencontainers.image.licenses="CC-BY-SA-3.0" \
      org.opencontainers.image.version="0.285.0"

RUN set -eu; \
    groupadd --gid 10001 crt; \
    useradd --uid 10001 --gid 10001 --home-dir /var/lib/crt --shell /usr/sbin/nologin --no-create-home crt; \
    install -d -o crt -g crt -m 0750 /var/lib/crt; \
    mkdir -p /opt/crt/lang/mo /opt/crt/lang/po /opt/crt/crates/crt/web /opt/crt/gfx /opt/crt/sound /usr/share/doc/crt

COPY --from=builder --chmod=0755 /out/crt /usr/local/bin/crt
COPY --chmod=0755 docker/entrypoint.sh /usr/local/bin/crt-entrypoint.sh
COPY --chmod=0755 docker/healthcheck.sh /usr/local/bin/crt-healthcheck.sh

COPY --chmod=0444 LICENSE.txt /usr/share/doc/crt/LICENSE.txt
COPY --link --chmod=a+rX lang /opt/crt/lang
COPY --chmod=a+rX \
    crates/crt/web/index.html \
    crates/crt/web/style.css \
    crates/crt/web/mobile.css \
    crates/crt/web/mobile.js \
    crates/crt/web/app.js \
    crates/crt/web/atlas.js \
    crates/crt/web/audio.js \
    crates/crt/web/panels.js \
    crates/crt/web/protocol.js \
    crates/crt/web/renderer.js \
    crates/crt/web/sidebar.js \
    crates/crt/web/create.html \
    crates/crt/web/create.js \
    crates/crt/web/creation.css \
    crates/crt/web/creation.js \
    crates/crt/web/creation-model.js \
    crates/crt/web/goals.js \
    crates/crt/web/horizon.js \
    crates/crt/web/lobby.html \
    crates/crt/web/lobby.css \
    crates/crt/web/lobby.js \
    crates/crt/web/lobby-protocol.js \
    crates/crt/web/world.css \
    crates/crt/web/world.js \
    crates/crt/web/world-model.js \
    /opt/crt/crates/crt/web/
COPY --chmod=a+rX crates/crt/web/fonts /opt/crt/crates/crt/web/fonts

ENV CRT_PORT=8080 \
    CRT_BIND=0.0.0.0 \
    CRT_LANG=ko \
    CRT_MODE=new \
    CRT_DATA_DIR=/opt/crt/data/json \
    CRT_SAVE_FILE=/var/lib/crt/campaign.json \
    CRT_AUTOSAVE_FILE=/var/lib/crt/autosave.json \
    HOME=/var/lib/crt

WORKDIR /opt/crt
VOLUME ["/var/lib/crt"]
USER crt:crt
RUN test -r /usr/share/doc/crt/LICENSE.txt
STOPSIGNAL SIGTERM

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["/usr/local/bin/crt-healthcheck.sh"]

ENTRYPOINT ["/usr/local/bin/crt-entrypoint.sh"]

# One locked writer and no bundled tiles or sound packs in the TLS deployment.
# Keep an empty gfx/ above for the repository-root lookup in StaticRoots.
FROM web-base AS private-world
COPY --link --from=private-data --chmod=a+rX /records /opt/crt/data/json
RUN test -f /opt/crt/data/json/achievements.json && \
    test ! -e /opt/crt/data/mods && test ! -e /opt/crt/data/sound && \
    test -z "$(find /opt/crt/gfx -mindepth 1 -print -quit)" && \
    test -z "$(find /opt/crt/lang -type f ! -name '*.po' ! -name '*.mo' -print -quit)"
ENV CRT_BIND=127.0.0.1
ENTRYPOINT ["/usr/bin/flock", "--exclusive", "--nonblock", "--no-fork", "/var/lib/crt", "/usr/local/bin/crt-entrypoint.sh"]

# Link the large asset layers so a new client can reuse unchanged tiles and data.
FROM web-base AS runtime
COPY --link --chmod=a+rX data/json /opt/crt/data/json
COPY --link --from=tile-pictures --chmod=a+rX /tiles/data /opt/crt/data
COPY --link --chmod=a+rX data/sound /opt/crt/data/sound
COPY --link --from=tile-pictures --chmod=a+rX /tiles/gfx /opt/crt/gfx
EXPOSE 8080
