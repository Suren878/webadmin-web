// Server-only content store. Source of truth: content/<lang>/<type>/<slug>.md
// with YAML front matter. English is written by hand; other languages are
// produced by `npm run translate`. Nothing here is shipped to the browser.
import { parse as parseYaml } from 'yaml';
import { Marked } from 'marked';
import { isPublished } from './published.js';

const files = import.meta.glob('/content/*/*/*.md', { eager: true, query: '?raw', import: 'default' });
const marked = new Marked({ gfm: true });

/** @typedef {{ lang: string, type: 'tools' | 'guides', slug: string, meta: Record<string, any>, html: string }} Page */

/** @type {Map<string, Page>} key: `${lang}/${type}/${slug}` */
const PAGES = new Map();

for (const [path, raw] of Object.entries(files)) {
	const [, , lang, type, file] = path.split('/');
	const slug = file.replace(/\.md$/, '');
	if (!isPublished(lang, `${type}/${file}`, String(raw))) continue;
	const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/.exec(String(raw));
	const meta = m ? parseYaml(m[1]) ?? {} : {};
	const body = m ? m[2] : String(raw);
	PAGES.set(`${lang}/${type}/${slug}`, {
		lang,
		type: /** @type {any} */ (type),
		slug,
		meta,
		html: /** @type {string} */ (marked.parse(body))
	});
}

/** @returns {Page | null} */
export function getPage(lang, type, slug) {
	return PAGES.get(`${lang}/${type}/${slug}`) ?? null;
}

/** Languages a page exists in. */
export function pageLangs(type, slug) {
	const out = [];
	for (const p of PAGES.values()) if (p.type === type && p.slug === slug) out.push(p.lang);
	return out;
}

/** All pages of a type in a language, newest first for guides. */
export function listPages(lang, type) {
	const out = [...PAGES.values()].filter((p) => p.lang === lang && p.type === type);
	return out.sort((a, b) => String(b.meta.date ?? '').localeCompare(String(a.meta.date ?? '')));
}

/** Every page in every language (used by the sitemap and the admin index). */
export function allPages() {
	return [...PAGES.values()];
}
