# Contributing to Siderea Show

Thanks for helping. Bug reports, feature ideas, documentation fixes and pull requests are all welcome. For a larger change, open an
issue first so we can agree on the direction before you spend time on it.

Siderea Show is licensed under the GPL-3.0-or-later. By contributing you agree that your contribution is licensed the same way.

Siderea Show is a **viewer**: it opens FITS, XISF and other astronomy images and shows them, and it never changes a file. Ideas that
edit, calibrate or save images are out of scope; the design spec in `docs/superpowers/specs/` says what the app is meant to be.

## Setup

Prerequisites: Rust through [rustup](https://rustup.rs) (the version is pinned in `rust-toolchain.toml` and installed on the first
`cargo` call). The app shell (Node 24, pnpm and the Tauri system libraries) is needed once `app/` exists.

```bash
git clone https://github.com/SidereaSuite/SidereaShow.git
cd SidereaShow
cargo test --workspace
```

## Development commands

```bash
cargo test --workspace                    # Rust: image model, readers, session
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo deny check                          # licences and advisories of the Rust crates
actionlint                                # GitHub workflows
```

`cargo deny` comes from [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) (`cargo install cargo-deny --locked`),
`actionlint` from [actionlint](https://github.com/rhysd/actionlint).

Once the app exists (`app/`), `cd app && pnpm install && pnpm tauri dev` runs it with hot reload, `pnpm build` builds the frontend,
`pnpm test` runs its tests and `pnpm check:licenses` checks the npm licences.

## Before you open a pull request

CI runs the Rust checks on Linux; run them locally first so the pull request starts green:

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo deny check`

Tests that need sample images which are not in the repository skip themselves and pass. To run them, point `SIDEREA_SHOW_SAMPLES`
at a folder with FITS or XISF files.

Rules for the code:

- The core (`crates/`) has no GUI code and nothing platform-specific; it has to build and test on macOS, Windows and Linux.
- The viewer is read-only: no code path writes into an opened file or its folder.
- Readers return an error on a malformed file, never panic, and check sizes from a header against the file length before allocating.
- Pure Rust only: no C libraries such as cfitsio.
- `unsafe` code is forbidden in the workspace.
- TypeScript is strict: no `any`.
- Code comments are in English.
- New or changed behaviour comes with a test that fails without the change.
- Keep a change focused. Do not mix a refactoring with a bug fix.

## Dependencies and licences

Every new dependency has to be compatible with the GPL-3.0-or-later. Rust crates are checked by `cargo deny` against the list in
`deny.toml` (`about.toml` carries the same list for the third-party notice). If a licence is missing from the list, check it against
the [GNU license list](https://www.gnu.org/licenses/license-list.html) and explain it in the pull request before adding it. Prefer a
small amount of own code to a large dependency for one function.

## Changelog

User-visible changes go into `app/CHANGELOG.md` under `## Unreleased`, in English and in German.

## Commits

```
[TYPE] SIDSHOW-N - Message in English
```

- Types: `[TASK]`, `[FEATURE]`, `[BUGFIX]`. Put `!!!` in front for a breaking change.
- `SIDSHOW-N` is the maintainer's ticket key. **External contributors may leave the ticket out**, for example
  `[BUGFIX] Fix the crash on a FITS file without an END card`; the maintainer adds the key when merging.
- Imperative mood, no full stop, details in the body.

## Reporting bugs and ideas

Use the issue forms: a bug report asks for your system, the app version, the format of the image and the steps to reproduce. Please do
not attach large images to an issue; describe them and offer a short excerpt or a link instead.
