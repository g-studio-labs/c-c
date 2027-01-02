#!/bin/sh
# What a built web needs for a PDF to open in it. It runs while the image is
# built, which is on each pull request and before it is published.
#
#   check-pdf.sh [dist-web]
set -eu
dist="${1:-dist-web}"

# nginx has no type for `.mjs`: it goes out as `application/octet-stream` and,
# with `nosniff`, no browser runs it (command-and-control-813).
modules="$(find "$dist" -name '*.mjs')"
if [ -n "$modules" ]; then
  echo "These go out with a type no browser runs; see assetFileNames in vite.config.ts:" >&2
  echo "$modules" >&2
  exit 1
fi

# The build of pdf.js that is not `legacy` asks for what only the browsers of
# this year have. The other carries it, under the names of core-js. They are
# looked for by what they say to each other and not by name: every one that
# travels has to be `legacy`, the page's and the worker's.
found="$(grep -rl --include='*.js' "GetDocRequest" "$dist" || true)"
if [ "$(echo "$found" | grep -c .)" -lt 2 ]; then
  echo "pdf.js and its worker are not both in $dist. Did they change? Then this looks at nothing. Found: $found" >&2
  exit 1
fi
# shellcheck disable=SC2086 # names made by Vite, without spaces
modern="$(grep -L "__core-js_shared__" $found || true)"
if [ -n "$modern" ]; then
  echo "These are not the legacy build of pdf.js; see src/lib/pdf.ts:" >&2
  echo "$modern" >&2
  exit 1
fi
echo "ok: a PDF can open in what was built"
