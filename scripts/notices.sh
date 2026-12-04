#!/usr/bin/env bash
# Make THIRD_PARTY_NOTICES.md with cargo-about (issue #22).
#   scripts/notices.sh          write the file
#   scripts/notices.sh --check  fail if the file is not current (CI)
# Needs cargo-about (see the README). Change about.toml or about.hbs, not
# the output file.
set -euo pipefail
cd "$(dirname "$0")/.."

out=THIRD_PARTY_NOTICES.md

# --frozen: use Cargo.lock as it is and read licenses only from the
# downloaded crates (no network), so each run gives the same file.
cargo fetch --locked --quiet
generate() { cargo about generate about.hbs --workspace --frozen --fail -o "$1"; }

if [[ "${1:-}" == "--check" ]]; then
  tmp=$(mktemp)
  trap 'rm -f "$tmp"' EXIT
  generate "$tmp"
  if ! diff -u "$out" "$tmp"; then
    echo "error: $out is not current. Run scripts/notices.sh and commit the result." >&2
    exit 1
  fi
  echo "$out is current."
else
  generate "$out"
  echo "Wrote $out."
fi
