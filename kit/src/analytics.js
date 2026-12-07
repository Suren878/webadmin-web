// Visits and events are counted by the site's own server. Its script (/api/e.js, put on every
// page by <Analytics />) does the counting; this module is the door to it for the site's code.
// What is counted and what is never sent is described in that script
// (site-server/src/stats/client.js in the platform's repository).

/** The script's API, or a queue it empties when it arrives. */
function stats() {
	if (typeof window === 'undefined') return null;
	return (window.siteStats ??= { q: [] });
}

/**
 * An action of the reader. Only the events the site names in `stats` of its site.config.js are
 * counted (the common ones without it: `file`, `tool_run`, `download`, `language`).
 * @param {string} name
 * @param {string} [detail] the tool id, or the language chosen
 */
export function trackEvent(name, detail = '') {
	const s = stats();
	if (!s) return;
	if (s.event) s.event(name, detail);
	else s.q.push([name, String(detail).slice(0, 100)]);
}

/** A page view after a navigation; the first one the script sends itself. */
export function trackPageview() {
	stats()?.page?.();
}
