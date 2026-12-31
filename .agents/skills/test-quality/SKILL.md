---
name: test-quality
description: Design reproducible Rusty Twilight regression checks and isolate temporary state.
---

# Test quality

- Reproduce the reported failure with the exact toolchain, features, seed, backend and filter.
  Add a focused test that fails without the fix and run the complete affected suite.
- Use deterministic expectations from a captured run or an independently verified fixture.
  Check both success and refusal. Point each refusal at its specific reason.
- Keep Rust tests in the existing suites as described in [crates/AGENTS.md](../../../crates/AGENTS.md).
  Use real Lua objects and production UI refreshes. Keep user-visible language separate from state.
- Give every test its own temporary directory and restore environment and thread-local overrides.
  Use disposable gateway certificates and test accounts. Wait for observable events.
- Compare saves, replay results and original input bytes across a process restart. Use
  [the recorded BN data](../../../tests/data/bn/README.md) for cross-engine checks.
- For CI failures, record the precise failed job and reproduce its command. Inspect both the
  focused test and all affected suites after the final change.
