#!/usr/bin/env bash
# bench/coverage.sh — line + region coverage for the workspace via
# `cargo-llvm-cov`. Wrapper script so contributors don't have to
# remember the flag soup.
#
# Install once:
#   cargo install cargo-llvm-cov
#   rustup component add llvm-tools-preview   # required by llvm-cov
#
# Usage:
#   bench/coverage.sh                 # text summary to stdout
#   bench/coverage.sh --html          # generate HTML in target/llvm-cov/html
#   bench/coverage.sh --lcov OUT.info # write lcov for CI / Coveralls
#   bench/coverage.sh --open          # implies --html, opens the report
#
# By design, only the workspace's default-members are measured —
# `fuzz/` lives outside the workspace and the python crate requires
# the python toolchain.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

# `--help` short-circuits the install check so users discovering the
# script can read it before installing the tool.
case "${1:-}" in
    -h|--help)
        sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
esac

if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
    cat >&2 <<'MSG'
error: cargo-llvm-cov not found. Install with:

    cargo install cargo-llvm-cov
    rustup component add llvm-tools-preview

MSG
    exit 1
fi

case "${1:-}" in
    "")
        # Default: text summary. `--workspace` covers all default-members,
        # and we exclude integration-test artifacts that inflate the
        # numerator without measuring real product code.
        exec cargo llvm-cov --workspace --summary-only
        ;;
    --html)
        cargo llvm-cov --workspace --html
        echo "==> HTML report at target/llvm-cov/html/index.html" >&2
        ;;
    --open)
        exec cargo llvm-cov --workspace --html --open
        ;;
    --lcov)
        out="${2:?usage: --lcov OUT.info}"
        exec cargo llvm-cov --workspace --lcov --output-path "$out"
        ;;
    *)
        echo "unknown arg: $1" >&2
        echo "see: bench/coverage.sh --help" >&2
        exit 2
        ;;
esac
