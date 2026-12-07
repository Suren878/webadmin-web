#!/usr/bin/env bash
# Translate new and changed pages with an AI coding agent that runs under a subscription
# (Claude Code or Codex), then check the result and rebuild the sites. Article translations go
# straight into the article database (DB_PATH, default data/sites.sqlite) and are live at once.
#
# The same for every site repository: it lives in the platform (the repository's platform/
# submodule) and runs on the server as an unprivileged user inside a git checkout of the site
# repository, from its systemd timer (deploy/agent/ there) or by hand:
#   ./platform/deploy/sites/translate.sh
#
# Settings (environment, e.g. /etc/<site>-translate.env):
#   TRANSLATE_AGENT=claude|codex   which agent to run (default: claude)
#   TRANSLATE_LIMIT=40             files per run, keeps one run inside the plan's usage window
#   CLAUDE_CODE_OAUTH_TOKEN=…      Claude Code subscription token from `claude setup-token`
#   CLAUDE_MODEL / CODEX_MODEL     optional model override
#   GIT_PULL=1                     pull English changes from the repository first
#   GIT_PUSH=1                     commit and push accepted translations afterwards
set -euo pipefail
# the site repository: platform/deploy/sites/ → three levels up
cd "$(dirname "$0")/../../.."
HERE="platform/deploy/sites"

AGENT="${TRANSLATE_AGENT:-claude}"
LIMIT="${TRANSLATE_LIMIT:-40}"
log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*"; }

# one run at a time
exec 9>"${TMPDIR:-/tmp}/$(basename "$PWD")-translate.lock"
flock -n 9 || { log "another translation run is in progress"; exit 0; }

if [ "${GIT_PULL:-0}" = 1 ]; then
	git pull --ff-only --quiet
fi

# dependencies (skipped when package-lock.json hasn't changed)
if [ ! -d node_modules ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
	npm ci --no-audit --no-fund --silent
fi

npm run --silent translate:plan -- --limit "$LIMIT"
JOBS=$(node -e "process.stdout.write(String(require('./.translate/queue.json').jobs.length))")
if [ "$JOBS" = 0 ]; then
	log "nothing to translate"
	exit 0
fi

PROMPT="$(cat "$HERE/translate-prompt.md")"
log "running $AGENT on $JOBS file(s)"
case "$AGENT" in
	claude)
		# subscription only: an API key in the environment would take precedence and be billed
		unset ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN
		claude -p "$PROMPT" \
			--tools "Read,Write,Edit,Glob,Grep,Bash" \
			--allowedTools "Read,Write,Edit,Glob,Grep,Bash(npm run translate:plan *),Bash(npm run translate:verify *)" \
			--permission-mode acceptEdits \
			--permission-prompts none \
			--max-turns "${MAX_TURNS:-300}" \
			${CLAUDE_MODEL:+--model "$CLAUDE_MODEL"} \
			|| log "agent stopped early (usage limit or error); verified work is kept, the rest goes to the next run"
		;;
	codex)
		unset OPENAI_API_KEY
		printf '%s' "$PROMPT" | codex exec \
			--sandbox workspace-write \
			--skip-git-repo-check \
			${CODEX_MODEL:+-m "$CODEX_MODEL"} \
			- \
			|| log "agent stopped early (usage limit or error); verified work is kept, the rest goes to the next run"
		;;
	*)
		log "unknown TRANSLATE_AGENT=$AGENT (use claude or codex)"
		exit 2
		;;
esac

# the gate: only translations that pass the checks are accepted and published
if ! npm run --silent translate:verify; then
	log "some translations failed the checks; they stay unpublished until the next run fixes them"
fi

# rebuild: only translations accepted by verify are published (translations.lock.json)
npm run --silent build
log "sites rebuilt; the running server serves the new files immediately"

if [ "${GIT_PUSH:-0}" = 1 ]; then
	git add sites/*/messages sites/*/content sites/*/translations.lock.json
	if ! git diff --cached --quiet; then
		git commit --quiet -m "Translate: $(date -u +%F) ($AGENT)"
		git push --quiet
		log "translations committed and pushed"
	fi
fi
