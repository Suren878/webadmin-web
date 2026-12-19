// The visit counter's part in the browser, served by the site server itself at /api/e.js, so
// the two always agree. A page needs one tag and nothing else:
//
//   <script defer src="/api/e.js"></script>
//
// It counts page views (also in single-page apps, and a page brought back by the browser's Back
// button), time on the page, scroll depth, links that lead away and how fast the page was (Core
// Web Vitals). A page the browser prerendered is counted when it is shown, if it is. Actions are sent with
// `siteStats.event('download', 'compress')` or, without any script, by an attribute:
// `<button data-event="download" data-event-detail="compress">`. A page that may call before
// the script arrives keeps a queue: `(window.siteStats ||= { q: [] }).q.push([name, detail])`
// (the kit's analytics.js does this).
//
// No cookies, no other address contacted. The server gets the page's path (without the query),
// the site the reader came from, the screen width, the utm_* parameters of the landing address,
// and when a page is left, how long it was in front of the reader and how far they scrolled.
// Events carry only what happened and which tool: never file names, sizes or contents.
//
// To tell new visitors from returning ones, the browser keeps a random number in local storage
// (`_v`), replaced after 13 months (Safari erases it sooner: after 7 days without a visit); the
// server stores only its hash and counts with it, it is never joined with anything else. Without
// storage, visitors are counted anew each day.
// Opening any page with `#no-stats` stops counting this browser (`#stats` counts it again).
(() => {
'use strict';
if (window.siteStats?.event && !window.siteStats.q) return; // loaded twice

const ENDPOINT = '/api/e';
const NUMBER_DAYS = 395;

/** @type {boolean | null} */
let off = null;
/** The page being read: its path, seconds already reported, since when it is in view, scroll. */
let page = /** @type {{ u: string, since: number | null, active: number, scroll: number, sent: number } | null} */ (null);
let first = true;
let listening = false;

function disabled() {
	if (off !== null) return off;
	let flag = false;
	try {
		if (location.hash === '#no-stats') {
			localStorage.setItem('no-stats', '1');
			localStorage.removeItem('_v');
		}
		if (location.hash === '#stats') localStorage.removeItem('no-stats');
		flag = localStorage.getItem('no-stats') === '1';
	} catch {
		/* storage blocked: count */
	}
	return (off = flag || navigator.webdriver === true);
}

/** @type {string | null} */
let number = null;

/** The visitor's random number, made on the first visit and replaced after 13 months. */
function visitorNumber() {
	if (number !== null) return number;
	number = '';
	try {
		const saved = JSON.parse(localStorage.getItem('_v') || 'null');
		if (saved?.id && Date.now() - saved.t < NUMBER_DAYS * 86400000) return (number = saved.id);
		const bytes = crypto.getRandomValues(new Uint8Array(12));
		const id = Array.from(bytes, (b) => b.toString(36).padStart(2, '0')).join('');
		localStorage.setItem('_v', JSON.stringify({ id, t: Date.now() }));
		number = id;
	} catch {
		/* storage blocked: counted by day */
	}
	return number;
}

/** @param {Record<string, unknown>} data */
function send(data) {
	try {
		const v = visitorNumber();
		if (v) data.v = v;
		const body = JSON.stringify(data);
		if (navigator.sendBeacon?.(ENDPOINT, body)) return;
		fetch(ENDPOINT, { method: 'POST', body, keepalive: true, credentials: 'omit' }).catch(() => {});
	} catch {
		/* analytics must never break the page */
	}
}

function utm() {
	const q = new URLSearchParams(location.search);
	const out = new URLSearchParams();
	for (const k of ['utm_source', 'utm_medium', 'utm_campaign']) {
		const v = q.get(k);
		if (v) out.set(k, v.slice(0, 100));
	}
	return out.toString();
}

function scrolled() {
	const d = document.documentElement;
	const h = Math.max(d.scrollHeight, document.body?.scrollHeight ?? 0);
	if (!page || h <= 0) return;
	const pct = Math.min(100, Math.round(((window.scrollY + window.innerHeight) / h) * 100));
	if (pct > page.scroll) page.scroll = pct;
}

/** Reports the time the current page was in view since the last report. */
function leave() {
	if (!page) return;
	const now = performance.now();
	if (page.since !== null) {
		page.active += now - page.since;
		page.since = document.visibilityState === 'visible' ? now : null;
	}
	const s = Math.round(page.active / 1000);
	if (s > 0 || page.scroll > page.sent) send({ t: 'x', u: page.u, s, y: page.scroll });
	page.active -= s * 1000;
	page.sent = page.scroll;
}

// ---------------------------------------------------------------- how fast the page was

/** What the browser measured of this page load; sent once, when the page is first hidden. */
let vitals = /** @type {{ u: string, sent: boolean, lcp?: number, inp?: number, cls?: number, fcp?: number, ttfb?: number } | null} */ (null);

/** @param {string} type @param {(entries: any[]) => void} cb @param {object} [opts] */
function observe(type, cb, opts = {}) {
	try {
		if (!PerformanceObserver.supportedEntryTypes?.includes(type)) return;
		new PerformanceObserver((list) => cb(list.getEntries())).observe({ type, buffered: true, ...opts });
	} catch {
		/* an older browser: not measured */
	}
}

/** Starts measuring the page load: from the first page view on. */
function measure() {
	if (vitals || typeof PerformanceObserver === 'undefined') return;
	const v = (vitals = { u: location.pathname, sent: false });
	const nav = /** @type {any} */ (performance.getEntriesByType?.('navigation')?.[0]);
	// a page opened from the browser's prerender counts from when it was shown
	const shown = nav?.activationStart || 0;
	if (nav) v.ttfb = Math.max(0, nav.responseStart - shown);
	observe('paint', (es) => {
		for (const e of es) if (e.name === 'first-contentful-paint') v.fcp = Math.max(0, e.startTime - shown);
	});
	observe('largest-contentful-paint', (es) => {
		const e = es[es.length - 1];
		if (e) v.lcp = Math.max(0, e.startTime - shown);
	});
	// CLS: the largest burst of shifts not caused by the reader (less than 1 s apart, up to 5 s)
	let burst = 0;
	let first = 0;
	let last = 0;
	observe('layout-shift', (es) => {
		for (const e of es) {
			if (e.hadRecentInput) continue;
			if (burst && e.startTime - last < 1000 && e.startTime - first < 5000) burst += e.value;
			else {
				burst = e.value;
				first = e.startTime;
			}
			last = e.startTime;
			v.cls = Math.max(v.cls ?? 0, burst);
		}
	});
	// INP: the slowest response to a tap, click or key (one in 50 is let off, as browsers do)
	/** @type {Map<number, number>} */
	const slow = new Map();
	const interactions = (/** @type {any[]} */ es) => {
		for (const e of es) {
			if (!e.interactionId) continue;
			slow.set(e.interactionId, Math.max(slow.get(e.interactionId) ?? 0, e.duration));
			if (slow.size > 300) slow.delete(slow.keys().next().value);
		}
		const d = [...slow.values()].sort((a, b) => b - a);
		if (d.length) v.inp = d[Math.min(d.length - 1, Math.floor(slow.size / 50))];
	};
	observe('event', interactions, { durationThreshold: 40 });
	observe('first-input', interactions);
}

function sendVitals() {
	const v = vitals;
	if (!v || v.sent || (v.lcp == null && v.fcp == null && v.ttfb == null)) return;
	v.sent = true;
	const ms = (/** @type {number | undefined} */ x) => (x == null ? undefined : Math.round(x));
	/** @type {Record<string, unknown>} */
	const data = { t: 'v', u: v.u, lcp: ms(v.lcp), inp: ms(v.inp), cls: v.cls == null ? undefined : Math.round(v.cls * 10000) / 10000, fcp: ms(v.fcp), ttfb: ms(v.ttfb), w: screen.width };
	if (navigator.maxTouchPoints > 1) data.m = 1;
	send(data);
}

function listen() {
	if (listening) return;
	listening = true;
	document.addEventListener('visibilitychange', () => {
		if (document.visibilityState === 'hidden') sendVitals();
		if (!page) return;
		if (document.visibilityState === 'hidden') leave();
		else page.since = performance.now();
	});
	window.addEventListener('pagehide', () => {
		sendVitals();
		leave();
	});
	// the page brought back from the back/forward cache: a page view again (in the same page load)
	window.addEventListener('pageshow', (e) => {
		if (!e.persisted) return;
		page = null;
		trackPageview();
	});
	let ticking = false;
	window.addEventListener(
		'scroll',
		() => {
			if (ticking) return;
			ticking = true;
			requestAnimationFrame(() => {
				ticking = false;
				scrolled();
			});
		},
		{ passive: true }
	);
	// links to other sites
	document.addEventListener(
		'click',
		(e) => {
			const el = /** @type {HTMLElement | null} */ (e.target);
			// <button data-event="signup" data-event-detail="pro">: an event without any script
			const named = el?.closest?.('[data-event]');
			if (named) trackEvent(named.getAttribute('data-event') || '', named.getAttribute('data-event-detail') || '');
			const a = el?.closest?.('a[href]');
			if (!(a instanceof HTMLAnchorElement)) return;
			try {
				const url = new URL(a.href, location.href);
				if ((url.protocol === 'http:' || url.protocol === 'https:') && url.hostname !== location.hostname) {
					send({ t: 'e', u: location.pathname, n: 'outbound', d: url.hostname });
				}
			} catch {
				/* not a link we can read */
			}
		},
		{ capture: true }
	);
}

/** A page view: on load and after each navigation to another path. */
function trackPageview() {
	if (disabled()) return;
	const u = location.pathname;
	if (page?.u === u) return;
	measure();
	leave();
	listen();
	/** @type {Record<string, unknown>} */
	const data = { t: 'p', u, w: screen.width };
	if (navigator.maxTouchPoints > 1) data.m = 1;
	if (first) {
		first = false;
		if (document.referrer) data.r = document.referrer;
		const q = utm();
		if (q) data.q = q;
	} else {
		// not a new page load: the server keeps it in the visit the page was opened in
		data.c = 1;
	}
	send(data);
	page = { u, since: document.visibilityState === 'visible' ? performance.now() : null, active: 0, scroll: 0, sent: 0 };
	requestAnimationFrame(scrolled);
}

/**
 * An action of the reader: one of the events the site names in its settings (`stats`), else the
 * server drops it.
 * @param {string} name
 * @param {string} [detail] which tool, which plan: never anything about the reader or a file
 */
function trackEvent(name, detail = '') {
	if (disabled() || !name) return;
	send({ t: 'e', u: location.pathname, n: String(name), d: String(detail ?? '').slice(0, 100) });
}

/**
 * Runs `fn` now, or when a page the browser prerendered (before the reader asked for it) is
 * shown; never, if it is not.
 * @param {() => void} fn
 */
function shown(fn) {
	if (/** @type {any} */ (document).prerendering) document.addEventListener('prerenderingchange', fn, { once: true });
	else fn();
}

// Pages that change the address without loading (single-page apps): a page view after each.
const later = () => setTimeout(() => shown(trackPageview), 0);
for (const m of ['pushState', 'replaceState']) {
	const was = history[m];
	history[m] = function () {
		const r = was.apply(this, arguments);
		later();
		return r;
	};
}
window.addEventListener('popstate', later);

// What the page asked for before this script arrived, then the page view itself.
const waiting = window.siteStats?.q ?? [];
window.siteStats = {
	event: (/** @type {string} */ name, /** @type {string} */ detail) => shown(() => trackEvent(name, detail)),
	page: () => shown(trackPageview)
};
shown(() => {
	trackPageview();
	for (const [name, detail] of waiting) trackEvent(name, detail);
});
})();
