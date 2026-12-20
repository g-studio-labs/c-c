# Build box image for gstd (`rust-box`), running the full verification gate:
# Rust (`core/`, `desktop/`, `voice/`, `mcp/`, `ops/`, `diagram/`), Go + Postgres 18/pgvector (`backend/`),
# and TypeScript/ESLint/Vitest (`app/`).
#
# No secrets: none are needed to build or run tests.
FROM ubuntu:24.04

ARG CLANG_MAJOR=21
ARG GO_VERSION=1.27.4
ARG BUN_VERSION=1.4.2
ENV DEBIAN_FRONTEND=noninteractive

# GPUI/voice Linux dependencies, Xvfb visual-pass tools, Python for box_sweep/tests, and unzip for Bun.
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl wget gnupg lsb-release software-properties-common \
      git rsync tar xz-utils zstd unzip python3 pkg-config make \
      gcc g++ clang libfontconfig-dev libwayland-dev libxkbcommon-x11-dev \
      libx11-xcb-dev libssl-dev libzstd-dev libasound2-dev \
      vulkan-validationlayers libvulkan1 libglib2.0-dev \
      xvfb xdotool maim mesa-vulkan-drivers fonts-dejavu-core fonts-noto-color-emoji \
      mold \
    && rm -rf /var/lib/apt/lists/*

# libwebrtc bundles its own libc++, and webrtc-sys refuses to build with Ubuntu 24.04's default clang 18.
RUN wget -qO /tmp/llvm.sh https://apt.llvm.org/llvm.sh \
    && bash /tmp/llvm.sh "$CLANG_MAJOR" \
    && rm -rf /tmp/llvm.sh /var/lib/apt/lists/*
ENV CC=clang-${CLANG_MAJOR} CXX=clang++-${CLANG_MAJOR}

# Match CI versions for app (Node 24 + Bun) and backend (PostgreSQL 18 + pgvector).
RUN install -d -m 0755 /etc/apt/keyrings \
    && curl -fsSL https://deb.nodesource.com/gpgkey/nodesource-repo.gpg.key | gpg --dearmor -o /etc/apt/keyrings/nodesource.gpg \
    && echo "deb [signed-by=/etc/apt/keyrings/nodesource.gpg] https://deb.nodesource.com/node_24.x nodistro main" > /etc/apt/sources.list.d/nodesource.list \
    && curl -fsSL https://www.postgresql.org/media/keys/ACCC4CF8.asc | gpg --dearmor -o /etc/apt/keyrings/pgdg.gpg \
    && echo "deb [signed-by=/etc/apt/keyrings/pgdg.gpg] https://apt.postgresql.org/pub/repos/apt noble-pgdg main" > /etc/apt/sources.list.d/pgdg.list \
    && apt-get update && apt-get install -y --no-install-recommends \
      nodejs \
      postgresql-18 \
      postgresql-18-pgvector \
    && (pg_dropcluster 18 main || true) \
    && rm -rf /var/lib/apt/lists/*

# Install Go matching backend CI / Dockerfile.
RUN curl -fsSL "https://go.dev/dl/go${GO_VERSION}.linux-amd64.tar.gz" -o /tmp/go.tgz \
    && tar -C /usr/local -xzf /tmp/go.tgz \
    && rm -f /tmp/go.tgz

# Install Bun system-wide; runtime cache stays in /work/cache/bun via Pod env.
ENV BUN_INSTALL=/opt/bun
RUN curl -fsSL https://bun.sh/install | bash -s -- "bun-v${BUN_VERSION}" \
    && chmod -R a+rX /opt/bun

# Rust toolchain lives in the image; CARGO_HOME and CARGO_TARGET_DIR live on the capped /work volume.
ENV RUSTUP_HOME=/opt/rustup \
    PATH=/opt/cargo-bin/bin:/usr/local/go/bin:/opt/bun/bin:/usr/lib/postgresql/18/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | CARGO_HOME=/opt/cargo-bin sh -s -- -y --profile minimal --default-toolchain stable --no-modify-path \
    && chmod -R a+rX /opt/rustup /opt/cargo-bin

COPY with-ephemeral-postgres.sh /usr/local/bin/with-ephemeral-postgres
RUN chmod 0755 /usr/local/bin/with-ephemeral-postgres \
    && node --version \
    && go version \
    && bun --version \
    && /usr/lib/postgresql/18/bin/postgres --version \
    && test -f /usr/share/postgresql/18/extension/vector.control \
    && test -x /usr/local/bin/with-ephemeral-postgres

# Ubuntu 24.04 already provides user `ubuntu` with uid 1000.
USER 1000:1000
WORKDIR /work/src
CMD ["sleep", "infinity"]
