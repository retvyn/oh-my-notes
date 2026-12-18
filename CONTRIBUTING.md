# Contributing

Build, CI, and packaging steps for **macOS arm64** and **Windows x64** live in [docs/BUILD_PLATFORMS.md](docs/BUILD_PLATFORMS.md).

## What to work on

- **Welcome:** bug fixes, performance/reliability fixes, import/export formats, the `omn` CLI, `crates/core` (`fdl_core`), sync backends, tests, and tooling.
- **Discuss first:** user-visible UI/UX changes (new controls, menus, panels, layouts, or changed shortcuts/defaults). Open an issue to agree on the design before writing code.

### Declare UI/UX impact

Fill out the PR template's **UI/UX impact** line (`none` | `fix` | `change`):

- `none`: nothing a user sees or does changes.
- `fix`: restores intended look or behavior with no new element or behavior.
- `change`: adds, removes, or alters user-visible UI/UX (link the design issue and attach light & dark before/after screenshots per affected platform).

## Local workflow & checks

```sh
cargo build --release --locked
OH_MY_NOTES_HOME=/tmp/omn-dev ./target/release/oh_my_notes   # never test against ~/Documents/Oh My Notes
python3 scripts/lint.py                                       # fast static gates (<1s)
scripts/check.sh --dev [FILTER]                               # lint + clippy + targeted tests
scripts/check.sh                                              # push tier (git config core.hooksPath scripts/hooks)
scripts/check.sh --full                                       # release tier (release tests, fuzz, perf budget, Z3)
```

Do not run `rustfmt`; match surrounding compact style and keep first-party `.rs` files comment-free. Never commit credentials, private keys, or certificates.
