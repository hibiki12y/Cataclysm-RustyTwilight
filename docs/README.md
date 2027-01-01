# Rusty Twilight development

For gameplay and configuration, see the [English](../README.md), [Korean](../README.ko.md)
or [Japanese](../README.ja.md) guide. [Porting notes](../crates/README.md) describe the
simulation and save formats in Korean.

## Build a client

Run from the project root. Use a current stable Rust toolchain with Cargo, rustfmt and Clippy.
The default features support Rust 1.75. SQLite imports and the full suite need Rust 1.89 or
newer. Install SDL2, SDL2_image, SDL2_ttf and SDL2_mixer development packages for graphics.

```sh
cargo build --locked --release --bin crt
cargo run --locked --release -- --campaign --lang en --save twilight.json
cargo run --locked --release -- --web --lang en --save crt-save.json
cargo run --locked --release --features graphics -- --graphics --lang en
```

Run `just web --lang en --save crt-save.json` to open the character creator. Press **U** to select a
scenario and profession. Use the same command and press **L** to resume. Explicit start options
such as `--campaign` and `--load` skip the creator.

The web client defaults to `127.0.0.1:8080`. Keep the service on loopback. See
[the gateway guide](../docker/gateway/README.md) for isolated TLS tests. For anonymous
play behind an HTTPS proxy use the [guest lobby guide](../docker/guests/README.md).
The guest service uses a separate temporary filesystem. Keep `--web` private and never
share a save between concurrent writers.

## Check a change

[Just](https://just.systems/) provides shortcuts. Run `just --list` for the complete list.
The parallel runner and `cargo test` share the optimized `test` profile. Use the same
toolchain, features and environment to reuse binaries. Set `CARGO_PROFILE_TEST_DEBUG=0`
to match CI. A name filter alone still builds the workspace. Select one test program with
`python3 crates/scripts/test-parallel.py --test equipment` or `--bin crt`.
This keeps the workspace features. Adding `-p crt-core` drops the client's
`test-fixtures` feature and can cause a second build of the engine.
Use `--lib` for library tests. With `--ignored`, only programs containing extended
tests run after discovery.

| Command                                | Scope                                                                                 |
| -------------------------------------- | ------------------------------------------------------------------------------------- |
| `just fmt FILE...`                     | Rust, Go and dprint-supported files                                                   |
| `just check`                           | Formatting, data, dialogue, Clippy, web modules and workspace tests                   |
| `just test-extended`                   | Extended release tests, including multi-floor map generation                          |
| `just crt-compare`                     | Compare the Rust engine with [recorded BN results](../tests/data/bn/README.md)        |
| `just crt-upgrade`                     | Generate and resume checkpoints from the preceding release in a trusted full clone    |
| `just crt-check-saves --bn-tests PATH` | Generate and import real BN saves using an external test executable                   |
| `just check-images`                    | Validate four Compose configurations, inspect temporary images and run isolated games |
| `just docs`                            | Serve the local data reference with mdBook                                            |

To reuse a trusted release binary, run `just crt-upgrade --previous-client /path/to/crt REV`
with the revision recorded when you built it. The check verifies the supplied revision
and the client's version, then exports the data from that release. Without this option
it also exports and builds the earlier sources. On a machine with a separate build
volume, set `CARGO_TARGET_DIR` and `TMPDIR` there before running the checks.

On Linux hosts compatible with the Debian image, keep the clients from the tested
containers. Choose a new directory on the build volume. Its parent must exist.
The private image supplies the default client `crt`. The local image supplies
`crt-runtime` with Lua, SQLite and SIMD. Reuse each for the same revision and features.

```sh
mkdir -p out
just check-images --export-clients out/clients
python3 crates/scripts/mod-starts.py out/clients/crt
python3 crates/scripts/import-smoke.py out/clients/crt-runtime data/json
```

For save upgrades with both clients already built, run
`bash crates/scripts/upgrade-history.sh --previous-client /path/to/old-crt REV out/clients/crt`.
Docker uses memory for Cargo's intermediate files. Web assets are copied separately,
so a CSS or JavaScript change alone reuses the compiled client.

The [workflow](../.github/workflows/rust.yml) also checks Windows x64 and macOS ARM64 targets,
optional features, API docs, an SDL window under Xvfb, terminal input, sample imports, and
guest play, browser saves and access revocation in Chrome, Firefox and WebKit. It uses read-only repository
access. It does not publish releases, web pages or container images.

For browser tests on Linux, use Node 24, OpenSSL, a sandbox-capable Chrome installation,
Go and the [gateway test commands](../docker/gateway/README.md). Install the pinned test tools
with the following commands. System dependencies for Playwright must be present.

```sh
npm ci --prefix crates/scripts/ci --ignore-scripts --no-audit --no-fund
export PATH="$PWD/crates/scripts/ci/node_modules/.bin:$PATH"
export CRT_PLAYWRIGHT_DIR="$PWD/crates/scripts/ci/node_modules/playwright"
export CRT_CHROME_BIN="$(command -v google-chrome)"
playwright install firefox webkit
cargo build --release --locked --bin crt
node crates/scripts/check-web-creation.mjs "${CARGO_TARGET_DIR:-target}/release/crt"
node crates/scripts/check-web-guests.mjs "${CARGO_TARGET_DIR:-target}/release/crt"
```

## Reference material

The [local book](en/SUMMARY.md) includes inherited Bright Nights data and mod documentation.
It describes source formats and historical behavior. Check CRT support in the Rust code
and porting notes. The [last tree with the original engine](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69)
preserves the C++ implementation, build instructions and test producers.

The book tooling is licensed under [AGPL 3.0 only](LICENSE). The `en` directory follows
[the game's license](../LICENSE.txt).
