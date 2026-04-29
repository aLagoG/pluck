#!/usr/bin/env bash
# bench/e2e.sh — end-to-end wall-time bench for fuzzy-tui's --filter
# path. Times the full pipeline (process startup, stdin read, query
# parse, scan, sort, output) so it catches regressions criterion's
# matcher-only `scan` bench misses.
#
# Usage:
#   bench/e2e.sh                  # print comparison vs fzf (if installed)
#   bench/e2e.sh --save FILE      # save the table to FILE for baseline tracking
#   bench/e2e.sh --diff FILE      # run again, diff against FILE
#   BENCH_LINES=1000000 bench/e2e.sh  # different corpus size
#   BENCH_RUNS=5 bench/e2e.sh         # noise reduction
#
# The corpus is deterministic (seed 0) so runs are reproducible.
#
# **Noise floor:** `/usr/bin/time -p` rounds to 10 ms on macOS, so
# anything under ~30 ms can jitter by ±10 ms run-to-run. For
# regression hunting on small scenarios, run with BENCH_LINES=1000000
# (1M lines) where the per-scenario times are >50 ms and the noise
# is <5 %.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OURS="$ROOT/target/release/fuzzy-tui"
LINES="${BENCH_LINES:-100000}"
CORPUS="/tmp/fuzzy-tui-bench-corpus-${LINES}.txt"
RUNS="${BENCH_RUNS:-3}"

mode=print
out_file=""
case "${1:-}" in
    --save) mode=save; out_file="${2:?usage: --save FILE}" ;;
    --diff) mode=diff; out_file="${2:?usage: --diff FILE}" ;;
    "") ;;
    *) echo "unknown arg: $1" >&2; exit 2 ;;
esac

# 1. Build release binary if missing or stale.
echo "==> building release binary" >&2
( cd "$ROOT" && cargo build --release --bin fuzzy-tui >&2 )

# 2. Generate the deterministic corpus if not already present at the
#    requested size.
gen_corpus() {
    if [ -f "$CORPUS" ] && [ "$(wc -l < "$CORPUS" | tr -d ' ')" = "$LINES" ]; then
        return
    fi
    echo "==> generating corpus ($LINES lines)" >&2
    python3 - <<EOF > "$CORPUS"
import string, random
random.seed(0)
n = $LINES
for _ in range(n):
    ln = random.randint(8, 60)
    print(''.join(random.choices(string.ascii_letters + '/-._', k=ln)))
EOF
}
gen_corpus

# 3. Best-of-N timing helper. Returns the smallest real-time of $RUNS runs.
timeit() {
    local cmd="$1"
    local input="$2"
    local best="999"
    for _ in $(seq 1 "$RUNS"); do
        local t
        t=$( { /usr/bin/time -p sh -c "$cmd < $input > /dev/null"; } 2>&1 \
            | awk '/^real/ {print $2}')
        best=$(awk -v a="$best" -v b="$t" 'BEGIN{if (b<a) print b; else print a}')
    done
    echo "$best"
}

# 4. Detect fzf for side-by-side comparison.
HAS_FZF=0
if command -v fzf >/dev/null 2>&1; then
    HAS_FZF=1
fi

# 5. Run the table.
TMP="$(mktemp)"
trap 'rm -f "$TMP"' EXIT

# Header.
{
    echo "# fuzzy-tui --filter end-to-end wall time"
    echo "# corpus: $LINES lines, deterministic (seed 0)"
    echo "# best of $RUNS runs"
    if [ "$HAS_FZF" = 1 ]; then
        echo "# vs fzf $(fzf --version)"
    else
        echo "# (fzf not installed — only fuzzy-tui timings shown)"
    fi
    echo
    if [ "$HAS_FZF" = 1 ]; then
        printf "%-32s %-10s %-10s %-8s\n" "scenario" "ours" "fzf" "ratio"
        printf "%-32s %-10s %-10s %-8s\n" "--------" "----" "---" "-----"
    else
        printf "%-32s %-10s\n" "scenario" "ours"
        printf "%-32s %-10s\n" "--------" "----"
    fi
} > "$TMP"

# Each entry: "label@@@args" (separator chosen so it never appears
# in a fzf query).
SCENARIOS=(
    "fuzzy abc@@@--filter 'abc'"
    "fuzzy no-match@@@--filter 'xyzqq'"
    "fuzzy broad e@@@--filter 'e'"
    "exact abc@@@--filter 'abc' --exact"
    "prefix ^abc@@@--filter '^abc'"
    "suffix abc\$@@@--filter 'abc\$'"
    "AND foo bar@@@--filter 'foo bar'"
    "OR  abc | def@@@--filter 'abc | def'"
    "negate !abc@@@--filter '!abc'"
)

for entry in "${SCENARIOS[@]}"; do
    label="${entry%%@@@*}"
    args="${entry#*@@@}"
    o=$(timeit "$OURS $args" "$CORPUS")
    if [ "$HAS_FZF" = 1 ]; then
        f=$(timeit "fzf $args" "$CORPUS")
        ratio=$(awk -v o="$o" -v f="$f" 'BEGIN{ if (f>0) printf "%.2fx", o/f; else print "n/a" }')
        printf "%-32s %-10s %-10s %-8s\n" "$label" "${o}s" "${f}s" "$ratio"
    else
        printf "%-32s %-10s\n" "$label" "${o}s"
    fi
done >> "$TMP"

# 6. Output / save / diff.
case "$mode" in
    print)
        cat "$TMP"
        ;;
    save)
        cp "$TMP" "$out_file"
        echo "==> saved to $out_file" >&2
        cat "$TMP"
        ;;
    diff)
        echo "==> current run:" >&2
        cat "$TMP"
        echo
        echo "==> diff vs $out_file:" >&2
        diff -u "$out_file" "$TMP" || true
        ;;
esac
