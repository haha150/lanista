#!/usr/bin/env bash
# Checks who reaches whom with real connections.
# Usage: try.sh "<vm10|vm20|own address of net> <address> <port> <yes|no>" ...
#        try.sh --watch <file> "<from> <address> <port>" ...   tries until the file is gone, prints what got through
set -uo pipefail
connects() { # from address port
  local ns=$1 bind=()
  [[ $1 == vm* ]] || { ns=net; bind=(--interface "$1"); }
  ip netns exec "$ns" curl -s -o /dev/null -m "${LIMIT:-2}" "${bind[@]}" "http://$2:$3/"
}
if [ "$1" = --watch ]; then
  file=$2; shift 2
  while [ -e "$file" ]; do
    # shellcheck disable=SC2086
    for t in "$@"; do LIMIT=0.3 connects $t && echo "open: $t"; done
  done
  exit 0
fi
fail=0
for t in "$@"; do
  read -r from to port want <<<"$t"
  got=no; connects "$from" "$to" "$port" && got=yes
  [ "$got" = "$want" ] && echo "ok   $t" || { echo "FAIL $t"; fail=1; }
done
exit $fail
