# syntax=docker/dockerfile:1
# Blooming panel image: frontend assets + one statically linked Rust binary.

FROM node:22-alpine AS frontend
WORKDIR /build
COPY panel/frontend/package.json panel/frontend/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY panel/frontend/ ./
RUN npm run build

FROM rust:1-slim-bookworm AS backend
WORKDIR /src
RUN apt-get update \
    && apt-get install -y --no-install-recommends pkg-config \
    && rm -rf /var/lib/apt/lists/*
COPY Cargo.toml rust-toolchain.toml ./
COPY panel/backend/Cargo.toml panel/backend/Cargo.toml
COPY panel/backend/src panel/backend/src
COPY panel/backend/migrations panel/backend/migrations
# The workspace lists the daemon as a member; give Cargo a valid empty target so
# the panel can be built without copying daemon sources.
RUN mkdir -p daemon/src && printf 'fn main() {}\n' > daemon/src/main.rs \
    && printf '[package]\nname = "blooming-daemon"\nversion = "1.0.0"\nedition = "2021"\n\n[[bin]]\nname = "blooming-daemon"\npath = "src/main.rs"\n' > daemon/Cargo.toml
RUN cargo build --release -p blooming-panel

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates tini \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 blooming \
    && useradd --system --uid 10001 --gid blooming --home /app --shell /usr/sbin/nologin blooming \
    && mkdir -p /app/frontend \
    && chown -R blooming:blooming /app

COPY --from=backend /src/target/release/blooming-panel /usr/local/bin/blooming-panel
COPY --from=backend /src/panel/backend/migrations /app/migrations
COPY --from=frontend /build/dist /app/frontend

ENV BIND_ADDR=0.0.0.0:3000 \
    FRONTEND_DIR=/app/frontend \
    RUST_LOG=blooming_panel=info,tower_http=warn

USER blooming
WORKDIR /app
EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=3s --start-period=20s --retries=3 \
    CMD timeout 2 bash -c '</dev/tcp/127.0.0.1/3000' || exit 1

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/blooming-panel"]
