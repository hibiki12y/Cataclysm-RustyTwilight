# Bright Nights compatibility fixtures

The source for these measurements is the
[final checkout with the BN test suite](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69).
Normal builds and CI use the recorded data. They need no BN checkout or test executable.

- `crt-reference.json.gz` contains the JSON emitted by the eight `[crt]` tests with RNG seed 42.
  `just crt-compare` checks game data and simulated results against it. The uncompressed SHA-256 is
  `b13bb3e13666a5a13a03175966e0fb0299986043d359218ca03d15cb515738f8`.
- `lua-hooks.txt` records the 68 names in the `hook_names` array in `src/catalua_hooks.cpp`.
  The Rust Lua test checks the set and both lengths.
- `native-captures.txt` records the 149 distinct `[crt_native_NAME]` tags from
  `tests/rusty_twilight/*.cpp`, one NAME per line. Each needs a matching Python scenario.
  `python3 crates/scripts/native-save-smoke.py --list` checks the inventory without generating saves.
- `missing-dialogue-topics.txt` lists seven undefined topic IDs from the same checkout.
  Six come from NPC chat and reply targets. An `npc_first_topic` effect references
  `TALK_MARLOSS_EVAN_Sera_1a` while the data defines `TALK_MARLOSS_EVAN_SERA_1a`.
  Compare the complete `data/json` directory, including obsolete records used by old saves.
  `just lint-dialogue` reports new and resolved IDs. Investigate each change before updating
  the list. Reachability diagnostics are advisory because scripts can change the entry topic.

## Reproduce the measurements

From a full clone on Linux, use a separate checkout with the build dependencies documented in
that revision. The BN test runner deletes its user directory at startup. Only give it a fresh
temporary directory. Keep production saves and credentials outside both checkouts.

```sh
work=$(mktemp -d)
git worktree add --detach "$work/bn" 6643f8feb1c2df3940a4a09cd73f92aafa76dd69
(cd "$work/bn" && just build tiles --tests)
bn_tests="$work/bn/out/build/linux-full/tests/cata_test-tiles"
(cd "$work/bn" && SDL_VIDEO_DRIVER=offscreen CATA_TEST_COMPUTE_ACCELERATION=cpu \
  "$bn_tests" '[crt]' -w NoTests --rng-seed 42 --user-dir="$work/capture/")
cargo run --locked --release -p crt-core --example compare_bn -- "$work/capture/crt-reference.json"
just crt-check-saves --bn-tests "$bn_tests" --jobs 4
git worktree remove "$work/bn"
```

The native save check generates real worlds in temporary directories, imports disposable copies,
removes the originals, then resumes each checkpoint. The manifest check alone does not exercise
that path. Slow debug builds can use `--bn-timeout 3600` to allow an hour for each BN capture.
The CRT process keeps its own 900-second limit. Use `just crt-upgrade` separately to test saves
from the preceding CRT release.

For a deliberate baseline update, review discrepancies using the external producer and record
its revision. Extract the two lists from the source above, reject duplicates, and sort them with
`LC_ALL=C`. Compress only the generated reference with `gzip -n -9 -c` and record its uncompressed
checksum above. Keep the BN source, executable, user directory and generated saves out of Git.
