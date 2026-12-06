# WebAdmin: the page (Svelte + Vite) and its Rust server in one small image.

# ---- 1. the page ---------------------------------------------------------------
FROM node:24-bookworm-slim AS web
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# ---- 2. the server -------------------------------------------------------------
FROM rust:1-bookworm AS server
WORKDIR /src/server
COPY server/ ./
RUN cargo build --release

# ---- 3. run --------------------------------------------------------------------
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10002 --home /data admin && mkdir -p /data && chown admin /data
COPY --from=server /src/server/target/release/webadmin /app/webadmin
COPY --from=web /src/web/dist /app/web
ENV HOST=0.0.0.0 PORT=8090 DB_PATH=/data/admin.sqlite WEB_DIR=/app/web
USER admin
EXPOSE 8090
VOLUME /data
CMD ["/app/webadmin"]
