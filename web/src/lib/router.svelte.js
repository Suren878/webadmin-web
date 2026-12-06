// The page's own addresses (no reloads): /, /traffic/1/pdf, /articles/1/pdf/12, /seo/1/pdf.
// /settings is not a page but a dialog over the current one (`overlays.settings`).

export const route = $state({ path: location.pathname, search: location.search });

/** Addresses that open something over the page instead of leaving it: `/settings#google` → `settings('google')`. */
export const overlays = { settings: /** @type {((part: string) => void) | null} */ (null) };

/** Pages that would lose something if left (unsaved edits): each says whether it would. */
const guards = new Set();
/** @param {() => boolean} wouldLose @returns {() => void} the guard's removal */
export function beforeLeave(wouldLose) {
	guards.add(wouldLose);
	return () => guards.delete(wouldLose);
}
/** Whether leaving for `path` is all right (asked only when a page would lose something). */
function mayLeave(path) {
	if (path === route.path || ![...guards].some((g) => g())) return true;
	return confirm('Есть несохранённые изменения. Уйти без сохранения?');
}

/** @param {string} url @param {{ replace?: boolean }} [o] */
export function go(url, { replace = false } = {}) {
	const u = new URL(url, location.href);
	if (u.origin !== location.origin) {
		location.href = url;
		return;
	}
	if (u.pathname === '/settings' && overlays.settings) {
		overlays.settings(u.hash.slice(1));
		return;
	}
	if (u.pathname + u.search === location.pathname + location.search) {
		// the same page: only its anchor
		if (u.hash) document.getElementById(u.hash.slice(1))?.scrollIntoView({ behavior: 'smooth', block: 'start' });
		return;
	}
	if (!mayLeave(u.pathname)) return;
	history[replace ? 'replaceState' : 'pushState'](null, '', u.pathname + u.search + u.hash);
	route.path = u.pathname;
	route.search = u.search;
	if (!replace) {
		// the content scrolls inside its sheet on a computer, the page itself on a phone
		document.querySelector('.sheet-scroll')?.scrollTo(0, 0);
		window.scrollTo(0, 0);
	}
}

/** Changes the query (`null` removes a key) without a new history entry. */
export function setQuery(changes, { replace = true } = {}) {
	const q = new URLSearchParams(route.search);
	for (const [k, v] of Object.entries(changes)) {
		if (v === null || v === undefined || v === '') q.delete(k);
		else q.set(k, String(v));
	}
	const s = q.toString();
	go(route.path + (s ? '?' + s : ''), { replace });
}

export function query() {
	return new URLSearchParams(route.search);
}

window.addEventListener('popstate', () => {
	if (!mayLeave(location.pathname)) {
		// stay: the address goes back to the page
		history.pushState(null, '', route.path + route.search);
		return;
	}
	route.path = location.pathname;
	route.search = location.search;
});

// links inside the page move without reloading
document.addEventListener('click', (e) => {
	if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
	const a = /** @type {HTMLElement} */ (e.target).closest?.('a[href]');
	if (!(a instanceof HTMLAnchorElement) || a.target || a.hasAttribute('download')) return;
	const href = a.getAttribute('href') || '';
	if (!href.startsWith('/') || href.startsWith('//') || href.startsWith('/api/')) return;
	e.preventDefault();
	go(href);
});
