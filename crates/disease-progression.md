# Survivor illness and treatment

New campaigns and new BN imports use the same wound clock. Older CRT campaigns
keep the rules they started with, including after a save and reload.

## Try the clinic

Run these commands from the checkout with a new output directory. The sample
uses BN v30 JSON and two connected floors.

```sh
python3 crates/scripts/demo-worlds.py demo
cargo run --locked -- --import-bn-world demo/illness/test.sav --seed 42 --replay '];2' --save clinic.json
cargo run --locked -- --load clinic.json --replay '!;3![i'
```

The first command in the game climbs one floor and selects item 2. The second
run takes one antiparasitic tablet, takes one strong antibiotic from pack 3,
returns downstairs and opens the inventory. Both packs have one dose left.
The second run reads the CRT save and the game catalog. The BN files can be
moved away after the first run.

Press `i` to inspect the remaining seconds. Use `,` or `;` to select a
nearby or carried pack, then `!` to take one dose. JSON replay exposes the
clocks in `needs.disease`, alongside `needs.sickness_seconds` and
`needs.parasites`. An available dose shows its immediate deterministic
changes in `item_instances[].food.after_dose`. The action then spends time
and may roll for pain or wound recovery.

## Comparison with Bright Nights

- Native saves store remaining turns for `foodpoison`, `recover` and each
  antibiotic. For `bite` and `infected`, duration is the age of the wound.
  A live `tapeworm` persists until treated, including when the save omits
  the permanent flag. Imported health is truncated to CRT's integer range
  of −200 through 200. The saved turn anchors the four-turn cadence.
- Following `src/player_hardcoded_effects.cpp`, the game checks recovery
  whenever the current age is a multiple of ten. Health, `INFRESIST`, whole
  hours of recent recovery and the strongest active dose affect the roll.
  A naturally resolved infection adds four times its age to `recover`.
  A bite older than six hours turns into an infection unless resisted.
  An infection older than one day can kill when no antibiotic is active.
- Following `src/iuse.cpp`, `src/creature.cpp` and the base effects, doses
  of the same grade add twelve hours. All three timers count down together.
  Strong treatment reverses wound age, ordinary treatment pauses it and
  weak treatment advances it on every fourth calendar turn. The last
  active second still protects the survivor. Durations saturate at the
  signed 32-bit BN turn limit.
- The `ANTIPARASITIC` action on tablets, mugwort oil or bark tea removes the
  parasite. Removing it adds 8–24 pain unless the survivor has `NOPAIN`.
  CRT resolves one oral action, accepts string or object forms, and respects
  inherited `NO_INGEST` and `INEDIBLE` flags. Tool-dependent medicines and
  menus with multiple actions are outside this subset.

CRT uses its existing nutrition rules for the 20-point food poisoning speed
penalty and the parasite's halving of meal energy. Health modifiers apply
immediately on CRT's scale. BN's separate long-term health target, random
symptoms, other parasite species, panacea and disease simulation for NPCs
are outside this implementation. The current BN data retires the old
`common_cold`, `flu` and `took_flumed` effects.
