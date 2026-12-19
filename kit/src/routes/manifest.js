// GET for the site's src/routes/_site.json/+server.js: what the Rust server needs to know about
// a build: its languages, article types and their addresses, tool pages (for `tool:` links in
// articles), the static pages (for the admin), the actions it counts (`stats` of its
// site.config.js: `{ goal, funnel: [...], events: { id: name | { en, ru } } }`), the pictures
// the articles' pages name: the one shared links show and the site's logo, the folders of the
// build whose files never change under one address (`immutable: ['/ocr/']`: a new version gets a
// new path), which the server lets browsers keep for a year, its IndexNow key (`indexNowKey`,
// also served at /<key>.txt), with which the server tells the search engines about the articles
// it publishes, edits and takes down, and `autoLinks`: the most links an article gets from the
// other articles' search phrases in its text (`true`: 3). Not served publicly.
import { SITE } from '../site.js';
import { DEFAULT_LOCALE } from '../locales.js';
import { LIVE_LOCALES } from '../server/i18n.js';
import { siteIndex } from '../server/sitemap.js';

/** @param {{ tools?: () => Record<string, { route: string, langs: string[] }> }} [opts] */
export function siteManifest({ tools = () => ({}) } = {}) {
	return function GET() {
		const articles = Object.entries(SITE.types ?? {})
			.filter(([, c]) => c.section === 'articles')
			.map(([type, c]) => [
				type,
				{ route: c.route, index: c.index, perPage: c.perPage ?? 20, title: typeof c.title === 'string' ? { [DEFAULT_LOCALE]: c.title } : (c.title ?? {}) }
			]);
		const body = {
			id: SITE.id,
			name: SITE.name,
			origin: SITE.origin,
			defaultLang: DEFAULT_LOCALE,
			languages: LIVE_LOCALES.map(({ code, name, hreflang, dir }) => ({ code, name, hreflang, dir })),
			articles: Object.fromEntries(articles),
			tools: tools(),
			pages: siteIndex().map(({ id, type, title, route, paths }) => ({ id, type, title, route, paths })),
			// what the site counts as its actions: the goal, the funnel's steps, the events' names
			...(SITE.stats ? { stats: SITE.stats } : {}),
			...(SITE.ogImage ? { ogImage: SITE.ogImage } : {}),
			...(SITE.logo ? { logo: SITE.logo } : {}),
			...(SITE.immutable?.length ? { immutable: SITE.immutable } : {}),
			// the person who writes the articles and the one who checks them (see ../site.js)
			...(SITE.author ? { author: SITE.author } : {}),
			...(SITE.reviewer ? { reviewer: SITE.reviewer } : {}),
			...(SITE.indexNowKey ? { indexNowKey: SITE.indexNowKey } : {}),
			...(SITE.autoLinks ? { autoLinks: SITE.autoLinks } : {})
		};
		return new Response(JSON.stringify(body), { headers: { 'Content-Type': 'application/json' } });
	};
}
