// GET for the site's src/routes/llms.txt/+server.js: what the site is, in plain words for AI
// assistants and answer engines, with its pages, their questions and its languages. The site says
// what it is in site.config.js (`about`: a paragraph and key facts), else its home page's
// description stands for it. Articles live in SQLite and are in the sitemap instead.
import { SITE, articleType } from '../site.js';
import { DEFAULT_LOCALE, localePath } from '../locales.js';
import { allPages } from '../server/content.js';
import { routeOf } from '../server/sitemap.js';
import { LIVE_LOCALES, messagesFor } from '../server/i18n.js';

export function GET() {
	const en = messagesFor(DEFAULT_LOCALE);
	const url = (lang, route) => `${SITE.origin}${localePath(lang, route)}`;
	const pages = allPages().filter((p) => p.lang === DEFAULT_LOCALE && SITE.types?.[p.type]?.section !== 'articles');
	const home = pages.find((p) => routeOf(p.type, p.slug) === '/');
	const summary = SITE.about?.summary ?? home?.meta.description ?? en.meta?.homeDescription ?? '';
	const facts = SITE.about?.facts ?? [];
	const name = (p) => p.meta.nav ?? p.meta.h1 ?? p.meta.title ?? p.slug;
	// the questions of the pages, and the home page's own from the messages (faq.q1, faq.a1…)
	const faq = [...pages.flatMap((p) => p.meta.faq ?? [])];
	for (let n = 1; en.faq?.[`q${n}`]; n++) faq.push({ q: en.faq[`q${n}`], a: String(en.faq[`a${n}`] ?? '').replace('{mb}', String(SITE.maxFileMb ?? '')) });
	const articles = articleType();
	const lines = [
		`# ${SITE.name}`,
		'',
		`> ${summary}`,
		...(facts.length ? ['', 'Key facts:', ...facts.map((f) => `- ${f}`)] : []),
		'',
		'## Pages',
		'',
		...pages.filter((p) => p !== home).map((p) => `- [${name(p)}](${url(DEFAULT_LOCALE, routeOf(p.type, p.slug))}): ${p.meta.description ?? ''}`),
		...(faq.length ? ['', '## Frequently asked questions', '', ...faq.map((f) => `- **${f.q}** ${f.a}`)] : []),
		'',
		'## Languages',
		'',
		...LIVE_LOCALES.map((l) => `- [${l.name}](${url(l.code, '/')})`),
		'',
		'## Optional',
		'',
		...(articles?.index ? [`- [${en.nav?.articles ?? 'Articles'}](${url(DEFAULT_LOCALE, articles.index)})`] : []),
		`- [Sitemap](${SITE.origin}/sitemap.xml)`,
		''
	];
	return new Response(lines.join('\n'), { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
}
