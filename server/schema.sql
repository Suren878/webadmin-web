-- The admin's own data. Applied at start; every statement is idempotent.

-- Passkeys that open the admin; `person` is who holds the key (written into the sites' revisions).
CREATE TABLE IF NOT EXISTS keys (id TEXT PRIMARY KEY, public_key BLOB NOT NULL, rp_id TEXT NOT NULL, name TEXT NOT NULL, person TEXT NOT NULL DEFAULT '', created TEXT NOT NULL, used TEXT);

-- Site servers the admin manages: their address and the ADMIN_API_KEY they were started with.
CREATE TABLE IF NOT EXISTS servers (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, url TEXT NOT NULL, key TEXT NOT NULL, created TEXT NOT NULL);

-- The last SEO check of each site.
CREATE TABLE IF NOT EXISTS seo (server INTEGER NOT NULL, site TEXT NOT NULL, finished TEXT NOT NULL, report TEXT NOT NULL, PRIMARY KEY (server, site));

-- What the SEO checks saw change on a page (its title, description or H1), by day (days since
-- 1970-01-01): the search data before and after shows what the change did.
CREATE TABLE IF NOT EXISTS seo_changes (server INTEGER NOT NULL, site TEXT NOT NULL, path TEXT NOT NULL, day INTEGER NOT NULL, field TEXT NOT NULL, before TEXT NOT NULL, after TEXT NOT NULL, PRIMARY KEY (server, site, path, day, field));

-- The Google service account that reads Search Console (its JSON key), one row.
CREATE TABLE IF NOT EXISTS google (id INTEGER PRIMARY KEY CHECK (id = 1), key TEXT NOT NULL, email TEXT NOT NULL, added TEXT NOT NULL);
