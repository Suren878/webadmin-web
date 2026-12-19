//! Scheduled articles go out by themselves at their time (`publish_at`), with no one calling the
//! server: a task sleeps until the earliest one, and every public read first publishes what is
//! already due, so lists, sitemaps and the search show an article from its very second.
//!
//! An article goes out only with the texts it had when scheduled (`publish_rev`): one changed
//! since, by the API or the Node tools, goes back to the drafts instead.

use std::{
    sync::atomic::{AtomicI64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::sync::Notify;

use crate::{AppState, Shared, admin, db};

/// The longest the task sleeps: a database another process wrote is looked at this often.
const IDLE: Duration = Duration::from_secs(60);
/// When a due article cannot be published yet (its site's `_site.json` is not readable).
const RETRY: i64 = 60;

pub struct Schedule {
    /// The earliest `publish_at` known (Unix seconds); `i64::MAX` when nothing is scheduled.
    next: AtomicI64,
    wake: Notify,
}

impl Default for Schedule {
    fn default() -> Self {
        // unknown until the first look: the first read or the task looks
        Self { next: AtomicI64::new(i64::MIN), wake: Notify::new() }
    }
}

impl Schedule {
    /// An article was scheduled for `at` (Unix seconds).
    pub fn scheduled(&self, at: i64) {
        self.next.fetch_min(at, Ordering::SeqCst);
        self.wake.notify_one();
    }
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Blocking. Publishes what is due when something is; cheap otherwise. Called before reads.
pub fn catch_up(st: &AppState) {
    if st.schedule.next.load(Ordering::SeqCst) <= now() {
        run(st, now());
    }
}

/// Blocking. Publishes every scheduled article due at `now`: its pages answer, it is in the lists,
/// the sitemap and the search, the search engines hear of it. Returns the ids published.
pub fn run(st: &AppState, now: i64) -> Vec<i64> {
    let mut published = Vec::new();
    let mut notify = Vec::new();
    let mut retry = false;
    let res = st.db.with(|c| {
        for d in db::due(c, now)? {
            let a = d.article;
            if !d.unchanged {
                if db::unschedule(c, a.id)? {
                    eprintln!("schedule: article {} changed after it was scheduled, back to the drafts", a.id);
                }
                continue;
            }
            let Some((_, m)) = st.site_by_manifest_id(&a.site) else {
                retry = true;
                continue;
            };
            let live = admin::lang_paths(c, &m, &a, &a.slug)?;
            if db::publish_scheduled(c, &a, &live.iter().map(|(_, p)| p.clone()).collect::<Vec<_>>())? {
                eprintln!("schedule: article {} ({}/{}) published", a.id, a.site, a.slug);
                published.push(a.id);
                notify.push((m.clone(), admin::announced(&m, &a, &live)));
            }
        }
        db::next_due(c, now)
    });
    let mut next = match res {
        Ok(n) => n.unwrap_or(i64::MAX),
        Err(e) => {
            eprintln!("schedule: {e}");
            now + RETRY
        }
    };
    if retry {
        next = next.min(now + RETRY);
    }
    st.schedule.next.store(next, Ordering::SeqCst);
    if !published.is_empty() {
        st.pages.clear();
    }
    for (m, urls) in notify {
        st.indexnow.submit(&m, urls);
    }
    published
}

/// The task: sleeps until the earliest scheduled article (at most [`IDLE`]) or until one is
/// scheduled, then publishes what is due.
pub fn spawn(st: Shared) {
    tokio::spawn(async move {
        loop {
            let st2 = st.clone();
            let _ = tokio::task::spawn_blocking(move || run(&st2, now())).await;
            // to the second the next one is due
            let next = st.schedule.next.load(Ordering::SeqCst);
            let wait = u64::try_from(next)
                .ok()
                .and_then(|at| UNIX_EPOCH.checked_add(Duration::from_secs(at)))
                .map_or(IDLE, |at| at.duration_since(SystemTime::now()).unwrap_or_default().min(IDLE));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = st.schedule.wake.notified() => {}
            }
        }
    });
}
