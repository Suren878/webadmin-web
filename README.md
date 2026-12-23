# WebAdmin

One admin for many sites. Repository: https://github.com/Suren878/webadmin-web

WebAdmin manages multiple sites and servers from one dashboard. Each site keeps its own content and configuration in a separate repository.

| Folder | What it is |
|--------|------------|
| `server/`, `web/` | **the admin**: a Rust server and a page built with Svelte 5 and Vite |
| `site-server/` | **the site server**: one binary for any number of sites — serves their builds by domain, keeps and renders their articles, counts their visits, answers the admin ([its README](site-server/README.md)) |
| `kit/` | **the kit** (`@sites/kit`) for building a site with SvelteKit: one look for every site (header, footer, articles, styles), languages, content, SEO, the translation and article scripts, the counter's door |

A site says what it is in one file, `site.config.js` (name, address, languages, page types, the actions it counts); nothing about a site is written in the code here. See [Building a site on the platform](#building-a-site-on-the-platform).

The interface is in Russian. Where this document tells you what to click, the label is given as it is on the screen, with its meaning in parentheses.

- **Overview** — a compact table of all projects: who is on the site now, visitors and goal completions over the last 24 hours and 30 days with the change from the period before, conversion, a chart; a row opens the project.
- **Visits** — visitors, visits, page views, bounces and time on site (with the change from the previous period), a chart by hour, day or month. Popular pages open into languages: how many people read a page in English, Russian and so on. Entry and exit pages, addresses that do not exist ("not found"), sources and channels (search, social, AI assistants, email, links), utm campaigns, languages, countries, devices, browsers, systems, actions (which tools were opened, what was downloaded). Goals (by default "downloaded a file"; the goal can be chosen) belong to visits: conversion is shown by source, entry page, language, country and device. New and returning visitors are told apart by a random number the browser keeps (not a cookie). Any row is a filter for the whole page. The site servers count all of this themselves, without cookies and without storing IP addresses.
  - **Funnel** — how many visits chose a file, ran the tool and downloaded the result; by entry page, language, source and device, with a mark on the step where a row loses more people than the site as a whole.
  - **Paths** — where people go after the entry page (and how many leave at once), and the most frequent moves between pages.
  - **Speed** — Core Web Vitals on the visitors' own devices (LCP, INP, CLS, FCP, TTFB), phones and computers apart, by page; rated the way Google rates them (the 75th percentile).
  - **Marks on the chart** — articles published, translated and edited, a tool block changed, title/description/H1 changed, and notes of your own ("started the ads").
- **Retention** — the people whose first visit was in the period, grouped by its day, week or month (a cohort) and followed until now: how many came back each day, week or month after, how many did the target action then, and of those who did it at once, how many did it again; the average of each column over the cohorts that have it complete. For the period: the share of people who came back, who reached the goal, target actions per person and the share who did it in more than one visit, people by their number of visits and of target actions. A cohort can be narrowed to the people who first came from one channel. A person is the random number their browser keeps; visits whose browser keeps none are left out (and counted).
- **Articles** — search, type, status, "no translation into language X"; an editor with a tab per language (current / stale / missing), length counters for title and description, Markdown with a preview, FAQ, the article's address and tool, publishing, a preview of a draft on the site itself (a signed link) and removal with a choice of where the old addresses lead. ⌘S saves.
- **Google search** (SEO) — Google's own data (Search Console) and a list of things to do about it:
  - **What to improve** — searches "almost at the top" (positions 4–20) with an estimate of the clicks gained by reaching the top three, and whether the words of the search are in the title; pages that are shown but not opened (CTR below what is usual for their position, by the site's own CTR curve), with the current snippet and the main searches; from the site's own funnel, pages that convert well but are rarely opened in the results (the first candidates for a new snippet), and pages search brings people to where few go on to choose a file (the text and the tool block); pages that lost clicks, with the reason (positions fell, fewer impressions, fewer clicks per impression) and the searches that dropped; language versions (countries shown pages in another language, missing translations, searches in Cyrillic or CJK that land on pages in another language); two pages for one search in one country; ideas for pages and articles (questions, searches far from the top, specific searches that land on the home page, new searches).
  - **Queries** and **Pages** — clicks, impressions, CTR and position against the previous period, by language, country and device; next to them, visits from search and goal completions from the site's own counter. A page opens its own report: a chart, searches, countries, what Google thinks of it, its snippet, its edits.
  - **Indexing** — for each language: how many pages are in Google's index, why the others are not and what to do (Google is asked about every page once a week, URL Inspection), where Google chose another canonical page, sitemaps.
  - **Edits** — the admin walks each site every day and notices a changed title, description or H1; a week later it shows what the change did: clicks, impressions, CTR and position for two weeks before and after.
- **AI assistants** — visits the AI assistants send (ChatGPT, Claude, Perplexity, Gemini…), where they land and whether they reach the goal; the robots that read the site: search engines, the AI services' indexes, fetches made at the moment a person asked an assistant, and training crawlers.
- **Helper** — the edits of the [AI helper](#ai-helper) and its links to new articles: what each one changed and why, what followed, whether it stayed or was taken back.
- **Audit** — the site walked the way a search engine walks it (robots.txt, the sitemap, every link): pages and links with errors, redirects in the sitemap, empty, long and duplicate titles and descriptions, H1, canonical, hreflang without a link back, untranslated pages, noindex in the sitemap, JSON-LD errors, images without alt, no og:image, broken outside links; for AI search: robots.txt closed to the assistants' robots, pages without structured data, questions without FAQ markup, old dates. A problem found on almost every page is marked "in the template"; what changed since the last check is shown.
- **Settings**, by tabs — site servers (address and API key), Google Search Console, people and roles, the AI helper, [updates from git](#updates-from-git), your own sign-in keys (a manager sees only their keys).

## How it works

```
browser ──(session cookie)──▶ admin (this repository) ──(Bearer ADMIN_API_KEY)──▶ site server /admin/api/*
                                   │                                                  │
                                   ├── admin.sqlite: people, sign-in keys, servers, SEO  └── sites.sqlite, visits.sqlite
                                   └── search.sqlite: Search Console data ◀──(service account, read-only)── Google
```

- Sign-in is by passkey (Face ID, Touch ID, a phone nearby), with no passwords. A session lasts 30 days and outlives a restart of the admin (an update signs nobody out): it is kept in `admin.sqlite`, only the SHA-256 of its cookie. The first admin makes a key through a one-time link that the admin server writes to its log at start while there are no keys (`install.sh` prints the same link).
- **People.** An admin invites people: a name and a role → a one-time link (`/webadmin/#invite=…`, valid for 7 days) that is sent to the person, who opens it and makes a key. An **admin** can do everything; a **manager** works with the sites — articles and translations, visits, SEO — but does not see the servers, Google or the people (the server answers 403). A role changes at once, in open sessions too. If someone loses a phone, an admin gives a new link, which adds a key to the ones they have. There is always an admin left who can sign in. The link has no PIN: it carries 192 bits of randomness, works once, expires, can be cancelled, and the part after `#` is never sent to servers (messenger previews do not see it). The session is a cookie for 30 days: `__Secure-admin` for the admin's path only (`/webadmin`), so a site on the same domain does not get it; an admin at the root of a domain uses `__Host-admin`.
- The admin lives on a domain of its own (`https://admin.example.com/`, the default deployment mode) or under a path of a site's domain (`BASE_PATH=/webadmin`: `https://tools.example.com/webadmin/`). A domain of its own is safer: under a site's path the admin shares the site's origin, so a script on the site's pages could act in the admin for whoever is signed in there; the admin then says so in the bell. It keeps its settings in the browser under the prefix `webadmin:`, so they do not mix with the site's.
- **Weighty actions ask for the passkey again** when it was not used in the last 10 minutes (at sign-in or by confirming): updating the admin or a site and going back, the repository of the updates, the site servers, the people and their invitations, a new key for oneself and removing a key, the Google account, the AI helper's settings and its runner's key. The server answers 403 `{"confirm": true}`; the page shows a dialog, the person touches their key, and the action is sent again. A confirmation counts for its own session only. Someone who got hold of a signed-in page (another script on the same domain, a browser left open) cannot do these without the person's key.
- Site servers are connected by their address and their `ADMIN_API_KEY`. The keys are kept only in `admin.sqlite` (a file only its owner can read) and never reach the browser: the page calls `/api/s/{server}/…`, and the admin server adds the key and the name of the person editing (which goes into the articles' edit history).
- Changes are accepted only from the admin's own page (`Origin`); a strict CSP; `noindex`.
- **Search Console** is read with a Google service account (its JSON key is pasted in the settings and kept in `admin.sqlite`). You add the account (the "Restricted" permission is enough) to each Search Console property; a site finds the property of its domain by itself. Every 6 hours the admin loads the new days (the last three again: Google still changes them); the first time, all the history Google keeps (16 months), which the admin then keeps without limit. It asks Google about the indexing of every page once a week (up to 2000 pages a day per property). Once a day the admin walks every site itself (the audit), which is how it sees that pages changed.

## Development

```bash
cd server && cargo run                     # http://127.0.0.1:8090; the link for the first key is in the log
cd web && npm install && npm run dev       # http://localhost:5175; /api goes to :8090
```

Passkeys work on `localhost` (not on `127.0.0.1`). For a site server to try it with: in a site's repository, run `ADMIN_API_KEY=$(openssl rand -hex 32) SITES=demo.localhost=../../sites/demo/build cargo run` in `platform/site-server/`, then in the admin open the settings, «Серверы сайтов» (Site servers) → «Подключить» (Connect), and give `http://localhost:8080` and the same key.

Tests: `cd server && cargo test` (signing in with a passkey, confirming weighty actions with it, invitations and roles, servers and the proxy against a stand-in site server, the SEO walk over planted problems, Search Console from the key's signature to the to-do list against a stand-in Google, the AI helper from an edit to taking it back and its links to new articles, the requests to the updater; `src/gsc/test-key.pem` is a key for the tests only). The updater: `bash deploy/updater-test.sh` (real git repositories, Docker played by a stand-in). GitHub runs all of these, the kit's tests and the image's build on every pull request and on `main` (`.github/workflows/checks.yml`).

## Environment variables

| Variable     | Default                     | What it is |
|--------------|-----------------------------|------------|
| `ADMIN_HOST` | —                           | the admin's domain (`admin.example.com`): passkeys work only on it over https (and on localhost) |
| `BASE_PATH`  | empty                        | the admin's path on the domain (`/webadmin`); the root of the domain leads there. `npm run build` makes a page that takes it when the server starts (one build, one image, any path); `BASE_PATH=/webadmin npm run build` makes one for that path only |
| `PORT`       | `8090`                      | the port |
| `HOST`       | `127.0.0.1`                 | the address (`0.0.0.0` in Docker) |
| `DB_PATH`    | `server/data/admin.sqlite`  | the admin's database |
| `SEARCH_DB`  | `search.sqlite` next to `DB_PATH` | Search Console data |
| `WEB_DIR`    | `web/dist`                  | the built page |
| `UPDATE_DIR` | `update` next to `DB_PATH`  | where the admin and the updater leave each other files ([updates from git](#updates-from-git)) |
| `WEBADMIN_COMMIT` | empty                  | the commit the admin was built from, shown in the settings (`install.sh` and the updater set it) |
| `WEBADMIN_VERSION` | empty                | the release it is, `git describe` of that commit (`v1.2.3`, or `v1.2.3-4-gabcdef0` after it), shown in the settings (`install.sh` and the updater set it) |
| `BACKUP_DIR` | `backups` next to `DB_PATH` | where the copies of the databases go ([backups](#backups)) |
| `BACKUP_KEEP` | `2`                        | how many daily copies of each database are kept: 0, 1 or 2; a choice made in the settings (Копии) comes before it |

The updater's own (in `.env`): `UPDATER_REPO`, the only repository updates come from; `UPDATER_IMAGE`, where the releases' images are (by default `ghcr.io/<owner>/<repository>` of a repository on GitHub; `off`: always build on the server); `UPDATER=off`, no updater.

## Deployment

On the same server as the sites, or on any other. Passkeys work on one domain only and only over https, so the admin needs a domain: its own (`https://admin.example.com/`, with an A record pointing at the server; the default and the safer way) or a path of a site's (`https://tools.example.com/webadmin/`).

```bash
git clone https://github.com/Suren878/webadmin-web.git /opt/webadmin
/opt/webadmin/install.sh admin.example.com
```

The script looks at what answers https on the server, writes `.env`, builds and starts the container, and prints a one-time link:

```
Done. Open the link and make your sign-in key (Face ID, Touch ID or a phone):

  https://admin.example.com/#setup=…
```

Open it, give your name and make a key; from then on you sign in at `https://admin.example.com/` with that key. The link works once and until the server restarts. A second phone of your own: the profile → «Мои ключи входа» (My sign-in keys) → «Добавить ключ» (Add a key). Colleagues: the gear → «Все настройки» (All settings) → «Участники» (People) → «Пригласить» (Invite).

How the admin reaches the internet is chosen by the script:

| What the server has | What `install.sh` does |
|---------------------|------------------------|
| A site's Caddy in Docker | Joins the admin to Caddy's network (`deploy/behind-site.yml`) and prints the routing rules to add to the site's Caddyfile. See `deploy/site-caddy.txt` for an example. |
| Caddy or nginx without Docker | opens a port on this machine only, `127.0.0.1:8090` (`deploy/on-host.yml`), and prints a block for the Caddyfile |
| nothing | starts its own Caddy (`deploy/Caddyfile`) with a certificate for the domain; the root of the domain leads to `/webadmin/` |

Under a path of a site's domain: `BASE_PATH=/webadmin ./install.sh tools.example.com` (the script warns that the admin then shares the site's origin, and refuses the root of a site's domain). An installation made before keeps its path when the script runs again. Without Docker: `deploy/webadmin.service`.

To update: the button «Обновить до vX.Y.Z» at the top of the admin when a new release is out, or the settings, «Обновления» ([updates from git](#updates-from-git)); by hand: `cd /opt/webadmin && git fetch --tags && git checkout vX.Y.Z && ./install.sh`. Run the installer without arguments or a `BASE_PATH` override to reuse the existing `.env` and proxy configuration. The data (`admin.sqlite`, `search.sqlite`) stays in the volume `webadmin_webadmin_data`, with its copies ([backups](#backups)).

### Backups

Each database knows the version of its tables (the table `db_version`: the version, the oldest version of the program that can still read them, and which program wrote them). Before a program changes the tables (a new version), it makes a copy of the database as it was, `backups/<name>-schema<N>-<time>.sqlite` (the last 2 are kept); the admin does not start when it cannot make one, so the updater goes back to the version before. A program older than the tables (going back to the version before) does not touch them: it puts back the newest copy it can read and moves the newer file aside as `<file>.newer-<time>`, so going back to the version again finds it there. Besides that, once a day each database is copied to `backups/<name>-YYYY-MM-DD.sqlite` (the last 2 are kept, or 1, or none: Настройки → Копии, for the admin and for each site server; or `BACKUP_KEEP`). The copies are made with `VACUUM INTO`, consistent while the program works; the folder is the owner's only. To put one back: stop the program, replace the database file with the copy (and remove its `-wal` and `-shm`), start it. They live on the same disk: copy `backups/` elsewhere from time to time too.

Use a dedicated HTTPS subdomain if the admin shares an origin with a public site. Treat a domain change as a separate deployment:

1. While the current domain works, sign in as an admin. In **Участники**, generate a new invitation for your own account. Save the invitation privately, along with a copy of `.env` and the proxy configuration.
2. Set up HTTPS and the proxy route for the new host. Keep the existing Compose project, data volume and base path. Set `ADMIN_HOST` in the existing `.env` and run `./install.sh`.
3. Use the new host in the invitation URL and keep its path and `#invite=` fragment. Create a passkey on the new host, then verify you can sign in there in a fresh browser session. Keep the old DNS record and proxy configuration available for rollback until that check passes.
4. If the check fails, restore the previous `.env` and proxy configuration, then run `./install.sh` again. The old passkey works on its original host. Each person needs a passkey for the new host.

If every admin has lost their keys (a manager, or an admin while another admin still has a key, only needs a new link from the people list):

```bash
cd /opt/webadmin
docker compose exec webadmin /app/webadmin reset-keys && docker compose restart webadmin && ./install.sh
```

The admin forgets all people and their keys, and the script prints the link for the first admin again.

### Updates from git

The admin follows the repository it was cloned from (the folder's `origin`, when it is an https address) by its releases, with nobody setting it up: once a day the updater looks for a newer release, and when there is one, admins see the button «Обновить до vX.Y.Z» (Update to vX.Y.Z) at the top of every page and in the bell. The settings, «Обновления», show the version running, the release's notes and the commits it brings. It only checks by itself: updating is always an admin's click.

In the same place an admin can give another repository (a fork; https, public) and choose what counts as a new version: **releases** (tags `vMAJOR.MINOR.PATCH`, the highest by its numbers; pre-releases such as `v1.3.0-rc.1` are not offered) or **a branch** (every new commit, for those who develop the admin; a source saved before there were releases keeps following its branch). «Отключить» turns the checks off for good: the folder's repository is not taken again until someone gives a source.

The repository is fixed on the server: `install.sh` writes the folder's own origin to `.env` as `UPDATER_REPO`, and the updater takes nothing from anywhere else — another address is refused, and an update goes only to a commit of that repository, fetched from it again. The page can choose releases or a branch, not another repository. A fork: `UPDATER_REPO=https://github.com/you/fork ./install.sh` (or edit `.env` and run `./install.sh`).

On managed installations the operator can supply `managedRepo` in the updater’s `state.json` with the HTTPS `url` and `branch` for WebAdmin. The settings then offer to enable, restore or disable checks for that source. The API rejects other repositories before changing the saved configuration. The updater must independently enforce the allowed source. Site deployments are separate.

The work is done by the updater (`deploy/updater.sh`), a small container next to the admin (the service `updater`, which `install.sh` starts). The admin only leaves it requests in its data volume (`/data/update`). An update:

1. fetches the branch and moves the admin's folder on the server (`/opt/webadmin`) to the commit the page showed — not when the folder has changes of its own (`git status`): the page says so and nothing changes;
2. restarts the admin's container from the new version: a release takes its image from GitHub's registry (`ghcr.io/<owner>/<repository>:vX.Y.Z`, which `.github/workflows/release.yml` builds when the tag is pushed), checked to be of that very commit, in seconds; anything else (a branch, a fork without images, a server that cannot reach the registry, `UPDATER_IMAGE=off`) is built on the server (`docker compose up -d --build webadmin`), a few minutes. Nobody is signed out;
3. waits for the new admin to answer `/healthz` (which says `ok` only when its databases answer); when the build fails or the new version does not start, the folder goes back to the commit it had and the admin is rebuilt from it, and the updater waits for that one to answer too (when it does not either, the page says so: the admin may be down, look at `docker compose logs updater`). «Вернуть прежнюю версию» (Back to the previous version) undoes the last update the same way; the databases' own copies keep their tables safe both ways ([backups](#backups)).

A version that changes the installation's own files (`docker-compose.yml`, `install.sh`, `deploy/…`) is marked on the page: after updating, run `./install.sh` on the server. The first time, the updater itself comes with `git pull && ./install.sh`.

The updater drives Docker through its socket, which is as much as root on the server can do, and it runs whatever the repository holds: only a repository you trust belongs in `UPDATER_REPO`. Updating and going back ask for the admin's passkey again. `UPDATER=off ./install.sh` takes the updater away (it stays off: `.env` keeps `UPDATER=off`); the settings then only show the version.

### Releases

A release is an annotated tag `vMAJOR.MINOR.PATCH` on a commit of `main`; its message is the notes the admins see. Pushing it builds the release's image (`.github/workflows/release.yml`); make the package public once (GitHub → Packages → the package → Package settings → Change visibility), or servers build it themselves. `deploy/release.sh 1.3.0` makes one (the notes: the commits since the last release, to edit; `-m "…"` gives them) and refuses a version that is not after the last one; then `git push origin v1.3.0` publishes it. A tag made on GitHub's Releases page works too, but the admin shows the tag's message, not the text written on that page.

## Site releases from Git

Admins open **Settings → Сайты из Git** at `/settings#site-git`. Each connected site has its own check, change list, confirmation, history and optional rollback. The **WebAdmin** tab manages the admin application separately. A check never installs a release.

Once a day the admin asks each connected site for a check by itself (the request's `by` is `WebAdmin, проверка раз в день`): not for a site whose `checked` is less than a day old, one with a request waiting or a job running, or one whose updater does not answer. A new version of a site, like one of the admin, then shows in the bell (Уведомления) for admins, and so does a failed install, rollback or check; the bell leads to the site's settings, where it is installed.

The operator registers each site on its host. The site updater owns the repository, branch, read credentials, build rules, backups and health checks. Keep those outside the admin container and outside this repository. An installation without an operator shows an empty list. Use the following file protocol under `UPDATE_DIR/sites/` to connect one.

* For server ID `9` and manifest ID `demo`, atomically publish UTF-8 JSON in `9-demo.status` (up to 128 KiB). Include `server` (number), `site`, `serverUrl` (exact registered server URL), `origin`, `repo` (HTTPS), `branch` and `current` (40-digit Git hash). Update `9-demo.alive` more frequently than every 30 seconds.
* Report `checked` (Unix seconds), `latest`, `behind`, `fileCount`, `commits` (commit and subject), `files` (status and path), `ready`, optional `reason`, `error` and `previous`. Report a `job` with id, action, phase (running, done or failed) and detail. Each history entry also carries commit, finished time and by. Only publish information safe for an administrator to read.
* The admin API lists registered sites with `GET /api/site-updates`. A signed-in admin posts `action` (check, apply or rollback), `current` and the selected `commit` (omit on check) to `/api/site-updates/9/demo`. The server creates `9-demo.request` without replacing an existing request. The JSON includes id, server, site, action, current, commit (null on check), at and by.
* Treat the shared directory as untrusted. Read bounded regular files without following links. Validate the site, timestamp, unique request ID and action. Under a per-site lock compare the approved hashes against the actual installation and the freshly fetched branch or saved rollback target. Never execute commands from a request. Stage and verify the build in isolation, preserve local data and restore the prior version on failure. Publish job status before removing the request. Keep the authoritative journal and rollback files private to the operator.

## AI helper

The helper edits the sites' articles by itself, and every edit is an experiment that has to prove itself:

1. It takes only articles published for at least four weeks that search showed at least 200 times in those weeks and that are clicked clearly less than their position should bring. A page clicked as its position gives is never touched, wherever it stands. It does not take a page changed in the last 28 days, or one it tried in the last 90.
2. One article of a site at a time, and at most five edits of a site being watched.
3. One model writes the edit. Hard rules throw it away if the title lost a search the page is found by, the text got shorter, a question, a tool block or a heading's address is gone, or a link to another site appeared. Then a second model checks it against the original (a different program, when the runner has more than one).
4. The four weeks before the edit are compared with the days after it, corrected for how the rest of the site moved over the same days. If the page did worse, the text is put back automatically (after a week when the page lost half of its clicks, after two weeks otherwise). If it did not do worse in four weeks, the edit stays. Where the clicks are too few to tell, the verdict says so and teaches the helper nothing.
5. What earlier edits on the site did goes into the next tasks.

It also puts **links to new articles** into older ones, so that a new article is found sooner and joins its topic:

- An article published 3 to 60 days ago is new. The helper reads the site's published articles (`/admin/api/articles`) and ranks them by how close each is to the new one (`related` in `server/src/ai.rs`): the same tool, shared search phrases (`keywords`), and the words their titles and phrases share, a word every article of the site has weighing little. Its three closest older articles are its places; each gets one task, one at a time, the closest first. An article that already links to the new one (by `article:<slug>`, its path or its address, in the text, lead or answers) fills its place and is not touched.
- The model is given both articles and asked for one link, `[words](article:<slug>)` (the site server makes of it the right address in every language), either in an existing sentence or in one sentence it adds; it answers with the piece of text it changes and the new version of it. `validate_link` lets through exactly that: one new link, to the new article, written that way; no link taken away or changed; nothing else changed but that one sentence, or the one added sentence (alone or as a paragraph of its own); never in a heading or next to a tool block; the title, description, H1, lead and questions untouched. The rules of edits (`validate`) are as they were: they still refuse such a link in an edit.
- Then it goes as an edit does: the second model reads the paragraph before and after; it waits for «Применить» unless the helper applies checked edits by itself (and is not applied if the new article was taken down or its address changed meanwhile); what follows is measured on the page that got the link (the new article and the other pages being tried left out of "the rest of the site"), and the link is taken back if that page did worse.
- One new link per page at a time: a page with a task of any kind, or one the helper changed in the last 28 days, waits, and keeps its place among the closest rather than giving it to a farther article. A link is never tried twice (a refused one included), so no page links twice to the same new article. At most 15 pages with a new link of a site are watched at a time, apart from the five edits; while a new article waits for links they come before edits.

A site server older than this list's `keywords` still works: the titles and tools rank the articles then.

The admin itself runs no model. `deploy/ai-runner.py` does (Python 3, nothing to install), on a computer where Claude Code or Codex is installed and signed in: it takes a task from the admin (the text of a prompt), gives it to a model in an empty folder with no tools, no MCP servers and none of the user's settings, and returns the answer. Gemini CLI has no documented way to be closed like that, so it runs only with a command line of your own in `AI_CMD_GEMINI`.

```bash
# in the admin's settings: «ИИ-помощник» (AI helper) → switch on → «Создать ключ» (Create a key); put the two lines into the file
sudo mkdir -p /etc/webadmin /opt/webadmin && sudo cp deploy/ai-runner.py /opt/webadmin/
sudo nano /etc/webadmin/ai-runner.env          # WEBADMIN_URL=https://example.com/webadmin and AI_TOKEN=…
sudo cp deploy/ai-runner.service deploy/ai-runner.timer deploy/ai-runner-wake.service /etc/systemd/system/
sudo systemctl enable --now ai-runner.service ai-runner.timer   # in ai-runner.service, name the user who is signed in to claude/codex/gemini
```

The hourly timer wakes the runner over loopback. The listener defaults to `127.0.0.1:8788`. If WebAdmin reaches the runner from a different host or container, set `AI_RUNNER_HOST` explicitly in the runner's settings before upgrading the installed Python script. For a network listener, restrict port 8788 to WebAdmin and the local timer using a firewall or private network. Keep the timer's address matched to the listener. In WebAdmin, use «Проверить» (Check) to verify connectivity and model names after upgrading.

Claude Code with nobody at the keyboard needs a long-lived sign-in: `claude setup-token`, and `CLAUDE_CODE_OAUTH_TOKEN` in the same settings file. At first checked edits wait for the «Применить» (Apply) button in «Помощник» (Helper); «Ставить проверенные правки на сайт самому» (Put checked edits on the site by itself) in the settings lets the helper apply them.

## Connecting a site

The admin does not hold sites: it connects to **site servers** (`site-server/` of this repository, running next to the sites) by address and key. One server can serve several sites (the `SITES` variable, for example tools.example.com and photos.example.org), and the admin finds them itself. Any number of servers can be connected, on different machines and with different hosts: each has its own key.

1. **On the site server**, set a key and restart it:
   ```bash
   openssl rand -hex 32            # make a key
   # in the site server's .env:  ADMIN_API_KEY=<key>
   docker compose up -d            # restart the site server
   ```
   Without `ADMIN_API_KEY` the server has no admin API at all (it answers 404).
2. **In the admin:** the gear → «Все настройки» (All settings) → «Серверы сайтов» (Site servers) → «Подключить» (Connect): the server's address (any of its domains, for example `https://tools.example.com`) and the same key. The admin checks the address and the key at once and shows the server's sites.
3. **A new site on a connected server:** add it to the server's `SITES` and restart the server; it appears in the admin by itself. **A new server:** steps 1–2 with its own key.
4. **Search Console:** the gear → «Все настройки» (All settings) → «Google Search Console» (step-by-step instructions are there): the service account is added to the sites' properties, and the sites find the properties of their domains themselves.

### Building a site on the platform

A site's repository holds the site and takes this repository in as the folder `platform/`, a git submodule pinned to a commit, so the kit and the site server always come as one version:

```
my-site/
  platform/            this repository (git submodule add https://github.com/Suren878/webadmin-web.git platform)
  sites/my/            the site: src/, content/, messages/, static/, site.config.js, vite.config.js
  data/                sites.sqlite and visits.sqlite (not in git: back them up)
  package.json         "workspaces": ["platform/kit", "sites/*"]
  docker-compose.yml   app: build ./platform/site-server, with the build and data/ mounted
```

```bash
git clone --recurse-submodules <the site's repository> && cd my-site
npm ci && npm run build                      # the sites' builds: sites/*/build
docker compose up -d --build                 # the site server from platform/site-server
git submodule update --remote platform       # later: take the platform's newest version, then commit
```

The kit's commands are `site-translate plan|verify|status`, `site-articles list|import|remove` and `site-indexnow <site>` (tells Bing, Yandex and the other IndexNow engines about every page after a deploy); they find the sites in the folder they are run from and the database in `data/sites.sqlite` (`DB_PATH`).

**Footer links.** The shared footer shows no links to other sites by default. To add them, set `relatedSites` in your own `site.config.js`. Each entry has an `id`, a display `name` and a public `url`. The footer skips the current site's ID. Only list links you want visitors to see.

```js
relatedSites: [
  { id: 'photos', name: 'Example Photos', url: 'https://photos.example.org/' }
]
```

**One look for every site.** The kit has the parts every site shows, in `kit/src/ui/`: the shared styles (`base.css`; `workspace.css` for sites with an editor), the frame of every page (`Frame.svelte`: the header with the language menu and the light/dark switch, the footer with optional links from the site's `site.config.js`, the language banner, the visit counter), the FAQ, the newest articles, the drop zone, the error page, and the article and article-list pages the site server fills (`ArticlePage.svelte` with a contents column and a call to action, `ArticleList.svelte`). A site keeps only what is its own: its logo, its tools, its accent color (`--accent`, `--accent-press`, `--accent-text` per theme in its `app.css`). Its build is `siteConfig(site, { plugins, csp })` from `@sites/kit/vite.js` (one CSP, prerendering, `/theme.js`). Its language layout is a few lines:

```svelte
<script>
	import Frame from '@sites/kit/ui/Frame.svelte';
	import { provideI18n } from '@sites/kit/i18n.js';
	let { data, children } = $props();            // data: { ...layoutData(params.lang), … } from @sites/kit/server/layout.js
	provideI18n(() => data, (id) => …);           // the page's language, and where a tool is
</script>

<Frame {data} links={(path) => […]} columns={(path) => […]}>
	{#snippet logo(copy)}<Logo {copy} />{/snippet}   <!-- copy: in the footer, may <use> the header's drawing -->
	{@render children()}
</Frame>
```

The shared parts read these keys from the site's `messages/<lang>.json`: `nav` (`tools`, `articles`, `privacy`, `faq`, `language`, `theme`, `home`), `footer` (`tagline`, `tools`, `project`, `privacy`, `source`, `sisters`, `note`, where `{count}` is the number of the site's languages), `faq.title`, `notFound` (`title`, `text`, `home`), `articles` (`title`, `lead`, `updated`, `toolTitle`, `fallback`, `pages`, `prev`, `next`, `forTool`, `latest`, `all`, `readTime`, `toc`, `related`), `meta.articlesTitle`, `meta.articlesDescription`, and `lang` (`banner`, `open`, `close`).

Every site also has `[[lang=locale]]/_shell/404/` (`<ErrorPage />` from `@sites/kit/ui/`, data `{ route: '/', noindex: true }`): the server answers a missing address with it, in the language of the address, with the site's header and footer.

The routes every site has are two lines each, from `@sites/kit/routes/`: `robots.txt`, `sitemap-pages.xml`, `lang.js`, `_site.json`, `llms.txt` (what the site is, for AI assistants), `manifest.webmanifest` and `[key=indexnow].txt`. They take from `site.config.js`, besides the name, address, languages and page types: `ogImage` (the picture shared links show, 1200×630: `/og.jpg`, or `/og/{lang}.png` for one per language), `themeColor`, `indexNowKey` (32 hex characters), `about` (`summary` and `facts` for `llms.txt`; else the home page's description), `repo`, `immutable` (folders of the build whose files never change under one address, because a new version gets a new path: `['/ocr/']`; the site server lets browsers keep them for a year), `autoLinks` (the search phrases of the site's articles become links to them in the other articles' texts, at most this many per article: `autoLinks: 3`, or `true` for 3; see "Links from search phrases" in `site-server/README.md`). The site's `static/` has `favicon.svg`, `icon-192.png`, `icon-512.png` and `apple-touch-icon.png`.

The translation run on a server (an AI agent under a subscription, from a systemd timer) and a CI workflow for GitHub are the same for every site: `deploy/sites/translate.sh` and `deploy/sites/github-ci.yml`.

What a site counts is in its `site.config.js`, and the build passes it to the site server (`_site.json`), which accepts only these events and tells the admin their names:

```js
stats: {
	goal: 'export_started',
	funnel: ['files_selected', 'edit_started', 'export_started'],   // the steps after "came", in order
	events: {
		files_selected: { en: 'Files selected', ru: 'Выбрали файлы' },
		edit_started: { en: 'Editing started', ru: 'Начали редактирование' },
		export_started: { en: 'Export started', ru: 'Начали экспорт' }
	}
}
```

**A site that is not built with the kit** can still be counted and shown in the admin: run the site server next to it, send `/api/e`, `/api/e.js` and `/admin/api/*` of the site's domain to it, and put one tag on the pages: `<script defer src="/api/e.js"></script>`. Actions are `siteStats.event('signup')` or `<button data-event="signup">`. Its `_site.json` is then written by hand (`id`, `name`, `origin`, `defaultLang`, `languages`, `stats`).

### What goes between the admin and the sites

| What | How |
|------|-----|
| A server's sites, their languages and pages | the admin asks `/admin/api/sites` |
| Articles: the list, editing, translations, publishing, previews | the admin → `/admin/api/articles…`; articles are kept on the site server (`sites.sqlite`), which also serves them to visitors |
| Visits | counted by the site server itself: pages send `/api/e` to their own site's domain, visits are kept in `visits.sqlite` there; the admin only asks for the reports, `/admin/api/stats` |
| The SEO check | once a day the admin walks the site's public pages, the way a search engine does |
| Search Console | the admin ↔ Google; the sites take no part |

### A site's own goal and funnel steps

A site's goal might be a completed download or the start of an export. A site says what its actions are, and every screen (the overview, visits, retention, Google search → Pages, AI assistants) takes the goal from one place, `web/src/lib/actions.js`. A new site needs no change in the page.

The site server of this repository takes them from `stats` of the site's `site.config.js` (above) and does the rest itself. This is what goes over the wire, for a server of another kind: in its entry of `/admin/api/sites` a site may give `stats` (next to `manifest`, or inside it):

```json
{ "host": "photos.example.org", "manifest": { "id": "photos", "…": "…" },
  "stats": { "goal": "export_started",
             "funnel": ["files_selected", "edit_started", "export_started"],
             "events": { "files_selected": { "ru": "Выбрали файлы", "en": "Files selected" },
                         "edit_started": { "ru": "Начали редактирование" },
                         "export_started": "Начали экспорт" } } }
```

and its reports (`/admin/api/stats`) name the steps they count, in order, each row as `[visits, step 1, step 2, …]`:

```json
{ "goal": "export_started",
  "funnel": { "steps": ["files_selected", "edit_started", "export_started"], "seen": [true, true, true],
              "total": [593, 381, 334, 324], "page": [{ "key": "/", "n": [410, 300, 270, 262] }] },
  "labels": { "export_started": { "ru": "Начали экспорт" } } }
```

- **The goal.** The admin asks for `goal=<id>` when a person chose one for the site (kept in the browser, per site) or the site names one in `stats.goal`. Otherwise it sends no `goal`: the site's server uses its own and says which in `goal` of the answer.
- **Names.** A step or an event is named by `labels` of the report, else by `stats.events` of the site, else by the admin's own words for the common ones, else by its id. A name is a string or a map by language (`ru` is shown, then `en`).
- **A site that says nothing** is the older kind and keeps working: the goal is `download`, the steps are the ones its report lists (`file`, `tool_run`, `download`):

```json
{ "goal": "download",
  "funnel": { "steps": ["file", "tool_run", "download"], "seen": [true, true, true], "total": [12, 3, 3, 1] } }
```

A period never reaches past the present moment by more than a minute, and can be as long as 16 months (486 days): a site's API should accept both.

- Every request goes **from the admin** to the site servers and to Google over https, with the header `Authorization: Bearer <key>`. Site servers never call the admin and do not need its port: the admin can be anywhere, as long as it can reach their addresses.
- A key is kept only in the admin's database and never reaches the browser: the admin's page calls `/api/s/{server}/…`, and the admin server adds the key and the name of the person editing (it is written into the articles' edit history).
- A key can be changed at any time: a new `ADMIN_API_KEY` on the site server, then «Изменить» (Edit) for that server in the admin.

## License

AGPL-3.0-or-later. The logic of the visit counter (on the site servers) was written anew after [Betterlytics](https://github.com/betterlytics/betterlytics) (AGPL-3.0): a daily salt, visits kept in memory, one engagement message per page, sources classified when a report is built.

### План работ

В разделе «План работ» для каждого сайта доступны сводка поисковых показателей и целей, календарь рекомендаций, задачи по переводу и перелинковке, наблюдение за экспериментом. Админка читает готовый отчёт. Подготовка данных и запуск агентов выполняются на машине оператора. [Настройка планировщика и контрольных замеров](deploy/editorial/README.md).
