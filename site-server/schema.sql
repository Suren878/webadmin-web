-- Articles of every site. Read by the Rust server (applied at startup) and by the Node content tools.
-- Idempotent: every statement is CREATE … IF NOT EXISTS. Connections must enable PRAGMA foreign_keys=ON
-- (texts and revisions are removed with their article by ON DELETE CASCADE).
-- Columns added later are added to older databases by both readers (`texts.keywords`: the search
-- phrases of a text, comma-separated, the first one the main one). The site server also rebuilds an
-- older `articles` table (its status check had no `scheduled`, it had no `publish_at`/`publish_rev`).
-- `status`: `draft`, `scheduled` (the site server publishes it by itself at `publish_at`, an RFC 3339
-- UTC time, if its texts are still the ones it had when scheduled: `publish_rev`, the newest revision
-- id then) or `published`. `publish_at` and `publish_rev` are set only while it is scheduled.

CREATE TABLE IF NOT EXISTS articles (id INTEGER PRIMARY KEY, site TEXT NOT NULL, type TEXT NOT NULL, slug TEXT NOT NULL, tool TEXT, status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','scheduled','published')), created TEXT NOT NULL, published TEXT, publish_at TEXT, publish_rev INTEGER, UNIQUE (site, type, slug));
CREATE TABLE IF NOT EXISTS texts (article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE, lang TEXT NOT NULL, title TEXT NOT NULL, description TEXT NOT NULL, h1 TEXT NOT NULL, lead TEXT NOT NULL DEFAULT '', body TEXT NOT NULL, faq TEXT NOT NULL DEFAULT '[]', keywords TEXT NOT NULL DEFAULT '', version INTEGER NOT NULL DEFAULT 1, source_version INTEGER, updated TEXT NOT NULL, PRIMARY KEY (article_id, lang));
CREATE TABLE IF NOT EXISTS revisions (id INTEGER PRIMARY KEY, article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE, lang TEXT NOT NULL, saved TEXT NOT NULL, author TEXT NOT NULL, data TEXT NOT NULL);
-- What changed about an article besides its texts (`tool`: its tool block, `slug`: its address),
-- for the marks on the admin's charts.
CREATE TABLE IF NOT EXISTS article_log (id INTEGER PRIMARY KEY, article_id INTEGER NOT NULL REFERENCES articles(id) ON DELETE CASCADE, at TEXT NOT NULL, what TEXT NOT NULL, detail TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS gone (site TEXT NOT NULL, path TEXT NOT NULL, redirect TEXT, removed TEXT NOT NULL, PRIMARY KEY (site, path));
-- Keep first-revision lookups and the chart's history scan off the full revision bodies.
CREATE INDEX IF NOT EXISTS revisions_history ON revisions (article_id, lang, id, saved);
CREATE INDEX IF NOT EXISTS articles_list ON articles (site, type, status, published);
