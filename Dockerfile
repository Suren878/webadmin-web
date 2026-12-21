# WebAdmin: the page (Svelte + Vite) and its Rust server in one small image. One image works
# under any path: BASE_PATH is given when it starts (docker-compose.yml passes it), and the page
# is built with a placeholder the server puts the path in (server/src/page.rs). A release's
# image is built by .github/workflows/release.yml; the updater takes it from there.

# ---- 1. the page ---------------------------------------------------------------
FROM node:24-bookworm-slim AS web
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
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10002 --home /data admin && mkdir -p /data && chown admin /data
COPY --from=server /src/server/target/release/webadmin /app/webadmin
COPY --from=web /src/web/dist /app/web
# BASE_PATH: empty for the root of a domain of its own, /webadmin under a site's domain
ENV HOST=0.0.0.0 PORT=8090 DB_PATH=/data/admin.sqlite WEB_DIR=/app/web BASE_PATH=
USER admin
EXPOSE 8090
VOLUME /data
CMD ["/app/webadmin"]
