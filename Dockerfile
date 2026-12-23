# WebAdmin: the page (Svelte + Vite) and its Rust server in one small image.

# The path the admin is served under (tools.example.com/webadmin); "/" for the domain's root. The page's
# addresses are fixed when it is built, so it is a build argument (docker-compose.yml passes it).
ARG BASE_PATH=/webadmin

# ---- 1. the page ---------------------------------------------------------------
FROM node:24-bookworm-slim AS web
ARG BASE_PATH
WORKDIR /src/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
# the article editor's SEO checks are the kit's, the same the import and the translation use
COPY kit/src/seo-lint.js /src/kit/src/seo-lint.js
RUN npm run build

# ---- 2. the server -------------------------------------------------------------
FROM rust:1-bookworm AS server
WORKDIR /src/server
COPY server/ ./
RUN cargo build --release --locked

# ---- 3. run --------------------------------------------------------------------
FROM debian:bookworm-slim
ARG BASE_PATH
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10002 --home /data admin && mkdir -p /data && chown admin /data
COPY --from=server /src/server/target/release/webadmin /app/webadmin
COPY --from=web /src/web/dist /app/web
ENV HOST=0.0.0.0 PORT=8090 DB_PATH=/data/admin.sqlite WEB_DIR=/app/web BASE_PATH=${BASE_PATH}
USER admin
EXPOSE 8090
VOLUME /data
CMD ["/app/webadmin"]
