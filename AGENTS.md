# Notes for AI agents

This repository is WebAdmin (https://github.com/Suren878/webadmin-web), the one admin for every site (pdfmx.com, tagwipe.com, editw.com, …): a Rust server (`server/`, axum + SQLite) and a single-page interface (`web/`, Svelte 5 + Vite, no SvelteKit). The interface is in Russian.

- `server/src/auth.rs`, `passkey.rs` — sign-in with passkeys, sessions in memory (each knows its person and role), the keys in `admin.sqlite`; keys are made by the first admin's link (`#setup=`), an invitation (`#invite=`) or by someone signed in, for themselves.
- `server/src/people.rs` — the people (admins and managers) and their invitations. Admin-only routes are wrapped in `admin()` in `main.rs`: servers, Google, people; a manager gets 403. The page hides those parts with `isAdmin()`.
- `server/src/servers.rs` — the site servers (address + their `ADMIN_API_KEY`) and calls to their `/admin/api/*`.
- `server/src/proxy.rs` — `/api/s/{server}/{path}` → the server's `/admin/api/{path}` with the key and `X-Admin-User`.
- `server/src/seo.rs` — the SEO walk (robots.txt, sitemap, links) and its checks; daily walks; titles, descriptions and H1 that changed between walks (`seo_changes`).
- `server/src/gsc/` — Google Search Console: `google.rs` (service account JWT, the API), `sync.rs` (daily loads into `search.sqlite`, URL Inspection), `report.rs` (reports and what to do), `countries.rs`. Tests against a stand-in Google: `flow_tests.rs`.
- `server/src/marks.rs` — marks on the charts: the site server's `/admin/api/marks` (articles), the SEO checks' changes, people's notes (`notes`).
- `server/src/ai.rs` — the AI helper: edits articles as experiments (which pages may be touched, the hard rules of `validate`, a second model's check, the effect against the rest of the site, taking an edit back by itself). The models run outside the admin: `deploy/ai-runner.py` on a computer with Claude Code, Codex or Gemini asks `/api/ai/runner/next` for a prompt with its key and returns the answer. `gsc/report.rs` has `ai_candidates` and `ai_effect`. A model never calls a site: it writes text, `ai.rs` decides.
- `web/src/lib/actions.js` — a site's goal, funnel steps and their names: from the site (`stats` in its `/admin/api/sites` entry, `labels` and `funnel.steps` in its reports), a person's choice per site, and the defaults of a site that says nothing. Screens never hard-code `download` or step names: they ask this file.
- SEO for AI: `seo.rs` checks robots.txt for closed AI search robots, structured data types, FAQ markup, old dates; the «ИИ» tab (`web/src/pages/seo/Ai.svelte`) shows visits from assistants and the robots the site servers count (`stats?parts=bots`).
- `web/src/pages/` — Overview, Traffic (visits; its funnel, paths, speed and marks in `pages/traffic/`), Articles, Article (editor), Seo (tabs in `pages/seo/`), Settings; `web/src/lib/` — api, router, state, formatting, periods, passkeys, seo words.

The site servers live in other repositories (`../pdf/server`, `../office/server`): their API is documented in their `server/README.md`. Visits are counted there (`server/src/stats/`), not here.

The admin lives under a path, `BASE_PATH` (`/webadmin` in Docker; empty in development), often on a site's own domain (`https://pdfmx.com/webadmin/`). In the page, addresses are the page's own (`/traffic/1/pdf`): links go through `to()` from `lib/router.svelte.js`, requests through `api()`, and what the browser remembers through `saved` (`lib/saved.js`, keys prefixed `webadmin:`), never `localStorage` directly — the site on the same domain has its own keys there. The server nests everything under the path (`under()` in `main.rs`); the session cookie is limited to it. Deployment: `install.sh` (see README).

Commands: `cd server && cargo test`, `cd web && npm run build`. Never send a server's API key to the browser; every `/api/*` but `/api/auth/*` needs a session, and changes need the admin's own `Origin`.
