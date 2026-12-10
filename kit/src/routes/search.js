// GET for the site's src/routes/_search.json/+server.js: the texts of the site's own pages (tool
// pages and other content pages) in every live language — name, title, description, lead, search
// phrases, headings, text and FAQ — for the site server's search (`/_api/search`), which adds the
// articles from SQLite itself. Not served publicly.
import { SITE } from '../site.js';
import { localePath } from '../locales.js';
import { LIVE_LOCALES } from '../server/i18n.js';
import { allPages } from '../server/content.js';
import { routeOf } from '../server/sitemap.js';

const ENTITIES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'", nbsp: ' ' };

/** Tags inside a sentence (bold, a link…): gone without a trace; any other tag parts words. */
const INLINE = /^\/?(a|abbr|b|cite|code|em|i|kbd|mark|q|s|small|span|strong|sub|sup|u)\b/i;

/** HTML (rendered Markdown) as plain text. */
const text = (html) =>
	String(html)
		.replace(/<([^>]*)>/g, (_, tag) => (INLINE.test(tag) ? '' : ' '))
		.replace(/&(#x[\da-f]+|#\d+|[a-z]+);/gi, (m, e) =>
			e[0] === '#' ? String.fromCodePoint(e[1] === 'x' || e[1] === 'X' ? parseInt(e.slice(2), 16) : Number(e.slice(1))) : (ENTITIES[e.toLowerCase()] ?? m)
		)
		.replace(/\s+/g, ' ')
		.trim();

/** Markdown of a FAQ answer as plain text: links keep their words, emphasis marks go. */
const plain = (md) =>
	String(md ?? '')
		.replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/[*_`~]+/g, '')
		.replace(/\s+/g, ' ')
		.trim();

const HEADING = /<h([2-6])\b[^>]*>([\s\S]*?)<\/h\1>/g;

export function searchIndex() {
	return function GET() {
		const live = new Set(LIVE_LOCALES.map((l) => l.code));
		const pages = [];
		for (const p of allPages()) {
			if (!live.has(p.lang) || SITE.types?.[p.type]?.section === 'articles') continue;
			const m = p.meta ?? {};
			pages.push({
				lang: p.lang,
				href: localePath(p.lang, routeOf(p.type, p.slug)),
				type: p.type,
				tool: m.tool ?? null,
				title: String(m.title ?? ''),
				h1: String(m.h1 ?? m.title ?? ''),
				description: String(m.description ?? ''),
				lead: String(m.lead ?? ''),
				keywords: String(m.keywords ?? ''),
				headings: [...p.html.matchAll(HEADING)].map((h) => text(h[2])).filter(Boolean),
				text: text(p.html.replace(HEADING, ' ').replaceAll('{{tool}}', ' ')),
				faq: (Array.isArray(m.faq) ? m.faq : []).map((x) => ({ q: plain(x?.q), a: plain(x?.a) })).filter((x) => x.q)
			});
		}
		return new Response(JSON.stringify({ pages }), { headers: { 'Content-Type': 'application/json' } });
	};
}
