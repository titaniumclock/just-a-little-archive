# Multi-stage Docker build (x86_64 & ARM64 A1 Ampere native) for just-a-little-archive monorepo
FROM rust:1-bookworm AS builder

RUN apt-get update && apt-get install -y --no-install-recommends libsqlite3-dev pkg-config \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add wasm32-unknown-unknown \
    && cargo install wasm-bindgen-cli --version 0.2.130 --locked

WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY packages ./packages
COPY apps ./apps
COPY games ./games

# 1. Build Blockheads Classic wgpu (WebGPU + WebGL2) WASM bundle
RUN cargo build -p game-blockheads-wasm --target wasm32-unknown-unknown --release \
    && wasm-bindgen --target web --no-typescript \
        --out-dir games/blockheads/web/pkg \
        target/wasm32-unknown-unknown/release/game_blockheads_wasm.wasm

# 2. Build unified Rust Axum/SQLite archive server binary
RUN cargo build -p archive-server --release

FROM debian:bookworm-slim AS runtime

RUN apt-get update && apt-get install -y --no-install-recommends libsqlite3-0 ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd -m -u 10001 appuser

WORKDIR /app

COPY --from=builder /app/target/release/just-a-little-archive /app/server
COPY --from=builder /app/packages/web-shared /app/packages/web-shared
COPY --from=builder /app/apps/hub /app/apps/hub
COPY --from=builder /app/games/saranghaeyo/web /app/games/saranghaeyo/web
COPY --from=builder /app/games/maze/web /app/games/maze/web
COPY --from=builder /app/games/blockheads/web /app/games/blockheads/web

RUN mkdir -p /app/data && chown -R appuser:appuser /app

USER appuser

ENV HOST=0.0.0.0
ENV PORT=3000
ENV DB_PATH=/app/data/rankings.db
ENV WEB_ROOT=/app
ENV RUST_LOG=info

EXPOSE 3000

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
  CMD curl -fsS http://127.0.0.1:${PORT}/api/health || exit 1

CMD ["/app/server"]
