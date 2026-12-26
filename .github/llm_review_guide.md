# Reviewing Rusty Twilight

Report actionable regressions with a file, location, reproducer and impact. Use an inline
suggestion only if it completely resolves the issue in that file.

- Check input bounds, save migrations, deterministic ordering and language-independent state.
- Check feature gates and the Rust 1.75 build before changing default dependencies.
- Verify authorization, origin checks, revocation, bounded queues and save isolation for web changes.
- Keep credentials and player information out of examples and logs.
- Require independent evidence for changes to compatibility fixtures or expected results.
