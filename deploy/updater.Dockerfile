# The updater (deploy/updater.sh, the service `updater` in docker-compose.yml): bash, git, jq and
# the Docker CLI with Compose. The script itself is read from the admin's folder, so an update
# brings its new version; this image changes only with `./install.sh`.
FROM alpine:3
RUN apk add --no-cache bash git jq docker-cli docker-cli-compose docker-cli-buildx \
    && git config --system --add safe.directory '*'
