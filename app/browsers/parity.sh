#!/usr/bin/env bash
# That `server.mjs` answers what the nginx of production would: the same
# status and headers for one file of each kind, and as many bytes when there is
# a file. Needs docker.
#
#   parity.sh [dist-web]
set -euo pipefail
cd "$(dirname "$0")/.."
dist="$(realpath "${1:-dist-web}")"
image="$(sed -n 's/^FROM \(nginx:[^ ]*\).*/\1/p' web/Dockerfile)"
work="$(mktemp -d)"
box="$(docker run -d --rm -p 127.0.0.1::8080 -v "$PWD/web/nginx.conf:/etc/nginx/conf.d/default.conf:ro" \
  -v "$PWD/web/security-headers.conf:/etc/nginx/snippets/security-headers.conf:ro" -v "$dist:/usr/share/nginx/html/app:ro" "$image")"
node browsers/server.mjs "$dist" > "$work/url" & fake=$!
trap 'kill "$fake"; docker stop -t 1 "$box" >/dev/null; rm -rf "$work"' EXIT
real="http://$(docker port "$box" 8080 | head -1)"
for _ in $(seq 50); do [[ -s "$work/url" ]] && curl -s -o /dev/null "$real/healthz" && break; sleep 0.1; done
ours="$(cat "$work/url")"

ask() {
  curl -s -o /dev/null -D - -w '%{http_code} bytes: %{size_download}\n' -H 'X-Plain: 1' "${@:2}" "$1" | tr -d '\r' |
    sed 's/^200 bytes/bytes/' | grep -viE '^[0-9]+ bytes' |
    grep -viE '^(date|server|connection|keep-alive|etag|last-modified|accept-ranges|content-length|transfer-encoding):|^$' | sed 's/^HTTP[^ ]* \([0-9]*\).*/\1/' | sed 's/^\([A-Za-z-]*\):/\L\1:/' | sort
}
paths=(/app/ /app/my-work /app/sw.js /app/manifest.webmanifest /app/assets/not-there.js "/tasks?doc=x")
for kind in js mjs css wasm woff2 svg png; do
  file="$(cd "$dist" && find assets -name "*.$kind" | sort | head -1)"
  [[ -z "$file" ]] || paths+=("/app/$file")
done
status=0
for path in "${paths[@]}"; do
  for encoding in gzip identity; do
    if difference="$(diff <(ask "$real$path" -H "Accept-Encoding: $encoding") <(ask "$ours$path" -H "Accept-Encoding: $encoding"))"; then
      echo "ok: $path ($encoding)"
    else
      echo "different: $path ($encoding)"; echo "$difference"; status=1
    fi
  done
done
exit "$status"
