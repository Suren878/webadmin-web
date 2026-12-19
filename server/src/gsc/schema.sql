-- Search data from Google Search Console (search.sqlite, next to admin.sqlite). Applied at
-- start; every statement is idempotent. Days are counted from 1970-01-01 (UTC).

-- A site (`<server>/<site>`) and its Search Console property; what the site has (its languages,
-- every page address, the titles of its pages, its articles) and how far its data is loaded.
CREATE TABLE IF NOT EXISTS sites (
    site TEXT PRIMARY KEY,
    property TEXT NOT NULL,
    origin TEXT NOT NULL,
    langs TEXT NOT NULL DEFAULT '[]',
    default_lang TEXT NOT NULL DEFAULT '',
    pages TEXT NOT NULL DEFAULT '[]',
    titles TEXT NOT NULL DEFAULT '{}',
    articles TEXT NOT NULL DEFAULT '{}',
    sitemaps TEXT NOT NULL DEFAULT '[]',
    first INTEGER,
    last INTEGER,
    synced INTEGER,
    error TEXT
);

-- By page: every search, including the ones Google keeps the words of to itself.
-- `pos` is the position times the impressions, so that sums average right.
CREATE TABLE IF NOT EXISTS pages (
    site TEXT NOT NULL, day INTEGER NOT NULL, page TEXT NOT NULL, country TEXT NOT NULL, device TEXT NOT NULL,
    clicks INTEGER NOT NULL, impressions INTEGER NOT NULL, pos REAL NOT NULL,
    PRIMARY KEY (site, day, page, country, device)
) WITHOUT ROWID;
-- One page's rows (its report, the weeks around its changes) without reading the whole site.
CREATE INDEX IF NOT EXISTS pages_by_page ON pages (site, page, day);

-- By the words searched for, and the page shown.
CREATE TABLE IF NOT EXISTS queries (
    site TEXT NOT NULL, day INTEGER NOT NULL, query TEXT NOT NULL, page TEXT NOT NULL, country TEXT NOT NULL,
    clicks INTEGER NOT NULL, impressions INTEGER NOT NULL, pos REAL NOT NULL,
    PRIMARY KEY (site, day, query, page, country)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS queries_by_page ON queries (site, page, day);

-- The whole site by day as Search Console counts it, by property: a search counts once however
-- many of the site's pages it showed, so its clicks, impressions and position are the ones Search
-- Console shows (the rows by page add up to more impressions). `cut`: Google gave no more rows of
-- the day than its limit, so the day's rows by page and by search lack some. A day loaded before
-- these were kept has no row (the next load adds it).
CREATE TABLE IF NOT EXISTS site_days (
    site TEXT NOT NULL, day INTEGER NOT NULL,
    clicks INTEGER NOT NULL, impressions INTEGER NOT NULL, pos REAL NOT NULL,
    cut INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (site, day)
) WITHOUT ROWID;

-- The same by country and device.
CREATE TABLE IF NOT EXISTS site_rows (
    site TEXT NOT NULL, day INTEGER NOT NULL, country TEXT NOT NULL, device TEXT NOT NULL,
    clicks INTEGER NOT NULL, impressions INTEGER NOT NULL, pos REAL NOT NULL,
    PRIMARY KEY (site, day, country, device)
) WITHOUT ROWID;

-- Google's own word on each page (URL Inspection), checked again after a week.
CREATE TABLE IF NOT EXISTS inspected (
    site TEXT NOT NULL, page TEXT NOT NULL, checked INTEGER NOT NULL,
    verdict TEXT NOT NULL DEFAULT '', coverage TEXT NOT NULL DEFAULT '', crawled TEXT NOT NULL DEFAULT '',
    google_canonical TEXT NOT NULL DEFAULT '', user_canonical TEXT NOT NULL DEFAULT '',
    robots TEXT NOT NULL DEFAULT '', fetch TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (site, page)
) WITHOUT ROWID;

-- Refreshes are independent of Search Analytics. Only a complete inventory replaces the last one.
CREATE TABLE IF NOT EXISTS index_status (
    site TEXT PRIMARY KEY,
    inventory_at INTEGER,
    inventory_error TEXT,
    stale_translations TEXT NOT NULL DEFAULT '[]',
    inspection_error TEXT
);

-- URL Inspections asked of Google per property and Google's day (its quotas start again at
-- midnight Pacific time, `sync::quota_day`), and whether Google answered 429 that day.
-- Shared with `webadmin refresh-inventory`, another process.
CREATE TABLE IF NOT EXISTS inspection_quota (
    property TEXT NOT NULL, day INTEGER NOT NULL,
    used INTEGER NOT NULL DEFAULT 0, exhausted INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (property, day)
) WITHOUT ROWID;
