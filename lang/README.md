# Local translation catalogs

CRT reads installed Bright Nights `.po` and `.mo` files offline. Put a reviewed catalog in
`lang/po/<locale>.po`. Run `lang/compile_mo.sh ko` to compile one language or
`lang/compile_mo.sh` to compile all installed catalogs with GNU gettext. This uses the
`cataclysm-bn` domain expected by the [Rust loader](../crates/crt/src/translate.rs).
Keep personal catalogs and generated output out of commits.

Run `lang/update_pot.sh` with Python 3, `polib`, `luaparser` and gettext to extract the tracked
game and mod data to `lang/po/cataclysm-bn.pot`. This template covers JSON and Lua. Keep an
original copy of external catalogs before merging them. A full upstream catalog also includes
messages outside this template. CRT's interface messages live in the Rust client.

The project does not upload templates or fetch translations during a build.
