#!/usr/bin/env bash
# WebAdmin on this server, in one go:
#
#   ./install.sh admin.example.com                   the admin at https://admin.example.com/
#   BASE_PATH=/webadmin ./install.sh tools.example.com     under a path of a site's own domain
#
# A domain of its own is safer: on a site's domain the admin shares the site's origin, so a script
# on the site's pages could act in the admin for whoever is signed in there (weighty actions ask
# for the passkey again, the rest does not). The script refuses the root of a site's domain, and
# warns about a path on it.
#
# It looks at what answers HTTPS here (a site's Caddy in Docker, a Caddy on the server, or
# nothing), writes .env, builds and starts the container and prints the one-time link that makes
# the first passkey. Run it again after `git pull` to update: the data stays in its volume.
# It also starts the updater, which lets an admin update the admin from git in its settings
# («Обновления»); UPDATER=off ./install.sh (or UPDATER=off in .env) leaves it out. Updates come
# only from the repository this folder was cloned from (UPDATER_REPO in .env; another one:
# UPDATER_REPO=https://github.com/you/fork ./install.sh): the page cannot change it.
set -euo pipefail
cd "$(dirname "$0")"

say() { printf '%s\n' "$*"; }
die() {
	printf 'Error: %s\n' "$*" >&2
	exit 1
}
# a value from the .env of an earlier run
was() { [ -f .env ] && grep -E "^$1=" .env | tail -n1 | cut -d= -f2- || true; }

command -v docker >/dev/null 2>&1 || die "Docker is needed: https://docs.docker.com/engine/install/"
docker compose version >/dev/null 2>&1 || die "Docker Compose v2 is needed (the \"docker compose\" command)"

configured_host="$(was ADMIN_HOST)"
configured_base="$(was BASE_PATH)"
# read before a reconfiguration writes .env anew
configured_updater="$(was UPDATER)"
domain="${1:-$configured_host}"
if [ -z "$domain" ] && [ -t 0 ]; then
	read -rp "The domain the admin will be on (for example admin.example.com): " domain
fi
domain="$(printf '%s' "$domain" | tr '[:upper:]' '[:lower:]' | sed -E 's#^https?://##; s#/.*$##')"
[ -n "$domain" ] || die "give a domain: ./install.sh admin.example.com"
base="${BASE_PATH:-$configured_base}"
# a new installation: the root of its domain; one from before keeps the path it had
if [ -z "$base" ]; then
	[ -n "$configured_host" ] && base=/webadmin || base=/
fi
base="/$(printf '%s' "$base" | sed -E 's#^/+##; s#/+$##')"
[ "$base" = "/" ] && shown="" || shown="$base"

# ---- pick a proxy for a new installation or an explicit reconfiguration ------------------------
site_caddy="" own_caddy=""
host_proxy=""
configure_proxy() {
	local name project network
	while read -r name project; do
		[ -z "$name" ] && continue
		if [ "$project" = "webadmin" ]; then own_caddy="$name"; else site_caddy="$name" && break; fi
	done < <(docker ps --filter publish=443 --format '{{.Names}} {{.Label "com.docker.compose.project"}}')

	if [ -z "$site_caddy" ] && [ -z "$own_caddy" ] && command -v ss >/dev/null 2>&1 && ss -ltnH 'sport = :443' 2>/dev/null | grep -q .; then
		host_proxy="yes"
	fi

	# a site's domain: its Caddy has a block for it
	local proxy_file=""
	if [ -n "$site_caddy" ]; then
		proxy_file="$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/etc/caddy/Caddyfile"}}{{.Source}}{{end}}{{end}}' "$site_caddy")"
	elif [ -n "$host_proxy" ]; then
		proxy_file=/etc/caddy/Caddyfile
	fi
	if [ -n "$proxy_file" ] && grep -qE "(^|[ ,])${domain//./\\.}([ ,{:]|$)" "$proxy_file" 2>/dev/null; then
		[ "$base" = / ] && die "$domain is a site's domain here ($proxy_file): give the admin a domain of its own, ./install.sh admin.$domain (point it at this server first), or a path on this one, BASE_PATH=/webadmin ./install.sh $domain"
		say "Note: https://$domain$shown/ shares its origin with the site $domain. A script on the site's pages could act in the admin for whoever is signed in there; weighty actions ask for the passkey again, the rest does not. A domain of its own is safer: ./install.sh admin.$domain"
	fi

	{
		say "# written by install.sh; pass a domain to reconfigure"
		say "ADMIN_HOST=$domain"
		say "BASE_PATH=$base"
		if [ -n "$site_caddy" ]; then
			network="$(docker inspect -f '{{range $k, $v := .NetworkSettings.Networks}}{{$k}} {{end}}' "$site_caddy" | awk '{print $1}')"
			[ -n "$network" ] || die "could not find the network of the container $site_caddy"
			say "SITE_NETWORK=$network"
			say "COMPOSE_FILE=docker-compose.yml:deploy/behind-site.yml"
		elif [ -n "$host_proxy" ]; then
			say "COMPOSE_FILE=docker-compose.yml:deploy/on-host.yml"
		else
			say "COMPOSE_PROFILES=caddy"
		fi
	} >.env.new
	mv .env.new .env

	if [ -n "$site_caddy" ]; then
		say "HTTPS here is answered by the sites' Caddy ($site_caddy): the admin goes behind it, at https://$domain$shown/"
	elif [ -n "$host_proxy" ]; then
		say "Port 443 is taken by a proxy on the server itself: the admin will listen on 127.0.0.1:8090"
	else
		say "The admin will use its own Caddy for $domain"
	fi
}

if [ -n "$configured_host" ] && [ "$#" -eq 0 ] && [ -z "${BASE_PATH:-}" ]; then
	say "Updating https://$domain$shown/ with the existing .env and proxy settings"
else
	configure_proxy
fi

# ---- the updater -------------------------------------------------------------------------------
# a line of .env, replaced or added
put_env() {
	{
		grep -vE "^$1=" .env || true
		printf '%s=%s\n' "$1" "$2"
	} >.env.new
	mv .env.new .env
}
updater="${UPDATER:-$configured_updater}"
[ "$updater" = off ] || updater=on
profiles="$(was COMPOSE_PROFILES | tr ',' '\n' | grep -vx -e updater -e '' | paste -sd, - || true)"
[ "$updater" = on ] && profiles="${profiles:+$profiles,}updater"
put_env UPDATER "$updater"
put_env WEBADMIN_DIR "$PWD"
# the only repository updates come from: given, kept from before, or the folder's own origin (an
# https address, without a login or token in it)
updater_repo="${UPDATER_REPO:-$(was UPDATER_REPO)}"
if [ -z "$updater_repo" ]; then
	updater_repo="$(git remote get-url origin 2>/dev/null | sed -E 's#^(https://)[^/@]*@#\1#' || true)"
	case "$updater_repo" in https://*) ;; *) updater_repo="" ;; esac
fi
if [ -n "$updater_repo" ]; then
	put_env UPDATER_REPO "$updater_repo"
	export UPDATER_REPO="$updater_repo"
fi
if [ -n "$profiles" ]; then
	put_env COMPOSE_PROFILES "$profiles"
else
	grep -v '^COMPOSE_PROFILES=' .env >.env.new || true
	mv .env.new .env
fi
[ "$updater" = on ] || docker compose --profile updater rm -sf updater >/dev/null 2>&1 || true

# ---- build and start ---------------------------------------------------------------------------
say "Building and starting (a few minutes the first time)…"
# the version, shown in the settings: the commit and the release it is (or comes after)
WEBADMIN_COMMIT="$(git rev-parse HEAD 2>/dev/null || true)"
WEBADMIN_VERSION="$(git describe --tags --match 'v[0-9]*' HEAD 2>/dev/null || true)"
export WEBADMIN_COMMIT WEBADMIN_VERSION
docker compose up -d --build --remove-orphans
[ "$updater" = on ] && say "Updates from git: in the admin's settings, «Обновления» (UPDATER=off ./install.sh turns them off)${updater_repo:+, only from $updater_repo}"

# ---- the site's Caddy forwards to the admin ----------------------------------------------------
# What to add to that Caddy's Caddyfile: a part of the site's block (tools.example.com/webadmin), or a
# block of its own when the admin has a domain of its own.
advise() {
	local to="$1" file="$2" reload="$3"
	say ""
	if [ -n "$shown" ] && grep -qE "(^|[ ,])${domain//./\\.}([ ,{:]|$)" "$file" 2>/dev/null; then
		say "One thing left: for https://$domain$shown/ to open the admin, add this at the top of the $domain block in $file"
		say "(and wrap what the block had in handle { … }; an example: deploy/site-caddy.txt):"
		printf '\n\t@webadmin {\n\t\thost %s\n\t\tpath %s %s/*\n\t}\n\thandle @webadmin {\n\t\treverse_proxy %s\n\t}\n\n' "$domain" "$shown" "$shown" "$to"
	else
		say "One thing left: add a block for $domain to ${file:-Caddyfile}:"
		printf '\n%s {\n\treverse_proxy %s\n}\n\n' "$domain" "$to"
	fi
	say "and reload it: $reload"
}
if [ -n "$site_caddy" ]; then
	file="$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/etc/caddy/Caddyfile"}}{{.Source}}{{end}}{{end}}' "$site_caddy")"
	if docker exec "$site_caddy" grep -q "reverse_proxy webadmin:8090" /etc/caddy/Caddyfile 2>/dev/null; then
		: # it forwards to the admin already
	elif [ -n "$file" ] && grep -q "reverse_proxy webadmin:8090" "$file" 2>/dev/null; then
		# the file changed on disk (git pull), the running Caddy still has the old one
		say "The sites' Caddyfile already leads to the admin, but Caddy has not reloaded it yet."
		if [ -t 0 ]; then
			read -rp "Restart $site_caddy now (the sites are down for a couple of seconds)? [Y/n] " yes
			case "${yes:-y}" in [Yy]*) docker restart "$site_caddy" >/dev/null ;; esac
		else
			say "  restart it: docker restart $site_caddy"
		fi
	else
		advise "webadmin:8090" "$file" "docker restart $site_caddy"
	fi
elif [ -n "$host_proxy" ]; then
	file=/etc/caddy/Caddyfile
	grep -q "127.0.0.1:8090" "$file" 2>/dev/null || advise "127.0.0.1:8090" "$file" "sudo systemctl reload caddy"
fi

# ---- the link ----------------------------------------------------------------------------------
say ""
link=""
for _ in $(seq 1 30); do
	# the output of the latest start only
	out="$(docker compose logs --no-log-prefix webadmin 2>/dev/null | awk '/^admin on /{buf=""} {buf=buf $0 "\n"} END{printf "%s", buf}')"
	link="$(printf '%s' "$out" | sed -n 's/^ *setup link: //p' | tail -n1)"
	[ -n "$link" ] && break
	printf '%s' "$out" | grep -q '^admin on ' && break
	sleep 1
done

if [ -n "$link" ]; then
	say "Done. Open the link and make your sign-in key (Face ID, Touch ID or a phone):"
	say ""
	say "  $link"
	say ""
	say "The link works once and until the admin restarts. After that, sign in at https://$domain$shown/"
elif printf '%s' "${out:-}" | grep -q '^admin on '; then
	say "Done. There are sign-in keys already: https://$domain$shown/"
	say "(all keys lost? docker compose exec webadmin /app/webadmin reset-keys && docker compose restart webadmin && ./install.sh)"
else
	say "The admin did not answer in 30 seconds. Its log: docker compose logs webadmin"
	exit 1
fi

if command -v curl >/dev/null 2>&1 && ! curl -fsS --max-time 10 "https://$domain$shown/healthz" >/dev/null 2>&1; then
	say ""
	say "https://$domain$shown/ does not open from outside yet: check that the domain points at this server and that Caddy has reloaded its settings."
fi
