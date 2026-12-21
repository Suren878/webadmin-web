// What the whole page shares: who is signed in, the servers with their sites, a message.
import { api } from './api.js';
import { saved } from './saved.js';
import { softly } from './motion.js';

export const app = $state({
	/** null: not known yet */
	signedIn: /** @type {boolean | null} */ (null),
	auth: /** @type {any} */ (null),
	servers: /** @type {any[] | null} */ (null),
	/** the last SEO check of each site, in short */
	seo: /** @type {any[]} */ ([]),
	/** Google Search Console: the account, its properties, each connected site (null: not asked yet) */
	gsc: /** @type {any} */ (null),
	/** the admin's own updates from git, for admins (`/api/update`; null: not asked yet) */
	update: /** @type {any} */ (null),
	/** the sites' releases from git, for admins (`/api/site-updates`: one per connected site; null: not asked yet) */
	siteUpdates: /** @type {any[] | null} */ (null),
	/** visitors on each site now, by site key */
	live: /** @type {Record<string, number>} */ ({}),
	sitesError: '',
	toast: /** @type {{ text: string, kind: string } | null} */ (null),
	/** requests in flight (the loading bar) */
	busy: 0,
	/** a weighty action waits for the passkey (`ConfirmKey.svelte`): how to let it go on or stop it */
	confirming: /** @type {{ resolve: () => void, reject: () => void } | null} */ (null),
	/** the settings dialog: null closed, else its tab ('' — the last one opened; 'servers', 'google', 'people', 'ai', 'updates', 'keys') */
	settings: /** @type {string | null} */ (null),
	/** the open page's own name, for the breadcrumbs (an article's title) */
	title: '',
	/** the system's own choice, kept current */
	systemDark: typeof matchMedia === 'function' ? !matchMedia('(prefers-color-scheme: light)').matches : true,
	theme: saved.get('theme') || ''
});

/** The roles of the people in the admin. */
export const ROLE = /** @type {Record<string, string>} */ ({ admin: 'Админ', manager: 'Менеджер' });

/** An admin (servers, Google, people) — or a manager, who works with the sites only. */
export const isAdmin = () => app.auth?.role === 'admin';

let toastTimer = 0;
/** @param {string} text @param {'ok' | 'error' | ''} [kind] */
export function toast(text, kind = 'ok') {
	app.toast = { text, kind };
	clearTimeout(toastTimer);
	toastTimer = setTimeout(() => (app.toast = null), kind === 'error' ? 6000 : 2600);
}

export async function loadAuth() {
	try {
		app.auth = await api('/auth/state');
		app.signedIn = !!app.auth.signedIn;
	} catch {
		app.signedIn = false;
	}
}

export async function loadSites() {
	try {
		const v = await api('/sites');
		app.servers = v.servers;
		app.sitesError = '';
	} catch (e) {
		app.sitesError = e.message;
		app.servers ??= [];
	}
}

export async function loadSeo() {
	try {
		app.seo = (await api('/seo', { quiet: true })).reports ?? [];
	} catch {
		/* not signed in or no servers */
	}
}

export async function loadGsc() {
	try {
		app.gsc = await api('/gsc', { quiet: true });
	} catch {
		/* not signed in */
	}
}

/**
 * The updates from git (admins only): the admin's own (the repository, the updater, a new
 * version) and each connected site's (`siteUpdates`), which the bell tells of.
 */
export async function loadUpdate() {
	if (!isAdmin()) return;
	await Promise.all([
		api('/update', { quiet: true }).then(
			(v) => (app.update = v),
			() => {
				/* not signed in, or an admin from before the updates */
			}
		),
		loadSiteUpdates()
	]);
}

/** Each connected site's releases from git (admins only). */
export async function loadSiteUpdates() {
	if (!isAdmin()) return;
	try {
		app.siteUpdates = (await api('/site-updates', { quiet: true })).items ?? [];
	} catch {
		/* not signed in, or an admin from before the sites' releases */
	}
}

/**
 * What the bell says of the sites' releases: a new version of a site (`fresh`), or its last
 * install or check that failed (`failed`). `name`: the site's name, or its address.
 * @returns {{ key: string, name: string, item: any, fresh: boolean, failed: boolean }[]}
 */
export function siteReleases(items = app.siteUpdates) {
	const out = [];
	for (const s of items ?? []) {
		const busy = s.pending || s.job?.phase === 'running';
		const site = allSites().find((x) => String(x.serverId) === String(s.server) && x.id === s.site);
		const name = site?.name || s.origin?.replace(/^https?:\/\//, '') || s.site;
		const fresh = !busy && !s.error && s.behind > 0 && !!s.latest && s.latest !== s.current;
		const failed = !busy && s.job?.phase === 'failed';
		if (fresh || failed) out.push({ key: `${s.server}/${s.site}`, name, item: s, fresh, failed });
	}
	return out;
}

/** The updater's last check is of the source given now (the address, branch and way to follow it). */
export function updateChecked(up = app.update) {
	const st = up?.state;
	return !!up?.repo && st?.url === up.repo.url && st?.branch === up.repo.branch && (st?.track ?? 'branch') === (up.track ?? 'branch');
}

/**
 * A newer version of the admin that an admin can put in now: `{commit, label, setup}` (`label`:
 * the release, `v1.3.0`, or the commit), or null — none, not checked, or an update under way.
 */
export function newAdminVersion(up = app.update) {
	const st = up?.state;
	if (!isAdmin() || !updateChecked(up) || !up.updater?.alive || up.pending) return null;
	if (!(st.behind > 0) || !st.latest?.commit || st.job?.phase === 'running' || st.error) return null;
	// a release older than the one the admin is (made on another line) is not an update
	if (st.release?.newer === false) return null;
	return { commit: st.latest.commit, label: st.release?.tag ?? st.latest.commit.slice(0, 7), setup: st.setup ?? [] };
}

/** Who is on each site now (a short report of the last 5 minutes per site). */
export async function loadLive() {
	const now = Math.floor(Date.now() / 1000);
	await Promise.all(
		allSites().map(async (s) => {
			try {
				const p = new URLSearchParams({ site: s.id, from: String(now - 300), to: String(now + 60), parts: 'live' });
				const v = await api(`/s/${s.serverId}/stats?${p}`, { quiet: true });
				app.live[s.key] = v.live?.visitors ?? 0;
			} catch {
				// the server does not answer: no badge, not the last number it gave
				delete app.live[s.key];
			}
		})
	);
}

/**
 * The languages of a site that some articles have no up-to-date text in, the most first: a
 * language just added lacks every article. `missing` is what `lacking=<code>` lists: articles
 * without the text (`absent`) and with one older than the original (`stale`).
 * @returns {{ code: string, name: string, missing: number, absent: number, stale: number }[]}
 */
export function untranslated(site) {
	const langs = site?.raw?.langs ?? {};
	const m = site?.manifest;
	const total = langs[m?.defaultLang]?.present ?? 0;
	return (m?.languages ?? [])
		.filter((l) => l.code !== m.defaultLang)
		.map((l) => {
			const present = Math.min(total, langs[l.code]?.present ?? 0);
			// a server from before `fresh` counts every text as up to date
			const fresh = Math.min(present, langs[l.code]?.fresh ?? present);
			return { code: l.code, name: l.name || l.code, missing: total - fresh, absent: total - present, stale: present - fresh };
		})
		.filter((l) => l.missing > 0)
		.sort((a, b) => b.missing - a.missing || a.code.localeCompare(b.code));
}

/**
 * Every site of every server, flat: `key` is `<server>/<site>` as in the page's addresses.
 * @returns {{ key: string, serverId: number, server: any, id: string, name: string, host: string, base: string, origin: string, manifest: any, raw: any }[]}
 */
export function allSites() {
	const out = [];
	for (const s of app.servers ?? []) {
		for (const site of s.sites ?? []) {
			const m = site.manifest;
			const id = m?.id ?? site.host ?? 'site';
			out.push({
				key: `${s.id}/${id}`,
				serverId: s.id,
				server: s,
				id,
				name: m?.name || site.host || id,
				host: site.host || (m?.origin ? new URL(m.origin).host : ''),
				base: site.base,
				origin: m?.origin ?? site.base,
				manifest: m,
				raw: site
			});
		}
	}
	return out;
}

export function findSite(serverId, id) {
	return allSites().find((s) => String(s.serverId) === String(serverId) && s.id === id) ?? null;
}

/** The site last looked at (kept in this browser), else the first. */
export function currentSiteKey() {
	const k = saved.get('site');
	if (k && allSites().some((s) => s.key === k)) return k;
	return allSites()[0]?.key ?? '';
}

export function rememberSite(key) {
	saved.set('site', key);
}

export function setTheme(t) {
	app.theme = t;
	if (t) saved.set('theme', t);
	else saved.remove('theme');
	softly(applyTheme);
}

export function applyTheme() {
	app.systemDark = !matchMedia('(prefers-color-scheme: light)').matches;
	const t = app.theme || (app.systemDark ? 'dark' : 'light');
	document.documentElement.dataset.theme = t;
}
