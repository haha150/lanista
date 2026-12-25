#!/usr/bin/env bash
# Writes docs/docs/using-lanista/cli.md from the client's own help, so the page cannot describe commands that
# do not exist. Usage: scripts/gen-cli-docs.sh path/to/lanista
set -euo pipefail
BIN="$(realpath "${1:?path to the lanista client}")"
OUT="$(cd "$(dirname "$0")/.." && pwd)/docs/docs/using-lanista/cli.md"
HOME="$(mktemp -d)"; export HOME; trap 'rm -rf "${HOME}"' EXIT
walk() { # command words...
  local depth=$(( $# + 2 )) help sub
  help="$("${BIN}" "$@" --help 2>/dev/null | sed "s#${HOME}#\$HOME#g; /^Lanista client /d")"
  [[ ${depth} -gt 5 ]] && depth=5
  if [[ $# -gt 0 ]]; then printf '\n%s `lanista %s`\n\n' "$(printf '#%.0s' $(seq "${depth}"))" "$*"; fi
  printf '```text\n%s\n```\n' "$(sed '/^Global Flags:/,$d; /^Use "/d' <<<"${help}" | sed -e :a -e '/^\n*$/{$d;N;ba' -e '}')"
  for sub in $(sed -n '/^Available Commands:/,/^$/p' <<<"${help}" | awk 'NR>1 && NF {print $1}'); do
    [[ ${sub} == help || ${sub} == completion ]] || walk "$@" "${sub}"
  done
}
{
  printf -- '---\ntitle: "⌨️ CLI"\n---\n\n# CLI reference\n\nGenerated from the client: do not edit, run `make cli-docs`.\n\n'
  walk
} > "${OUT}"
