# ── Stage 0: Build the Rust API server (ADR 0033 — sole backend as of S10) ────
FROM rust:1-slim-trixie AS rust-server-builder

# The static ONNX Runtime archive links against the C++ standard library.
RUN apt-get update && apt-get install -y --no-install-recommends g++ && rm -rf /var/lib/apt/lists/*

WORKDIR /build
COPY server/Cargo.toml server/Cargo.lock ./
COPY server/src ./src
COPY server/migrations ./migrations
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/root/.cache/ort.pyke.io,sharing=locked \
    --mount=type=cache,target=/build/target,sharing=locked \
    cargo build --locked --release --bin arrgh-server && cp target/release/arrgh-server /build/arrgh-server

# ── Stage 1: Build the Svelte web app (ADR 0033 — sole frontend as of F6) ─────
FROM node:22-slim AS web-builder

WORKDIR /build/web-svelte
COPY web-svelte/package.json web-svelte/package-lock.json ./
RUN npm ci
COPY web-svelte/ ./
RUN npm run build

# ── Stage 2: Final image — nginx + the Rust binary ────────────────────────────
# debian:trixie-slim to match rust:1-slim-trixie's glibc — the binary is
# dynamically linked (rustls avoids needing OpenSSL, but not libc).
FROM debian:trixie-slim

RUN apt-get update && apt-get install -y nginx ca-certificates libstdc++6 && rm -rf /var/lib/apt/lists/*

# nginx: serve web on :8080, proxy /api/* to the Rust server
COPY docker/nginx.conf /etc/nginx/sites-available/default

# Rust server binary (ADR 0033)
COPY --from=rust-server-builder /build/arrgh-server /app/arrgh-server

# Plugin catalog copy — fallback when the live catalog (PluginIndexUrl) is unreachable (spec 031)
COPY plugin-index/index.json /app/plugin-index.json
COPY LICENSE /usr/share/licenses/arrgh/LICENSE

# Web assets
COPY --from=web-builder /build/web-svelte/dist /var/www/arrgh

# Startup: launch the Rust server + nginx
COPY docker/entrypoint.sh /entrypoint.sh
RUN chmod +x /entrypoint.sh

VOLUME ["/data"]
EXPOSE 8080

ENTRYPOINT ["/entrypoint.sh"]
