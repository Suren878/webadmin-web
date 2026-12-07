// GET for the site's src/routes/sitemap.xml/+server.js: every page in every language,
// each with its language versions.
import { SITE } from '../site.js';
import { LOCALE_BY_CODE, DEFAULT_LOCALE } from '../locales.js';
import { siteIndex } from '../server/sitemap.js';

const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');

export function GET() {
	const urls = [];
	for (const p of siteIndex()) {
		const def = p.paths[DEFAULT_LOCALE];
		const alts = Object.entries(p.paths)
			.map(([l, href]) => `<xhtml:link rel="alternate" hreflang="${LOCALE_BY_CODE[l].hreflang}" href="${esc(SITE.origin + href)}"/>`)
			.concat(def ? [`<xhtml:link rel="alternate" hreflang="x-default" href="${esc(SITE.origin + def)}"/>`] : [])
			.join('');
		for (const href of Object.values(p.paths)) {
			urls.push(`<url><loc>${esc(SITE.origin + href)}</loc>${p.updated ? `<lastmod>${p.updated}</lastmod>` : ''}${alts}</url>`);
		}
	}
	const xml = `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n${urls.join('\n')}\n</urlset>\n`;
	return new Response(xml, { headers: { 'Content-Type': 'application/xml' } });
}
