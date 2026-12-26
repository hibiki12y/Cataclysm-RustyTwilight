# Developer utilities

[Deno](https://docs.deno.com/runtime/getting_started/installation/) runs the TypeScript tools.
`deno task semantic` rebuilds the allowed pull request scopes from the installed mods.
`deno task changelog --range BASE..HEAD` reads Git and the CRT repository's GitHub PR metadata
and writes a summary to standard output. It does not publish it. The tileset packer in
`tileset.ts` works on local image and JSON files.

Use `just term-capture --help` for the [terminal capture tool](../docs/en/dev/workflow/terminal_capture.md).
The game and CI checks are in [crates/scripts](../crates/scripts).
