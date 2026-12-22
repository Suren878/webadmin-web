# The site server of the WebAdmin platform: one small image for any number of sites. The sites'
# builds are mounted (or copied in by a site's own Dockerfile) and named in SITES; the articles
# and the visits live in /data.
#   docker build -t site-server platform/site-server
#   docker run -v ./data:/data -v ./sites/my/build:/app/sites/my:ro -e SITES=example.com=/app/sites/my site-server

FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock schema.sql ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN useradd --system --uid 10001 --home /app sites \
	&& mkdir -p /app/sites /data && chown sites:sites /data
COPY --from=build /src/target/release/site-server /app/server
ENV PORT=8080 HOST=0.0.0.0 DB_PATH=/data/sites.sqlite
# memory that is freed goes back to the system: glibc otherwise keeps it, in a heap per thread
ENV MALLOC_ARENA_MAX=2 MALLOC_MMAP_THRESHOLD_=131072 MALLOC_TRIM_THRESHOLD_=131072
USER sites
VOLUME ["/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s CMD ["/bin/bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8080 && printf 'GET /healthz HTTP/1.0\\r\\n\\r\\n' >&3 && grep -q ok <&3"]
CMD ["/app/server"]
