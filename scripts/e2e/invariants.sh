#!/usr/bin/env bash
# 不变量连跑门禁：核心 crate 的 lib 测试连续 N 次，0 失败 0 flaky 才放行。
# 只跑已编译的 lib 测试，避免每次重新编译；RUNS 默认 100。

set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

RUNS="${RUNS:-100}"
CRATES=(openbot-core openbot-store openbot-a2a openbot-actors)
LOG_DIR="${TMPDIR:-/tmp}/openbot-invariants"
mkdir -p "$LOG_DIR"
failures=0
started=$(date +%s)

for i in $(seq 1 "$RUNS"); do
  for crate in "${CRATES[@]}"; do
    if ! cargo test --locked -p "$crate" --lib --quiet > "$LOG_DIR/$crate.log" 2>&1; then
      failures=$((failures + 1))
      echo "FAIL run=$i crate=$crate (see $LOG_DIR/$crate.log)"
    fi
  done
  if (( i % 20 == 0 )); then
    echo "progress: $i/$RUNS runs, failures=$failures"
  fi
done

elapsed=$(( $(date +%s) - started ))
echo "runs=$RUNS crates=${#CRATES[@]} total_test_executions=$((RUNS * ${#CRATES[@]})) failures=$failures elapsed_seconds=$elapsed"
if (( failures > 0 )); then
  echo "invariant gate FAILED"
  exit 1
fi
echo "invariant gate passed: 0 flaky"
