-- The admin's own data. Applied at start; every statement is idempotent.

-- The people who may open the admin. `role`: 'admin' (everything) or 'manager' (articles, visits,
-- SEO; not the servers, Google or the people). `handle` is the passkey user handle, one per
-- person, so a device keeps the keys of two people apart. The name goes into the sites' revisions.
CREATE TABLE IF NOT EXISTS people (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, role TEXT NOT NULL, handle BLOB NOT NULL, created TEXT NOT NULL);

-- Passkeys that open the admin, each of one person (`owner`).
CREATE TABLE IF NOT EXISTS keys (id TEXT PRIMARY KEY, public_key BLOB NOT NULL, rp_id TEXT NOT NULL, name TEXT NOT NULL, owner INTEGER NOT NULL DEFAULT 0, created TEXT NOT NULL, used TEXT);

-- Signed-in browsers: the SHA-256 of the session cookie, the key it signed in with and its person,
-- its end and when the passkey was last used (unix seconds). Kept so that a restart (an update)
-- signs nobody out; the role is the person's (`people`). `auth.rs` holds the same in memory.
CREATE TABLE IF NOT EXISTS sessions (hash BLOB PRIMARY KEY, key TEXT NOT NULL, person INTEGER NOT NULL, until INTEGER NOT NULL, confirmed INTEGER NOT NULL);

-- Invitations: the SHA-256 of the code in a person's link (`#invite=…`), which makes their
-- passkey once, until `until` (unix seconds).
CREATE TABLE IF NOT EXISTS invites (person INTEGER PRIMARY KEY, code BLOB NOT NULL UNIQUE, until INTEGER NOT NULL);

-- Site servers the admin manages: their address and the ADMIN_API_KEY they were started with.
CREATE TABLE IF NOT EXISTS servers (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, url TEXT NOT NULL, key TEXT NOT NULL, created TEXT NOT NULL);

-- The last SEO check of each site.
CREATE TABLE IF NOT EXISTS seo (server INTEGER NOT NULL, site TEXT NOT NULL, finished TEXT NOT NULL, report TEXT NOT NULL, PRIMARY KEY (server, site));

-- What the SEO checks saw change on a page (its title, description or H1), by day (days since
-- 1970-01-01): the search data before and after shows what the change did.
CREATE TABLE IF NOT EXISTS seo_changes (server INTEGER NOT NULL, site TEXT NOT NULL, path TEXT NOT NULL, day INTEGER NOT NULL, field TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL, PRIMARY KEY (server, site, path, day, field));

-- Notes people put on a site's charts (an ad started, a page redesigned): when (unix seconds),
-- what, and who (the name, and the person for who may remove it).
CREATE TABLE IF NOT EXISTS notes (id INTEGER PRIMARY KEY AUTOINCREMENT, server INTEGER NOT NULL, site TEXT NOT NULL, at INTEGER NOT NULL, text TEXT NOT NULL, author TEXT NOT NULL, person INTEGER NOT NULL DEFAULT 0, created TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS notes_by_site ON notes (server, site, at);

-- The Google service account that reads Search Console (its JSON key), one row.
CREATE TABLE IF NOT EXISTS google (id INTEGER PRIMARY KEY CHECK (id = 1), key TEXT NOT NULL, email TEXT NOT NULL, added TEXT NOT NULL);

-- The AI helper (src/ai.rs). `ai`: whether it works, whether it puts checked edits on the sites
-- by itself (off at first: a person applies them), the hash of its runner's key, the runner's address (when the admin can reach it) and
-- when the runner last came, with the models it has.
CREATE TABLE IF NOT EXISTS ai (id INTEGER PRIMARY KEY CHECK (id = 1), enabled INTEGER NOT NULL DEFAULT 0, auto INTEGER NOT NULL DEFAULT 0, token BLOB, runner TEXT NOT NULL DEFAULT '', seen INTEGER, engines TEXT NOT NULL DEFAULT '');
-- Its tasks, one per edit of an article: `state` goes write → review → ready → applied →
-- kept | reverted (or rejected, failed); `before` and `after` are the texts (JSON), `input` what
-- the model was given, `effect` what followed (JSON), times in unix seconds. `kind`: `edit` (an
-- edit of a page search shows but rarely opens) or `link` (a link from the article to a new one,
-- `target`). A database from before the links gets `kind` and `target` at start (src/db.rs).
CREATE TABLE IF NOT EXISTS ai_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, server INTEGER NOT NULL, site TEXT NOT NULL, article INTEGER NOT NULL, lang TEXT NOT NULL, path TEXT NOT NULL,
  input TEXT NOT NULL, before TEXT NOT NULL, after TEXT, state TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', hypothesis TEXT NOT NULL DEFAULT '', engine TEXT NOT NULL DEFAULT '', reviewer TEXT NOT NULL DEFAULT '',
  created INTEGER NOT NULL, taken INTEGER, applied INTEGER, verdict TEXT NOT NULL DEFAULT '', effect TEXT, kind TEXT NOT NULL DEFAULT 'edit', target INTEGER);
CREATE INDEX IF NOT EXISTS ai_jobs_by_site ON ai_jobs (server, site, id);
