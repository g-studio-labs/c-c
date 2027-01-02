#!/usr/bin/env bash
# Leaves the `.gz` files next to the ones of a built `dist-web`, with the same
# line of the image: it is taken out of `web/Dockerfile`, not written again.
#
#   compress.sh [dist-web]
set -euo pipefail
cd "$(dirname "$0")/.."
dist="${1:-dist-web}"
line="$(sed -n 's/^RUN \(find dist-web\/assets .*gzip.*\)$/\1/p' web/Dockerfile)"
[[ -n "$line" ]] || { echo "compress.sh: web/Dockerfile does not compress any more" >&2; exit 1; }
find "$dist/assets" -name '*.gz' -delete
bash -c "${line//dist-web/$dist}"
