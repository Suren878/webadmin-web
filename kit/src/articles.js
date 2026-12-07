// Articles are served by the Rust server from SQLite; static pages that list a few of them
// (home, a tool's own page) ask it in the browser. Nothing comes back in `vite dev` without
// the server, and a page simply shows no list then.

/** @returns {Promise<{ href: string, title: string, description: string, date: string, tool: string }[]>} */
export async function latestArticles({ type, lang, tool = '', limit = 6 }) {
	const q = new URLSearchParams({ type, lang, limit: String(limit) });
	if (tool) q.set('tool', tool);
	try {
		const res = await fetch(`/_api/articles?${q}`);
		if (!res.ok) return [];
		const items = await res.json();
		return Array.isArray(items) ? items : [];
	} catch {
		return [];
	}
}
