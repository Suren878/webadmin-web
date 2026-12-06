# Notes for AI agents

This repository is WebAdmin (https://github.com/Suren878/webadmin), the one admin for every site (pdfmx.com, tagwipe.com, doxel.app, …): a Rust server (`server/`, axum + SQLite) and a single-page interface (`web/`, Svelte 5 + Vite, no SvelteKit). The interface is in Russian.

- `server/src/auth.rs`, `passkey.rs` — sign-in with passkeys, sessions in memory, the keys in `admin.sqlite`.
- `server/src/servers.rs` — the site servers (address + their `ADMIN_API_KEY`) and calls to their `/admin/api/*`.
- `server/src/proxy.rs` — `/api/s/{server}/{path}` → the server's `/admin/api/{path}` with the key and `X-Admin-User`.
- `server/src/seo.rs` — the SEO walk (robots.txt, sitemap, links) and its checks; daily walks; titles, descriptions and H1 that changed between walks (`seo_changes`).
- `server/src/gsc/` — Google Search Console: `google.rs` (service account JWT, the API), `sync.rs` (daily loads into `search.sqlite`, URL Inspection), `report.rs` (reports and what to do), `countries.rs`. Tests against a stand-in Google: `flow_tests.rs`.
- `web/src/pages/` — Overview, Traffic (visits), Articles, Article (editor), Seo (tabs in `pages/seo/`), Settings; `web/src/lib/` — api, router, state, formatting, periods, passkeys, seo words.

The site servers live in other repositories (`../pdf/server`, `../office/server`): their API is documented in their `server/README.md`. Visits are counted there (`server/src/stats/`), not here.

Commands: `cd server && cargo test`, `cd web && npm run build`. Never send a server's API key to the browser; every `/api/*` but `/api/auth/*` needs a session, and changes need the admin's own `Origin`.
