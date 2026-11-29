## What and why

<!-- What does this change, and why? Link the issue if there is one. -->

## Checklist

- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] `cd app && pnpm test` passes (once the app exists)
- [ ] `cargo deny check` (and `cd app && pnpm check:licenses` once the app exists) pass; new dependencies are GPL-compatible
- [ ] New or changed behaviour has a test that fails without the change
- [ ] The help page in `app/src/docs/pages/` is updated where the change affects it (once the app exists)
- [ ] Nothing writes to an opened file or its folder (Siderea Show only views)
- [ ] Commit messages follow `[TYPE] SIDSHOW-N - Message` (external contributors may omit the ticket)
