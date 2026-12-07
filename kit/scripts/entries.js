// Node-side list of every URL to prerender: each page × each language it exists in.
// The site's vite.config.js passes its site.config.js (page types and their addresses).
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';

// same rule as src/server/published.js: a translation is live only once verify accepted it
function publishedCheck(root, def) {
	const lockPath = path.join(root, 'translations.lock.json');
	const lock = fs.existsSync(lockPath) ? JSON.parse(fs.readFileSync(lockPath, 'utf8')) : {};
	const sha = (t) => crypto.createHash('sha256').update(t).digest('hex').slice(0, 16);
	return (lang, key, file) => lang === def || lock[`${lang}/${key}`]?.target === sha(fs.readFileSync(file, 'utf8'));
}

export function prerenderEntries(site, root = process.cwd()) {
	const def = site.defaultLang ?? 'en';
	const msgDir = path.join(root, 'messages');
	const contentDir = path.join(root, 'content');
	const published = publishedCheck(root, def);
	const langs = fs.existsSync(msgDir)
		? fs.readdirSync(msgDir).filter((f) => f.endsWith('.json')).map((f) => f.slice(0, -5)).filter((l) => published(l, 'messages', path.join(msgDir, `${l}.json`)))
		: [def];
	const out = ['/lang.js'];
	for (const lang of langs) {
		const pre = lang === def ? '' : `/${lang}`;
		out.push(`${pre}/`);
		for (const [type, conf] of Object.entries(site.types ?? {})) {
			if (conf.section === 'articles') continue; // in SQLite, served by the Rust server
			const dir = path.join(contentDir, lang, type);
			if (!fs.existsSync(dir)) continue;
			const slugs = fs
				.readdirSync(dir)
				.filter((f) => f.endsWith('.md') && published(lang, `${type}/${f}`, path.join(dir, f)))
				.map((f) => f.slice(0, -3));
			if (conf.index && slugs.length) out.push(`${pre}${conf.index}`);
			// `home`: the slug whose page is the home page, listed above
			for (const slug of slugs) if (slug !== conf.home) out.push(`${pre}${conf.route.replace('{slug}', slug)}`);
		}
	}
	// one article page and one list page per language, filled by the server for every article
	if (Object.values(site.types ?? {}).some((c) => c.section === 'articles')) {
		for (const lang of langs) out.push(`${lang === def ? '' : `/${lang}`}/_shell/article/`, `${lang === def ? '' : `/${lang}`}/_shell/list/`);
	}
	// the page the server answers a missing address with, in the language of the address
	for (const lang of langs) out.push(`${lang === def ? '' : `/${lang}`}/_shell/404/`);
	return out;
}

/**
 * prerender.handleHttpError for a site: links to articles and their list pages are served by the
 * Rust server, not by this build, and links inside shells are still tokens (`@@items.href@@`);
 * any other broken link fails the build.
 */
export function prerenderErrors(site) {
	const quote = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
	const served = Object.values(site.types ?? {})
		.filter((c) => c.section === 'articles')
		.flatMap((c) => [c.index, c.route])
		.filter(Boolean)
		.map((p) => new RegExp(`^(/[a-z]{2}(-[a-z]+)?)?${quote(p).replace('\\{slug\\}', '[^/]+')}(page/\\d+/)?$`));
	return ({ path, message }) => {
		if (/@@|%40%40/.test(path) || served.some((r) => r.test(path))) return;
		throw new Error(message);
	};
}
