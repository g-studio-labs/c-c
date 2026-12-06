#!/usr/bin/env bash
# Creates or updates (by name) the repository rulesets in github/rulesets/. Idempotent.
# Needs `gh` logged in as an admin of the repository. Usage: apply-rulesets.sh [owner/repo]
# (command-and-control-639)
set -euo pipefail
repo="${1:-g-studio-labs/c-c}"
dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/rulesets"
for f in "$dir"/*.json; do
  name="$(jq -r .name "$f")"
  id="$(gh api "repos/$repo/rulesets" --jq ".[] | select(.name == \"$name\") | .id")"
  if [ -n "$id" ]; then
    gh api -X PUT "repos/$repo/rulesets/$id" --input "$f" >/dev/null
    echo "updated $name ($id)"
  else
    gh api -X POST "repos/$repo/rulesets" --input "$f" >/dev/null
    echo "created $name"
  fi
done
