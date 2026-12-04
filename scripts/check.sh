#!/usr/bin/env bash
# Run the CI checks on this Mac before a push (issue #21).
# Same commands as the fast job (.github/workflows/ci.yml) and the macOS job
# (.github/workflows/macos.yml).
set -euo pipefail
cd "$(dirname "$0")/.."

ui_crates=(--exclude sprig-ui --exclude sprigphora)

step() { printf '\n==> %s\n' "$*"; }

step "Format"
cargo fmt --all --check

for tool in cargo-deny cargo-about; do
  if ! command -v "$tool" >/dev/null; then
    echo "error: $tool is not installed. See TDD §13.8 (Local)." >&2
    exit 1
  fi
done

step "cargo-deny"
cargo deny check

step "Third-party notices"
scripts/notices.sh --check

step "Clippy, core crates (fast job)"
cargo clippy --workspace "${ui_crates[@]}" --all-targets -- -D warnings

step "Test, core crates (fast job)"
cargo test --workspace "${ui_crates[@]}"

step "Clippy, all crates (macOS job)"
cargo clippy --workspace --all-targets -- -D warnings

step "Test, all crates (macOS job)"
cargo test --workspace

printf '\nAll checks passed.\n'
