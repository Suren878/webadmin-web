// One list of every static page and its language versions, shared by the sitemap and the
// site manifest. Articles live in SQLite and the Rust server lists them itself. Page types, their addresses and list pages come from site.config.js (`types`).
import { SITE } from '../site.js';
import { allPages } from './content.js';
import { LIVE_LOCALES } from './i18n.js';
import { localePath, DEFAULT_LOCALE } from '../locales.js';

/**
 * Language-free address of a content page: `/guides/{slug}/` → `/guides/compress-pdf/`. A type's
 * `home` names the slug whose page is the site's home page (`/`), when the home page is a content file.
 */
export const routeOf = (type, slug) => (SITE.types?.[type]?.home === slug ? '/' : (SITE.types?.[type]?.route ?? `/${type}/{slug}/`).replace('{slug}', slug));

export function siteIndex() {
	const live = LIVE_LOCALES.map((l) => l.code);
	const pages = [{ id: 'home', type: 'home', slug: '', tool: null, title: 'Home', route: '/', langs: live }];

	const groups = new Map();
	for (const p of allPages()) {
		if (SITE.types?.[p.type]?.section === 'articles') continue; // in SQLite, the server lists them
		const key = `${p.type}/${p.slug}`;
		if (!groups.has(key)) groups.set(key, { type: p.type, slug: p.slug, langs: [], meta: {} });
		const g = groups.get(key);
		if (live.includes(p.lang)) g.langs.push(p.lang);
		if (p.lang === DEFAULT_LOCALE || !g.meta.title) g.meta = p.meta;
	}
	/** list pages (`/guides/`) exist in every language that has at least one page of their type */
	const listed = new Map();
	for (const g of groups.values()) {
		if (!g.langs.length) continue;
		const index = SITE.types?.[g.type]?.index;
		if (index) {
			if (!listed.has(g.type)) listed.set(g.type, new Set());
			g.langs.forEach((l) => listed.get(g.type).add(l));
		}
		const route = routeOf(g.type, g.slug);
		if (route === '/') {
			// the home page's own content file: it decides which languages the home page is in
			Object.assign(pages[0], { tool: g.meta.tool ?? null, langs: g.langs.sort((a, b) => live.indexOf(a) - live.indexOf(b)), updated: g.meta.updated ?? null });
			continue;
		}
		pages.push({
			id: `${g.type}:${g.slug}`,
			type: g.type,
			slug: g.slug,
			tool: g.meta.tool ?? null,
			title: g.meta.h1 ?? g.meta.title ?? g.slug,
			route,
			langs: g.langs.sort((a, b) => live.indexOf(a) - live.indexOf(b)),
			date: g.meta.date ?? null,
			updated: g.meta.updated ?? g.meta.date ?? null
		});
	}
	for (const [type, langs] of listed) {
		const conf = SITE.types[type];
		pages.push({ id: type, type: 'index', slug: type, tool: null, title: conf.title ?? type, route: conf.index, langs: [...langs] });
	}

	return pages.map((p) => ({ ...p, paths: Object.fromEntries(p.langs.map((l) => [l, localePath(l, p.route)])) }));
}
