# Porting records and tools

Use [the client boundary](client-boundary.md) when working on the current terminal, web
or SDL2 client. The package plan and findings record earlier comparisons with Bright Nights.
Their source paths refer to the [archived BN tree](https://github.com/hibiki12y/Cataclysm-RustyTwilight/tree/6643f8feb1c2df3940a4a09cd73f92aafa76dd69).

The current workspace uses [recorded measurements and capture lists](../../tests/data/bn/README.md).
Run `just crt-compare` to compare game behavior. For a live save import, build the test
producer in a separate checkout and pass its path to `just crt-check-saves --bn-tests PATH`.

CI checks the plan, simulates the earlier work queue and merges two temporary branches.
These tests use the committed package records and the initial states from
[`tests/port_fixture.py`](tests/port_fixture.py). They need Git, Python, Cargo and rustfmt.
Run them from the repository root with the following commands.

```sh
python3 -B outputs/crt-port/tests/plan_test.py
python3 -B outputs/crt-port/tests/flow_test.py
python3 -B outputs/crt-port/tests/prepare_trunk_test.py
```

The wave workflow, role prompts and capture jobs here support existing integration branches
that still have both engines. Keep those branches and their build products separate from
`main`. Do not copy the BN sources or Catch2 tests back into the CRT workspace. Keep local
handoff notes, saves, logs and credentials outside commits and container build contexts.
