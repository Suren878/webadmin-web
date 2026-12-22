//! Countries of visits: a country database in MaxMind format (`.mmdb`), looked up with the IP
//! address without its last byte. By default the server keeps the free DB-IP "IP to Country
//! Lite" itself (CC BY 4.0, https://db-ip.com): downloaded at start when missing and again each
//! month, checked before it replaces the old one. Or a file of one's own (`GEOIP_DB`), reloaded
//! when it changes.

use std::{
    io::Read,
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::{Duration, SystemTime},
};

use maxminddb::Reader;

/// Where DB-IP keeps the month's file; `{month}` is `2026-12`.
pub const DBIP_URL: &str = "https://download.db-ip.com/free/dbip-country-lite-{month}.mmdb.gz";

/// How the countries are found.
#[derive(Clone, Debug)]
pub enum Source {
    Off,
    /// A file kept up to date by someone else.
    File(PathBuf),
    /// Downloaded and refreshed by the server: the file, and the address with `{month}`.
    Auto { path: PathBuf, url: String },
}

pub struct Geo {
    source: Source,
    reader: RwLock<Option<Arc<Reader<Bytes>>>>,
    /// The file's change time when it was read.
    loaded: Mutex<Option<SystemTime>>,
}

fn modified(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// `(year, month)` of a unix time.
fn year_month(secs: i64) -> (i64, u32) {
    let (y, m, _) = crate::dates::civil_from_days(secs.div_euclid(86_400));
    (y, m)
}

fn unix(t: SystemTime) -> i64 {
    t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The database's bytes. The server's own file is mapped, not read: only the pages looked up are
/// in memory, and the system may take them back. A file of the operator's own is read whole: it
/// may be written over in place, which a mapped file does not survive.
enum Bytes {
    Read(Vec<u8>),
    Mapped(memmap2::Mmap),
}

impl AsRef<[u8]> for Bytes {
    fn as_ref(&self) -> &[u8] {
        match self {
            Bytes::Read(b) => b,
            Bytes::Mapped(m) => m,
        }
    }
}

impl Bytes {
    fn of(source: &Source, p: &Path) -> std::io::Result<Self> {
        if !matches!(source, Source::Auto { .. }) {
            return std::fs::read(p).map(Bytes::Read);
        }
        let f = std::fs::File::open(p)?;
        // SAFETY: `download` never writes over the file, it renames a whole new one into its
        // place, and the mapping keeps the old one
        unsafe { memmap2::Mmap::map(&f) }.map(Bytes::Mapped)
    }
}

/// A country database that opens and answers.
fn check(bytes: Bytes) -> Result<Reader<Bytes>, String> {
    let r = Reader::from_source(bytes).map_err(|e| format!("not a country database: {e}"))?;
    r.lookup(IpAddr::from([8, 8, 8, 0])).map_err(|e| format!("lookups fail: {e}"))?;
    Ok(r)
}

impl Geo {
    pub fn new(source: Source) -> Self {
        let g = Self { source, reader: RwLock::new(None), loaded: Mutex::new(None) };
        g.reload();
        g
    }

    fn path(&self) -> Option<&Path> {
        match &self.source {
            Source::Off => None,
            Source::File(p) | Source::Auto { path: p, .. } => Some(p),
        }
    }

    /// `"dbip"`, `"file"`, or `None` while there is no database.
    pub fn kind(&self) -> Option<&'static str> {
        self.reader.read().unwrap_or_else(|e| e.into_inner()).as_ref()?;
        Some(match self.source {
            Source::Auto { .. } => "dbip",
            _ => "file",
        })
    }

    /// The ISO code of the country of `ip` (already shortened), or `""`.
    pub fn country(&self, ip: IpAddr) -> String {
        let r = self.reader.read().unwrap_or_else(|e| e.into_inner()).clone();
        r.and_then(|r| r.lookup(ip).ok()?.decode::<maxminddb::geoip2::Country>().ok().flatten().and_then(|c| c.country.iso_code.map(str::to_owned)))
            .unwrap_or_default()
    }

    /// Reads the file again when it changed since the last time.
    fn reload(&self) {
        let Some(p) = self.path() else { return };
        let Some(m) = modified(p) else { return };
        if *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) == Some(m) {
            return;
        }
        match Bytes::of(&self.source, p).map_err(|e| e.to_string()).and_then(check) {
            Ok(r) => {
                *self.reader.write().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(r));
                *self.loaded.lock().unwrap_or_else(|e| e.into_inner()) = Some(m);
            }
            Err(e) => eprintln!("countries: {}: {e}", p.display()),
        }
    }

    /// The month's DB-IP file is due: none yet, or one from an earlier month (from the 3rd on,
    /// when the new one is surely out), or older than 40 days.
    fn due(&self, now: i64) -> bool {
        let Some(p) = self.path() else { return false };
        let Some(m) = modified(p).map(unix) else { return true };
        let day = crate::dates::civil_from_days(now.div_euclid(86_400)).2;
        (year_month(m) < year_month(now) && day >= 3) || now - m > 40 * 86_400
    }

    /// Downloads the month's file (or last month's, early in a month) and puts it in place.
    fn download(&self, url: &str, path: &Path, now: i64) -> Result<String, String> {
        let (y, m) = year_month(now);
        let (py, pm) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
        let mut last = String::new();
        for (y, m) in [(y, m), (py, pm)] {
            let u = url.replace("{month}", &format!("{y:04}-{m:02}"));
            match fetch(&u) {
                Ok(bytes) => {
                    drop(check(Bytes::Read(bytes.clone()))?);
                    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                    }
                    let tmp = path.with_extension("mmdb.part");
                    std::fs::write(&tmp, &bytes).map_err(|e| format!("{}: {e}", tmp.display()))?;
                    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))?;
                    return Ok(u);
                }
                Err(e) => last = format!("{u}: {e}"),
            }
        }
        Err(last)
    }

    /// One round of upkeep: download when due, read the file when it changed.
    pub fn refresh(&self, now: i64) {
        if let Source::Auto { path, url } = &self.source
            && self.due(now)
        {
            match self.download(url, path, now) {
                Ok(u) => eprintln!("countries: {} from {u}", path.display()),
                Err(e) => eprintln!("countries: could not download the database ({e}); trying again later"),
            }
        }
        self.reload();
    }

    /// Upkeep in the background: now, then every 6 hours.
    pub fn keep(self: &Arc<Self>) {
        if matches!(self.source, Source::Off) {
            return;
        }
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new().name("countries".into()).spawn(move || {
            loop {
                me.refresh(super::now());
                std::thread::sleep(Duration::from_secs(6 * 3600));
            }
        });
    }
}

/// The body of `url`, gunzipped when it ends in `.gz`; at most 200 MB.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .user_agent(concat!("site-server/", env!("CARGO_PKG_VERSION")))
        .build()
        .new_agent();
    let mut res = agent.get(url).call().map_err(|e| e.to_string())?;
    let body = res.body_mut().with_config().limit(200 << 20).read_to_vec().map_err(|e| e.to_string())?;
    if url.ends_with(".gz") {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(&body[..]).take(400 << 20).read_to_end(&mut out).map_err(|e| format!("gzip: {e}"))?;
        Ok(out)
    } else {
        Ok(body)
    }
}

/// A tiny country database for tests: every IPv4 address is in `country`.
#[cfg(test)]
pub fn test_database(country: &str) -> Vec<u8> {
    fn s(out: &mut Vec<u8>, v: &str) {
        out.push(0x40 | v.len() as u8);
        out.extend_from_slice(v.as_bytes());
    }
    let mut db = Vec::new();
    // one node; both records point at the data (node count 1 + 16 + offset 0)
    db.extend_from_slice(&[0, 0, 17, 0, 0, 17]);
    db.extend_from_slice(&[0u8; 16]);
    // {"country": {"iso_code": country}}
    db.push(0xE1);
    s(&mut db, "country");
    db.push(0xE1);
    s(&mut db, "iso_code");
    s(&mut db, country);
    db.extend_from_slice(b"\xAB\xCD\xEFMaxMind.com");
    db.push(0xE9);
    for (k, v) in [
        ("binary_format_major_version", &[0xA1, 2][..]),
        ("binary_format_minor_version", &[0xA0][..]),
        ("build_epoch", &[0x00, 0x02][..]),
        ("description", &[0xE0][..]),
        ("ip_version", &[0xA1, 4][..]),
        ("languages", &[0x00, 0x04][..]),
        ("node_count", &[0xC1, 1][..]),
        ("record_size", &[0xA1, 24][..]),
    ] {
        s(&mut db, k);
        db.extend_from_slice(v);
    }
    s(&mut db, "database_type");
    s(&mut db, "Test");
    db
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_database_answers() {
        let r = check(Bytes::Read(test_database("DE"))).unwrap();
        let c: maxminddb::geoip2::Country = r.lookup(IpAddr::from([203, 0, 113, 0])).unwrap().decode().unwrap().unwrap();
        assert_eq!(c.country.iso_code, Some("DE"));
        assert!(check(Bytes::Read(b"not a database".to_vec())).is_err());
    }

    #[test]
    fn the_servers_own_file_is_mapped_and_replaced_whole() {
        let dir = std::env::temp_dir().join(format!("geo-mapped-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("c.mmdb");
        std::fs::write(&path, test_database("DE")).unwrap();
        let g = Geo::new(Source::Auto { path: path.clone(), url: String::new() });
        let ip = IpAddr::from([8, 8, 8, 0]);
        assert_eq!(g.country(ip), "DE");
        // a new month's file is renamed into the place of the one in use
        let part = dir.join("c.part");
        std::fs::write(&part, test_database("FR")).unwrap();
        std::fs::File::options().write(true).open(&part).unwrap().set_modified(SystemTime::now() + std::time::Duration::from_secs(5)).unwrap();
        std::fs::rename(&part, &path).unwrap();
        assert_eq!(g.country(ip), "DE");
        g.reload();
        assert_eq!(g.country(ip), "FR");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn months() {
        assert_eq!(year_month(1_796_419_800), (2026, 12));
        let g = Geo::new(Source::Auto { path: std::env::temp_dir().join("no-such-geo-file.mmdb"), url: String::new() });
        assert!(g.due(1_796_419_800), "no file yet");
        assert_eq!(g.kind(), None);
    }
}
