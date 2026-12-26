# Commit and pull request titles

Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).
Write an imperative subject that states the change. Keep each commit focused and add a body
or footer only when essential.

```text
fix(web): preserve manual saves on disconnect
test(core): cover upper-floor starts after reload
ci(crt): check the minimum Rust toolchain
```

Use `feat` for a feature, `fix` for a correction, `refactor` for a structural change,
`perf` for performance, `test` for coverage, `docs` for documentation, `build` for build
tooling and `ci` for automation. `style`, `chore` and `revert` cover the remaining cases.

An optional scope names the affected area. Use `crt`, `core`, `kernel`, `web`, `gateway`,
`docker`, `UI`, `i18n`, `lua`, `balance`, `port`, `mods` or `mods/<MOD_ID>`.
Use `deno task semantic` to regenerate the list of mod scopes after mod changes.
Link the original contribution when porting work from another project.
