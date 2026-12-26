# syntax=docker/dockerfile:1
# Pin both image indexes. Review these digests together when applying security updates.
ARG RUST_IMAGE=rust:1.100.1-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d
ARG RUNTIME_IMAGE=debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c

FROM ${RUST_IMAGE} AS builder
ARG CRT_FEATURES=lua,bn-sqlite,asm-kernels

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY data/names/en.json ./data/names/en.json

RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    set -eu; \
    if [ -n "${CRT_FEATURES}" ]; then \
      cargo build --release --locked --features "${CRT_FEATURES}" -p cataclysm-rusty-twilight --bin crt; \
    else \
      cargo build --release --locked -p cataclysm-rusty-twilight --bin crt; \
    fi; \
    mkdir -p /out; \
    cp /src/target/release/crt /out/crt; \
    strip /out/crt

FROM ${RUNTIME_IMAGE} AS runtime

LABEL org.opencontainers.image.title="Cataclysm: Rusty Twilight" \
      org.opencontainers.image.description="Headless web server for Cataclysm: Rusty Twilight (pure-Rust HTTP/WebSocket client)" \
      org.opencontainers.image.source="https://github.com/hibiki12y/Cataclysm-RustyTwilight" \
      org.opencontainers.image.licenses="CC-BY-SA-3.0" \
      org.opencontainers.image.version="0.210.0"

RUN set -eu; \
    groupadd --gid 10001 crt; \
    useradd --uid 10001 --gid 10001 --home-dir /var/lib/crt --shell /usr/sbin/nologin --no-create-home crt; \
    install -d -o crt -g crt -m 0750 /var/lib/crt; \
    mkdir -p /opt/crt/lang/mo /opt/crt/lang/po /opt/crt/crates/crt/web

COPY --from=builder --chmod=0755 /out/crt /usr/local/bin/crt
COPY --chmod=0755 docker/entrypoint.sh /usr/local/bin/crt-entrypoint.sh
COPY --chmod=0755 docker/healthcheck.sh /usr/local/bin/crt-healthcheck.sh

COPY --chmod=a+rX data/json /opt/crt/data/json
COPY --chmod=a+rX data/mods /opt/crt/data/mods
COPY --chmod=a+rX data/sound /opt/crt/data/sound
COPY --chmod=a+rX gfx /opt/crt/gfx
COPY --chmod=a+rX lang /opt/crt/lang
COPY --chmod=a+rX \
    crates/crt/web/index.html \
    crates/crt/web/style.css \
    crates/crt/web/app.js \
    crates/crt/web/atlas.js \
    crates/crt/web/panels.js \
    crates/crt/web/protocol.js \
    crates/crt/web/renderer.js \
    /opt/crt/crates/crt/web/

RUN mkdir -p /opt/crt/lang/mo /opt/crt/lang/po && chmod -R a+rX /opt/crt/lang

ENV CRT_PORT=8080 \
    CRT_BIND=0.0.0.0 \
    CRT_LANG=ko \
    CRT_MODE=campaign \
    CRT_DATA_DIR=/opt/crt/data/json \
    CRT_SAVE_FILE=/var/lib/crt/campaign.json \
    CRT_AUTOSAVE_FILE=/var/lib/crt/autosave.json \
    HOME=/var/lib/crt

WORKDIR /opt/crt
VOLUME ["/var/lib/crt"]
USER crt:crt
EXPOSE 8080
STOPSIGNAL SIGTERM

HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["/usr/local/bin/crt-healthcheck.sh"]

ENTRYPOINT ["/usr/local/bin/crt-entrypoint.sh"]
