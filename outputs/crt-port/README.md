# Porting records and tools

Use [the client boundary](client-boundary.md) when working on the current terminal, web
or SDL2 client. The package plan and findings record earlier comparisons with Bright Nights.
Their source paths refer to the [archived BN tree](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69).

The current workspace uses [recorded measurements and capture lists](../../tests/data/bn/README.md).
Run `just crt-compare` to compare game behavior. For a live save import, build the test
producer in a separate checkout and pass its path to `just crt-check-saves --bn-tests PATH`.

The wave workflow, role prompts and capture jobs here support existing integration branches
that still have both engines. Keep those branches and their build products separate from
`main`. Do not copy the BN sources or Catch2 tests back into the CRT workspace. Keep local
handoff notes, saves, logs and credentials outside commits and container build contexts.
