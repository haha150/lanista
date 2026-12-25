#!/usr/bin/env bash
# Fails when the name of the project Lanista came from appears where it is not needed.
# Allowed: legal notices, the files that read community content (community*), and the real names and addresses of
# other people's roles and repositories in the docs, and the pre-installed role haha150.ludus_tailscale.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 1
bad="$(git ls-files | grep -i ludus)"
code="$(git grep -nIi ludus -- ':!docs' ':!LICENSE' ':!*THIRD_PARTY_NOTICES.md' ':!*community*' ':!scripts' | sed 's/haha150\.ludus_tailscale//g' | grep -i 'ludus')"
docs="$(git grep -nIE '\bLudus\b|/opt/ludus|LUDUS_(API_KEY|URL)|ludus (range|user|templates|blueprint|testing|ansible|version)\b|config/ludus|source add [^ ]*ludus' -- docs | grep -v "github.com/")"
if [[ -n "$bad$code$docs" ]]; then printf '%s\n' "Old project name found:" "$bad" "$code" "$docs" | sed '/^$/d'; exit 1; fi
echo "names ok"
