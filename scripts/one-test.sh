#!/usr/bin/env bash
# Shows the output of `cargo test FILTER` and fails unless exactly one test ran and passed: cargo is content when the
# filter matches nothing, for example after a test got another name.
set -euo pipefail
passed=0
while IFS= read -r line; do
  printf '%s\n' "${line}"
  [[ ${line} =~ ^test\ result:\ ok\.\ ([0-9]+)\ passed ]] && passed=$((passed + BASH_REMATCH[1]))
done
[[ ${passed} -eq 1 ]] || { echo "expected 1 passed test, got ${passed}"; exit 1; }
