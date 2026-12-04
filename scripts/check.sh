#!/usr/bin/env bash
# Run the CI checks on this Mac before a push (issue #21).
# Same commands as the fast job and the macOS job in .github/workflows/ci.yml.
set -euo pipefail
cd "$(dirname "$0")/.."

ui_crates=(--exclude sprig-ui --exclude sprigphora)

step() { printf '\n==> %s\n' "$*"; }

step "Format"
cargo fmt --all --check

# TODO(#22): add `cargo deny check` here with deny.toml.

step "Clippy, core crates (fast job)"
cargo clippy --workspace "${ui_crates[@]}" --all-targets -- -D warnings

step "Test, core crates (fast job)"
cargo test --workspace "${ui_crates[@]}"

step "Clippy, all crates (macOS job)"
cargo clippy --workspace --all-targets -- -D warnings

step "Test, all crates (macOS job)"
cargo test --workspace

printf '\nAll checks passed.\n'
