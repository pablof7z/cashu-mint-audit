# Repository Guidance

## Build and test

- Build and test Rust with `tools/bazelw test //...`.
- `rules_rust` is pinned to 0.75.0 and Rust to 1.99.1. Keep `Cargo.toml` and
  `Cargo.lock`; crate-universe reads the lockfile.
- Remove worktrees with `tools/worktree-rm <path>` so their Bazel output bases
  are expunged instead of orphaned.
- Do not add Cargo build, test, lint, formatting, install, or release commands.

Cargo metadata remains for crate-universe and external Rust consumers, but
Bazel is the repository's build and test interface.
