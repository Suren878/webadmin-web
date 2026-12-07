# Notes for AI agents

This repository is WebAdmin (https://github.com/Suren878/webadmin-web): the one admin for every site (pdfmx.com, tagwipe.com, editw.com, …) and everything the sites share. Three parts:

- **the admin**: a Rust server (`server/`, axum + SQLite) and a single-page interface (`web/`, Svelte 5 + Vite, no SvelteKit). The interface is in Russian.
- **the site server** (`site-server/`, Rust): one binary for any number of sites. It serves their static builds by domain, renders their articles from SQLite, counts their visits (`src/stats/`, beacons from its own script `src/stats/client.js`, served at `/api/e.js`) and answers the admin at `/admin/api/*`. Its API and settings are in `site-server/README.md`.
- **the kit** (`kit/`, the npm package `@sites/kit`): what a SvelteKit site is built with — the parts every site shows and their styles (`kit/src/ui/`: one look for all the sites), languages, content, SEO, shells, the build (`siteConfig` in `vite.js`), the shared routes (`kit/src/routes/`), the translation, article and IndexNow scripts (`site-translate`, `site-articles`, `site-indexnow`).

Sites live in their own repositories and take this one in as the folder `platform/` (a git submodule). Nothing about a particular site belongs in the code here: a site says what it is in its `site.config.js` (name, address, languages, page types, and `stats`: its goal, funnel steps and event names), the build writes that to `_site.json`, and the site server reads it. A part that more than one site has belongs in the kit, not copied into each site; a site keeps only what is its own (its logo, tools, accent color). A change to the kit or the site server must keep every site working: run `cd site-server && cargo test`, and build a site against the change before calling it done.

The admin's parts:

- `server/src/auth.rs`, `passkey.rs` — sign-in with passkeys, sessions in memory (each knows its person and role), the keys in `admin.sqlite`; keys are made by the first admin's link (`#setup=`), an invitation (`#invite=`) or by someone signed in, for themselves.
- `server/src/people.rs` — the people (admins and managers) and their invitations. Admin-only routes are wrapped in `admin()` in `main.rs`: servers, Google, people; a manager gets 403. The page hides those parts with `isAdmin()`.
- `server/src/servers.rs` — the site servers (address + their `ADMIN_API_KEY`) and calls to their `/admin/api/*`.
- `server/src/proxy.rs` — `/api/s/{server}/{path}` → the server's `/admin/api/{path}` with the key and `X-Admin-User`.
- `server/src/seo.rs` — the SEO walk (robots.txt, sitemap, links) and its checks; daily walks; titles, descriptions and H1 that changed between walks (`seo_changes`).
- `server/src/gsc/` — Google Search Console: `google.rs` (service account JWT, the API), `sync.rs` (daily loads into `search.sqlite`, URL Inspection), `report.rs` (reports and what to do), `countries.rs`. Tests against a stand-in Google: `flow_tests.rs`.
- `server/src/marks.rs` — marks on the charts: the site server's `/admin/api/marks` (articles), the SEO checks' changes, people's notes (`notes`).
- `server/src/ai.rs` — the AI helper: edits articles as experiments (which pages may be touched, the hard rules of `validate`, a second model's check, the effect against the rest of the site, taking an edit back by itself). The models run outside the admin: `deploy/ai-runner.py` on a computer with Claude Code, Codex or Gemini asks `/api/ai/runner/next` for a prompt with its key and returns the answer. `gsc/report.rs` has `ai_candidates` and `ai_effect`. A model never calls a site: it writes text, `ai.rs` decides.
- `web/src/lib/actions.js` — a site's goal, funnel steps and their names: from the site (`stats` in its `/admin/api/sites` entry, `labels` and `funnel.steps` in its reports), a person's choice per site, and the defaults of a site that says nothing. Screens never hard-code `download` or step names: they ask this file.
- SEO for AI: `seo.rs` checks robots.txt for closed AI search robots, structured data types, FAQ markup, old dates; the «ИИ-ассистенты» section (`web/src/pages/seo/Ai.svelte`) shows visits from assistants and the robots the site servers count (`stats?parts=bots`).
- `web/src/pages/` — Overview, Traffic (visits; its funnel, paths, speed and marks in `pages/traffic/`), Retention (cohorts, `stats?parts=retention`), Articles, Article (editor), Seo (Google's tabs; the parts in `pages/seo/`), SeoPart (AI assistants, the helper and the audit, each a section of its own), Settings; `web/src/lib/` — api, router, state, formatting, periods, passkeys, seo words.
- `web/src/lib/sections.js` — a site's sections in the menu's order: the menu, the addresses (`/<section>/<server>/<site>`), the crumbs, the project switcher and the search take them from there. A new section is a line there and a branch in `App.svelte`; give a big part its own section rather than another tab.

The admin and the site server are separate programs with separate databases: the admin never stores visits or articles, it asks the site servers; a site server never calls the admin.

The admin lives under a path, `BASE_PATH` (`/webadmin` in Docker; empty in development), often on a site's own domain (`https://pdfmx.com/webadmin/`). In the page, addresses are the page's own (`/traffic/1/pdf`): links go through `to()` from `lib/router.svelte.js`, requests through `api()`, and what the browser remembers through `saved` (`lib/saved.js`, keys prefixed `webadmin:`), never `localStorage` directly — the site on the same domain has its own keys there. The server nests everything under the path (`under()` in `main.rs`); the session cookie is limited to it. Deployment: `install.sh` (see README).

Commands: `cd server && cargo test`, `cd web && npm run build`, `cd site-server && cargo test`. Never send a server's API key to the browser; every `/api/*` but `/api/auth/*` needs a session, and changes need the admin's own `Origin`.
