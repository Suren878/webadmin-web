-- Visits counted by the server itself (src/stats). Nothing here identifies a person: no IP
-- addresses, no user agents, no cookies. A visitor is the hash of a random number the page keeps
-- in the browser's local storage (replaced after 13 months; Safari erases it after 7 days
-- without a visit), so returning visitors are known;
-- where the page can not keep it, a hash of a salt that changes every day, the site, the
-- shortened IP address and the browser (then the same person is a new visitor tomorrow).
-- `visit_no` of a visit: 1 for a visitor's first, 2 for the second…, 0 when unknown;
-- `actions`: the events of the visit, comma-separated (`tool_run,download`).
-- Times are unix seconds (UTC). Pages are paths without the language prefix (`/compress-pdf/`),
-- their language is in `lang`; `kind`: 0 page view, 1 event, 2 a page that does not exist.

CREATE TABLE IF NOT EXISTS salts (day INTEGER PRIMARY KEY, salt BLOB NOT NULL);

-- Both tables are stored in time order per site (WITHOUT ROWID, keyed by site and time), so a
-- report reads one period of one site as a single run of the file.
CREATE TABLE IF NOT EXISTS sessions (
  site TEXT NOT NULL, started INTEGER NOT NULL, id INTEGER NOT NULL, visitor INTEGER NOT NULL, ended INTEGER NOT NULL,
  pageviews INTEGER NOT NULL, events INTEGER NOT NULL, engaged INTEGER NOT NULL,
  entry TEXT NOT NULL, entry_lang TEXT NOT NULL, exit TEXT NOT NULL, exit_lang TEXT NOT NULL,
  referrer TEXT NOT NULL, utm_source TEXT NOT NULL, utm_medium TEXT NOT NULL, utm_campaign TEXT NOT NULL,
  country TEXT NOT NULL, device TEXT NOT NULL, browser TEXT NOT NULL, os TEXT NOT NULL,
  visit_no INTEGER NOT NULL DEFAULT 0, actions TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (site, started, id)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS sessions_by_id ON sessions (id);
CREATE INDEX IF NOT EXISTS sessions_by_end ON sessions (ended);
-- a visitor's last visit, for what a page left open sends after the visit went quiet
CREATE INDEX IF NOT EXISTS sessions_by_visitor ON sessions (visitor);

CREATE TABLE IF NOT EXISTS hits (
  site TEXT NOT NULL, ts INTEGER NOT NULL, id INTEGER NOT NULL, session INTEGER NOT NULL, visitor INTEGER NOT NULL,
  kind INTEGER NOT NULL, page TEXT NOT NULL, lang TEXT NOT NULL,
  name TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '',
  engaged INTEGER NOT NULL DEFAULT 0, scroll INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (site, ts, id)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS hits_by_id ON hits (id);
CREATE INDEX IF NOT EXISTS hits_by_session ON hits (session);

-- How fast page loads were on the readers' devices (Core Web Vitals), one row per load: the page
-- it started on, the kind of device and what the browser measured (NULL: not measured). LCP, INP,
-- FCP and TTFB in milliseconds, CLS ×1000.
CREATE TABLE IF NOT EXISTS vitals (
  site TEXT NOT NULL, ts INTEGER NOT NULL, id INTEGER NOT NULL, page TEXT NOT NULL, lang TEXT NOT NULL, device TEXT NOT NULL,
  lcp INTEGER, inp INTEGER, cls INTEGER, fcp INTEGER, ttfb INTEGER,
  PRIMARY KEY (site, ts, id)
) WITHOUT ROWID;

-- Visitors with a number: when they came first and last, how many visits.
CREATE TABLE IF NOT EXISTS users (
  site TEXT NOT NULL, id INTEGER NOT NULL, first INTEGER NOT NULL, last INTEGER NOT NULL, visits INTEGER NOT NULL,
  PRIMARY KEY (site, id)
) WITHOUT ROWID;

-- Pages the search engines' and the AI services' robots read, counted when a page is served
-- (they do not run the page's script): a row per day, robot and page, `day` in days since 1970.
CREATE TABLE IF NOT EXISTS bots (
  site TEXT NOT NULL, day INTEGER NOT NULL, bot TEXT NOT NULL, page TEXT NOT NULL, lang TEXT NOT NULL, hits INTEGER NOT NULL,
  PRIMARY KEY (site, day, bot, page, lang)
) WITHOUT ROWID;
