# site-server

The site server of the WebAdmin platform: one binary that serves any number of sites and is the
same for all of them. What differs between sites is their build and their settings, never this code.

- it serves each site's static build (tool pages and other pages; ready-made `.br`/`.gz` files when they exist); the site is picked by the `Host` header;
- it keeps articles (guides, blog posts) in SQLite and renders them itself: it puts the text into the shell templates that the site build writes; it serves the article lists, the sitemaps and `/_api/articles`;
- it searches each site's pages and articles (`/_api/search`, below), in the reader's language;
- it counts its sites' visits itself, with no outside services and no cookies (below);
- it publishes scheduled articles by itself at their time and tells the IndexNow search engines about the articles it publishes, edits and takes down (below);
- it answers the admin (WebAdmin: `../server` and `../web` of this repository) through the `/admin/api/*` API with the `ADMIN_API_KEY` key: sites from `_site.json`, articles from the database (search, filters, editing by language, publishing, deleting), visits.

## Building and running

```sh
cargo build --release          # → target/release/site-server (~3 MB)
cargo test

# from a site's repository, where this repository is the `platform/` folder
SITES='pdfmx.com=sites/pdf/build,tagwipe.com=sites/tagwipe/build' \
platform/site-server/target/release/site-server
```

Or as a container: `docker build -t site-server platform/site-server` (the `Dockerfile` here), with
the sites' builds mounted and named in `SITES`, and `/data` kept on the host.

Locally every request arrives with `Host: localhost`/`127.0.0.1`, so the first site in `SITES` opens. The second one can be checked like this: `curl -H 'Host: tagwipe.com' http://127.0.0.1:8080/`.

The server shuts down cleanly on SIGTERM/Ctrl-C (the WAL is flushed into the database file). The server does not do TLS: put it behind Caddy/nginx that passes the original `Host` on (Caddy does so by default). The server does not compress article pages: turn on `encode zstd gzip` in Caddy.

## Environment variables

| Variable         | Default                     | Description |
|------------------|-----------------------------|-------------|
| `SITES`          | —                           | the sites, separated by commas, as `host=folder`: `pdfmx.com=/app/sites/pdf,tagwipe.com=/app/sites/tagwipe`. The host has no port, and its case does not matter |
| `STATIC_DIR`     | `build`                     | when `SITES` is not set: one folder, which answers for any host |
| `DB_PATH`        | `data/sites.sqlite`         | the SQLite file with the articles (the folder is created automatically), relative to where the server is started: a site's repository root, where the kit's Node scripts write to the same file |
| `CACHE_MB`       | `32`                        | how much memory to keep for rendered article pages, lists and sitemaps; an eighth of it goes to the answers of `/_api/*`, so they never push the pages out |
| `PORT`           | `8080`                      | the port |
| `HOST`           | `0.0.0.0`                   | the address (`127.0.0.1` when the server is behind a proxy) |
| `ADMIN_API_KEY`  | —                           | the key the shared admin uses to call `/admin/api/*` (at least 24 characters: `openssl rand -hex 32`). Without it there is no admin API: every `/admin*` answers 404 |
| `STATS_DB`       | `visits.sqlite` next to `DB_PATH` | the SQLite file with the visits |
| `STATS`          | —                           | `off` turns the counter off: `/api/e` silently saves nothing |
| `STATS_DAYS`     | `730`                       | how many days visits are kept (`0`: for ever) |
| `GEOIP`          | —                           | `off`: no countries. By default the server itself downloads the free DB-IP "IP to Country Lite" database (CC BY 4.0) to `dbip-country-lite.mmdb` next to `DB_PATH` at start and once a month, checks it and swaps it in on the fly (it needs outgoing internet access) |
| `GEOIP_DB`       | —                           | your own country database file in the MaxMind format (`.mmdb`, for example GeoLite2-Country) instead of DB-IP: the server rereads it when the file changes. Behind Cloudflare (as `CLIENT_IP` finds it) the country is taken from `CF-IPCountry`, even without a database |
| `CLIENT_IP`      | `auto`                      | where the counter takes a visitor's address from (for the limit per network, the visitor without a number and the country); these headers can be sent by anyone, so each is believed only from a hop that sets it (`src/stats/ip.rs`). `auto`: a connection from a public address is the visitor, and the headers are ignored; one from this host or a private network is a proxy (Caddy), and the visitor is the last `X-Forwarded-For` entry it added (past other proxies on that network); when that address is one of Cloudflare's (their published ranges are built in), `CF-Connecting-IP` and `CF-IPCountry` are used. `X-Real-IP` never is. `cloudflare`: Cloudflare's headers are believed from any connection (only when the server can be reached through Cloudflare alone); `proxy`: the last `X-Forwarded-For` entry, never Cloudflare's headers; `direct`: the connection's address only |
| `INDEXNOW`       | —                           | `off`: the server tells no search engine about its articles. Otherwise it does for every site whose `_site.json` has `indexNowKey` (it needs outgoing internet access) |
| `INDEXNOW_URL`   | `https://api.indexnow.org/indexnow` | where the IndexNow requests go (the shared endpoint passes them on to Bing, Yandex, Naver, Seznam and the others) |
| `WORKERS`        | `2`                         | the number of tokio worker threads |

## Admin

The admin is a separate app for all servers and sites (WebAdmin, in this repository): a server is connected there by its address and its `ADMIN_API_KEY`. The server answers it at `/admin/api/*` with the header `Authorization: Bearer <key>`; without the key the answer is 401, and without `ADMIN_API_KEY` on the server it is 404. The server accepts no cookies, so other sites cannot do anything "on behalf of" the administrator's browser, and the key never reaches the browser: the admin's server keeps it. The admin passes who saved a text in `X-Admin-User`, and that name is written to the edit history.

Drafts are not visible to anyone on the site. To look at an article before it is published, the admin opens a signed link `/admin/preview/{id}/{lang}?until=…&sig=…` on the article's own domain: the signature is an HMAC with the API key, and the link lives for an hour.

## Visits

The server serves the counter's script itself at `GET /api/e.js` (`src/stats/client.js`), so the two always agree; a page needs one tag, `<script defer src="/api/e.js"></script>` (the kit's `<Analytics />` puts it on every page), and a site that is not built with the kit can use the same tag. The script sends short beacons to `POST /api/e` on the page's own domain: a page view, an event (a tool opened, a file downloaded, the language changed, an outside link followed) and, when the page is left, how many seconds it was in view and how far it was scrolled. Nothing is stored on the device, and there are no cookies.

- **A visitor** is a random number that the page keeps in the browser's `localStorage` (`_v`, not a cookie; replaced with a new one after 13 months). The server stores only its hash with the site (the `users` table: first and last visit, number of visits) and uses it to tell new visitors from returning ones; a visit has a number (`visit_no`: 1 is the first). If storage is blocked in the browser, the visitor is the first 8 bytes of SHA-256 of the day's salt, the site, the IP without its last byte (IPv6: down to /64) and the `User-Agent`; the salt is random and changes every day (UTC), and only yesterday's and today's are kept. Neither the IP nor the `User-Agent` is stored — only the browser, the system, the device type (phone, tablet, computer) and the country (from the IP without its last byte, below).
- **Actions** are the site's own. A site names them in `stats` of its `site.config.js` (the build writes it into `_site.json`): `{ "goal": "save_initiated", "funnel": ["files_selected", "clean_started", "save_initiated"], "events": { "files_selected": { "en": "Files selected", "ru": "Выбрали файлы" }, "share": "Shared" } }`. `funnel` is the steps after "came", in order (at most 8); `events` is every other event the pages may send, with its name for people (a string, or one per language); ids are lower-case letters, digits and `_`. An event the site does not name is dropped. A site that names nothing has the common ones: `file`, `tool_run`, `download`. Every site may also send `language` and `outbound`. A page sends an action with `siteStats.event('download', 'compress')` (in the kit: `trackEvent`), or with an attribute and no script: `<button data-event="download" data-event-detail="compress">`.
- **A goal** is the event that counts as the result: the site's own (`stats.goal`, else the funnel's last step, else `download`); `goal=` in the report asks for another. The report says which it used (`goal`), lists the funnel's steps (`funnel.steps`, `funnel.seen`) and gives the events' names (`labels`). A visit stores its events (`actions`), so conversion can be seen for every source, entry page, language, country and device, and actions can be seen by the pages where they were made.
- **A visit** ends after 30 minutes of silence; a visit started before midnight continues after it. A bounce is a one-page visit shorter than 10 seconds with no actions.
- **Where visitors came from** — only the domain of `document.referrer` (the site's own domains are not counted) and the `utm_source/medium/campaign` tags of the visit's first page. Domains are sorted into sources and channels (search, social networks, AI assistants, email, links) when the report is built, so a new rule in `src/stats/sources.rs` corrects the past as well.
- **A page** is stored without the language prefix, and the language separately: this way the report shows a page as a whole and expands it by language. Addresses that do not exist on the site go under "not found".
- **Non-humans** are filtered out: robots by `User-Agent`, automated browsers (the page itself sends nothing when `navigator.webdriver` is set), "Chrome" without client hints over HTTPS, prefetching; no more than 120 beacons per minute from one network per site.
- Beacons are saved in batches every half second by a separate thread; the report reads visits and page views at the same time on different connections. 1 million page views over 30 days take less than a second.
- **Countries** come from the free DB-IP "IP to Country Lite" database (CC BY 4.0; the admin shows a credit with a link): the server downloads it itself at start and at the beginning of every month (`src/stats/geo.rs`), and a new database is checked and replaces the old one without a restart. Your own file: `GEOIP_DB`; to turn countries off: `GEOIP=off`.
- To keep your own visits out of the count, open the site once with `#no-stats` in the address (this also erases the visitor number; `#stats` turns counting back on).

## Scheduled publication and IndexNow

An article is `draft`, `scheduled` or `published`. `POST /admin/api/articles/{id}/status` with `{"status": "scheduled", "publish_at": "2026-12-20T10:00:00Z"}` (RFC 3339 with any offset, or Unix seconds; stored in UTC) schedules a draft; the server publishes it by itself at that second, with nobody calling it (`src/schedule.rs`): a task sleeps until the earliest scheduled article, and every public read first publishes what is already due, so the article's pages, the lists, the sitemap, `/_api/articles` and the search have it from its very second (the rendered pages are dropped then). Its first publication date is the scheduled time. A time up to 5 minutes in the past (a clock that is a little off) publishes it at once; earlier ones are refused.

A scheduled article goes out only with the texts it had when it was scheduled: a text, an address or a tool saved through the API before then takes it back to the drafts at once, and a text another program wrote (the Node scripts add a revision) is caught when it is due, so it stays a draft instead. To schedule exactly the version someone checked, send `revisions` (the number of saved texts the article had then, `revisions` of `GET /admin/api/articles/{id}`): 409 when it has changed. `from` makes any status change conditional on the status now: `{"status": "draft", "from": "scheduled"}` takes a schedule back and never takes down an article that is already out (409). The admin's publication queue uses both.

IndexNow: with `indexNowKey` in `_site.json` (the kit writes it from the site's `site.config.js`; the build also serves `/<key>.txt`), the server sends the addresses that changed to IndexNow (`src/indexnow.rs`): an article published (by hand or at its time) or taken down — its address in every language it has a text in and the first page of its type's list in those languages; a text edited — that language's address (and the list, for a new language); a new address or tool — the old addresses and the new ones; an article deleted — its old addresses. It is in the background and never holds up a save: the addresses wait in a set, each once, a request goes out about 5 seconds after the first one with at most 10,000 of them, and at most one request every 30 seconds. A refusal (400, 403, 422) drops its addresses; no answer, 429 or 5xx keeps them and tries again later, waiting twice as long each time, up to an hour. Up to 100,000 addresses wait per site; the sitemap has the rest. The kit's `site-indexnow` script still sends every address of the sitemap after a deploy.

The database is the only place where the articles live (the `data/` folder is not in git): make backups, for example `sqlite3 data/sites.sqlite ".backup sites-backup.sqlite"`.

## Which site answers

1. The request's `Host`, without the port and without `www.`, matches a host from `SITES`: that site.
2. Otherwise, if `X-Forwarded-Host` matches (for proxies that replace `Host`): that site. It never overrides a `Host` that has already named a site.
3. Otherwise, the first site in the list (this is how local development on `127.0.0.1` works).

## What the site build writes

- `<folder>/_site.json` — the manifest: `id`, `name`, `origin`, `defaultLang`, `indexNowKey` (the site's IndexNow key, 8–128 letters, digits and dashes; without it the server sends nothing to IndexNow), `languages` (the live languages in order: `code`, `name`, `hreflang`, `dir`), `articles` (`"<type>": {route: "/guides/{slug}/", index: "/guides/", perPage: 20}`; optionally `title`/`description`, which are "language → text" maps for the list pages), `tools` (`"<id>": {route, langs}`), `stats` (the site's actions, see Visits), `pages` (static pages for the admin), `immutable` (folders of the build whose files never change under one address, see Headers), `author` and `reviewer` (the person who writes the articles and the one who checks them: a name, or `{name, url, description, image, sameAs}`, `description` one text or a "language → text" map), `autoLinks` (the most links an article gets from the other articles' search phrases, see Links from search phrases: a number up to 10, `true` for 3; absent, or anything else, none).
- `<folder>/_search.json` — the texts of the build's own pages (not the articles) for the search: `{"pages": [{lang, href, type, tool, title, h1, description, lead, keywords, headings, text, faq: [{q, a}]}]}`, every live language (the kit's `searchIndex()` writes it).
- `<folder>{prefix}/_shell/article/index.html` and `…/_shell/list/index.html` for every language (the prefix is empty for the default language, `/ru` and the like for the others) — complete pages with markers:
  - `@@name@@` — the value, HTML-escaped; `<!--@@name@@-->` — the value as is (HTML);
  - `<!--@@if:name-->…<!--@@end:name-->` — kept when the value is not empty (and not `false`/`0`);
  - `<!--@@each:list-->…<!--@@end:list-->` — repeated, with `@@list.field@@` inside;
  - `<!--@@cut:name-->…<!--@@end:name-->` — a snippet whose fate the server decides (see `tool-slot` below); the other snippets are removed. In the list shell, the snippets `title-<type>`/`description-<type>` set the list's title and description for the breadcrumbs and the variables;
  - blocks nest, and a name may be reused (`if:faq` around `each:faq`): `end:x` closes the innermost block.

Article variables: `head` (title, description, robots, canonical, hreflang, og/twitter with the picture, JSON-LD BlogPosting + BreadcrumbList + FAQPage), `h1`, `lead`, `title`, `description`, `date`, `updated`, `minutes`, `body`, `toc` (id, text — when there are more than two `##` headings), `faq` (q, a), `tool`, `type`, `lang`, `related` (href, title, description), `langs` (code, name, hreflang, href, current), `draft`, `list`; `related` also has `tool`.
List variables: `head`, `title`, `description`, `type`, `lang`, `items` (href, title, description, date, minutes, lang, tool), `fallback`, `prev`, `next`, `page`, `pages`, `langs`.

A `<!--@@…-->` marker that is not in this list is simply removed from the page.

Links from search phrases (`src/autolink.rs`), for a site with `autoLinks` in `_site.json`: when an article's page is drawn, the search phrases (`keywords`) of the site's other published articles in that language that its text has become links to them, so that a new article gets links from the older ones without anyone editing them, and they change by themselves when an article's phrases do. The text itself is not changed (the admin's editor and the SEO checks see it as written). So that it reads as a writer's links: at most `autoLinks` per page, one per article, where its phrase first comes, never to the page itself or to an article the text already links to; only in the body's paragraphs, lists and callouts (not in headings, links, tables, code or the FAQ); whole words only, any case, `ё` as `е`, any spaces; a phrase of one word (in languages with spaces) or of fewer than three characters (in Chinese, Japanese, Thai and the like, where `PDF 圧縮` also matches `PDF圧縮`) links nowhere, nor does one that two articles share or that the page itself has among its own phrases. Longer phrases win: `compress pdf online` before `compress pdf`.

The tool's place: if the article's text has a `{{tool}}` paragraph, the `tool-slot` snippet is moved there; otherwise it stays where it is in the shell. For an article without a tool the snippet is removed, and so is any `{{tool}}` in the text.

An article's `<title>` is "title | site name" when that fits in 60 characters (what search results show; the kit's `withBrand` and the SEO checks use the same), otherwise just the title. A published article gets `robots: index, follow, max-image-preview:large, max-snippet:-1, max-video-preview:-1`, a draft `noindex, nofollow`.

Images in an article's text get `width` and `height` read from their file in the build (PNG, GIF, JPEG, WebP, AVIF, SVG; `src/imagesize.rs`), `decoding="async"`, and `loading="lazy"` after the first one; an image alone in its paragraph becomes a `<figure>`, its Markdown title the `<figcaption>` (`![What it shows](/images/x.webp "Caption")`). The picture shared links show (`og:image`, `twitter:image`, with their alt text and size) is the article's first image on the site, else the site's `ogImage` from `_site.json` (`{lang}` replaced); the BlogPosting has every such image (`image`), the word count, the text's `keywords` and the publisher's `logo` (`logo` in `_site.json`). The author is the site's `author` as a `Person` (their page, who they are in the page's language, else the site's, their photo, `sameAs`), else the site; the site's `reviewer` is `reviewedBy` of the page. A person without a name, or of another shape, is left out and the site stays the author.

For lists, the shell sets their `<title>` and description, and `head` adds only canonical, hreflang (the first page of a list that has articles of its own), `og:url`, the site's picture and `noindex, follow` for a fallback list.

Rendered pages are cached in memory; the cache is cleared on any write from the admin, and every 2 seconds the server checks whether someone else (the Node scripts) has written to the database and whether `_site.json` and the shells have changed. A page whose render began before a clear is not kept after it. The build's own files are served without waiting for the database (only a missing one is looked up among the removed addresses).

## Addresses

| Method and path | What it does |
|-----------------|--------------|
| `{prefix}{route}` | a published article. Without the trailing `/`: 301 |
| `…/index.html` | 301 to the folder (`/guides/index.html` → `/guides/`) on any site |
| `{prefix}{index}`, `{prefix}{index}page/{n}/` | the list of articles of a type, newest first. If the language has no articles: the default language's articles, `noindex`. `page/1/` → 301 to the list |
| a deleted or renamed article address | 301 to the redirect, or 410 (the body is the 404 page, below), with or without the trailing `/`. A chain (an old address → an address that has been removed too → …) resolves straight to the final address |
| any other missing address | 404 with the site's `{prefix}/_shell/404/index.html` in the language of the address (its first segment, when it is one of the site's language prefixes), else the default language's, else the build's `404.html` |
| `/sitemap.xml` | the index: `/sitemap-pages.xml` (a static file of the build) + `/sitemap-articles-{n}.xml` (up to 50,000 addresses and ~40 MB per file, with hreflang, `lastmod` = when the text was edited, and up to three of the text's own images per address). The first file also has the list pages in every language that has published articles |
| `GET /_api/articles?type=&tool=&lang=&limit=` | the latest published articles: `[{href, title, description, date, type, tool, lang}]`; `tool`: only the articles about that tool; `limit` 1–50 (6 by default) |
| `GET /_api/search?q=&lang=&limit=` | the site's search (the kit's header uses it): its pages from `_search.json` and its published articles, in `lang` only, best first: `[{href, title, description, type, tool?, snippet?}]`; `snippet` is a piece of the text around the words when they are not in the title or description; `limit` 1–20 (8 by default). See `src/search.rs` for how texts are found and ranked |
| `/_site.json`, `/_search.json`, `…/_shell/*` | always 404 on all hosts, in any spelling (`/%5Fshell/`, `//_site.json`, `.br` copies, any letter case) |
| `GET /healthz` | `ok` |
| `POST /api/e` | a counter beacon from a site's page; always 204 (400 if it is not a counter beacon) |
| `GET /api/e.js` | the counter's script for the pages (empty with `STATS=off`) |
| `GET /admin/api/sites` | the sites' manifests and the article counts by type, status and language |
| `GET /admin/api/articles?site=&type=&status=&lacking=&q=&page=&per=` | the articles, page by page (`per` up to 200), the newest first, each with the `title` and `keywords` of its default language's text and its address in each language. `status`: `draft`, `scheduled` or `published`. `lacking=de`: the German text is missing or stale; `lacking=*`: the same in any language |
| `GET /admin/api/articles/{id}` | an article with all its texts and the states of its languages; a scheduled one has `publish_at` |
| `POST /admin/api/articles` | a new draft: `{site, type, slug, tool, text: {title, description, h1, lead, body, faq: [{q, a}], keywords}}`; `keywords`: the search phrases, comma-separated, the first the main one (left out: kept as they are) |
| `POST /admin/api/articles/{id}` | `{slug, tool}`; a change of address always leaves a 301 from the old addresses in every language |
| `POST /admin/api/articles/{id}/status` | `{status: "published" \| "draft" \| "scheduled", publish_at?, revisions?, from?}`: `scheduled` needs `publish_at` (RFC 3339 or Unix seconds) and refuses an article that is already out (409); `revisions` and `from` make the change conditional (409 otherwise). See Scheduled publication |
| `POST /admin/api/articles/{id}/texts/{lang}` | `{text, current, keepTranslations}`; saving the original raises `version`, a translation stores `source_version` (`current: true` means "made from the current version"); `keepTranslations: true` on the original leaves the translations that were current as they were (an edit that may be taken back: the admin's AI experiments). A scheduled article goes back to the drafts |
| `DELETE /admin/api/articles/{id}` | deletes the article, its texts and its history. The old addresses keep working: by default each language answers 301 to the page of the article's tool in that language (in the default language if it does not exist there), and without a tool to that language's list of articles. `{redirect: "/x/"}`: 301 to `/x/` with each language's prefix; `{gone: true}`: 410. A draft that was never published leaves no addresses |
| `GET /admin/api/stats?site=&from=&to=&tz=&step=&…&limit=&parts=` | the site's visit report for a period (unix seconds; `tz` is minutes east of UTC, `step` is `hour`/`day`/`month`): the totals and the previous period, the chart, pages with their languages, entry and exit pages, "not found", languages, sources, channels, campaigns, countries, devices, browsers, systems, events, who is on the site now. Filters: `page`, `lang`, `source`, `channel`, `country`, `device`, `browser`, `os`, `campaign`, `event` (`name` or `name:detail`), `visitor` (`new` or `returning`). `goal`: which event counts as the goal (`download`). `parts=totals,series`: only the totals and the chart. Asked for by name only: `parts=bots` (the robots that read the site) and `parts=retention` (whether people come back: cohorts by the day, week or month of their first visit in the period — `cohort=day|week|month`, by default from the period's length — followed until now, and the period's people by their visits and target actions; `src/stats/retention.rs`) |
| `GET /admin/preview/{id}/{lang}?until=&sig=` | the article as it is on the site, drafts too — through the signed link from the article's `previews` |

All of `/admin/api/*` works only with the API key (`Authorization: Bearer`). Every save of a text writes a row to `revisions` with the name from `X-Admin-User`.

## Database

The schema is `schema.sql` (the server applies it at start, and the Node scripts read the same file). An article's `status` is `draft`, `scheduled` (with `publish_at`, and `publish_rev`: its newest revision when it was scheduled) or `published`; at start the server rebuilds an older `articles` table, whose status check had no `scheduled`. An article's languages: `published` — the text exists and was made from the current version of the original; `stale` — the text exists, but the original has changed since; `missing` — there is no text. Stale translations are shown on the site. Connections must turn on `PRAGMA foreign_keys=ON`: the texts and the history are deleted together with the article by cascade.

## Headers

`/_app/immutable/*` and the folders a site lists in `immutable` of its `_site.json` (`["/ocr/"]`: each starts with `/`, is more than `/` and has no `..`; files whose new version gets a new path) get `Cache-Control: public, max-age=31536000, immutable`, HTML and directories get `no-cache` (in those folders too), the other static files `public, max-age=3600`, the sitemaps `public, max-age=3600`, `/_api/articles` `public, max-age=300`, the admin `no-store`.

On every response of every site: `X-Content-Type-Options: nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, `Permissions-Policy: camera=(), microphone=(), geolocation=()`, `Cross-Origin-Opener-Policy: same-origin` and `Content-Security-Policy: frame-ancestors 'none'`. The sites set the rest of the CSP themselves through `<meta>` (`frame-ancestors` does not work in `<meta>`, which is why it is here); the browser applies both policies.
