# La versión web de cac (W1). Se construye desde la raíz del repo, porque lleva
# dentro el core (`core/`, por `wasm/`):
#   docker build -f app/web/Dockerfile .
#
# Los mismos ficheros dan la misma imagen: las bases van por su suma, cargo y
# bun por su lock, y las herramientas del .wasm las comprueba
# `wasm/install-tools.sh`.

# El core, en WebAssembly. Va aparte y primero: tarda minutos, y sólo cambia si
# cambia él o los textos de la app, que lleva dentro (`core/src/texts.rs`).
FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94 AS core
RUN rustup target add wasm32-unknown-unknown
WORKDIR /src/wasm
COPY wasm/Cargo.lock wasm/install-tools.sh ./
RUN ./install-tools.sh /usr/local/bin
COPY core /src/core
COPY app/src/locales /src/app/src/locales
COPY wasm ./
RUN ./build.sh

FROM oven/bun:1.4.2@sha256:9114c058aeae42162ee16dd5084b95fe9473970bb6bcb5b232ab1630f0546895 AS build
WORKDIR /src/app
COPY app/package.json app/bun.lock* ./
RUN bun install --frozen-lockfile
COPY app ./
COPY --from=core /src/wasm/pkg /src/wasm/pkg
RUN bun run build:web && web/check-pdf.sh dist-web
# Comprimido aquí una vez y no en cada petición (`gzip_static`, nginx.conf): el
# .wasm pesa millón y medio de bytes, y así baja en la tercera parte.
RUN find dist-web/assets -type f \( -name '*.js' -o -name '*.css' -o -name '*.wasm' \) -exec gzip -9 -k -n {} +

FROM nginx:1.27-alpine@sha256:65645c7bb6a0661892a8b03b89d0743208a18dd2f3f17a54ef4b76fb8e2f2a10
COPY app/web/nginx.conf /etc/nginx/conf.d/default.conf
COPY app/web/security-headers.conf /etc/nginx/snippets/security-headers.conf
# The pieces of the versions published before: a tab opened before a deployment
# still asks for them by name, and without them it half breaks. Two of them
# because both were served on the same day. Set by digest right before pushing.
COPY --from=ghcr.io/g-studio-labs/c-c/web@sha256:f8f26be7a6483bcd0d49e964267489a54042456e2b51e84bcf3e67c9aa33faad /usr/share/nginx/html/app/assets /usr/share/nginx/html/app/assets
COPY --from=ghcr.io/g-studio-labs/c-c/web@sha256:698ccb3e339f014e8f7583e10ac6955a58d7aa89c08923a8b58016a3932ab9ca /usr/share/nginx/html/app/assets /usr/share/nginx/html/app/assets
# Bajo /app/ porque así llegan las rutas: el Gateway no reescribe el prefijo.
COPY --from=build /src/app/dist-web /usr/share/nginx/html/app
EXPOSE 8080
