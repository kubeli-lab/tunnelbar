<!-- The title is the commit on main: `type: short summary`, a Conventional Commit (feat, fix, docs, refactor, ci, chore…). -->

## What and why

<!-- What changes, and the reason. Link the issue: Closes #123 -->

## How I checked it

<!-- Tests added or changed, commands run, and, for a screen, what you clicked through. -->

- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass
- [ ] `python3 scripts/check-l10n.py` passes (new text is in `en` and `fr`)
- [ ] The logic is in `core/` with a test; the Swift code only shows it
- [ ] No token, certificate or private hostname in the diff, the logs or the screenshots
