#!/usr/bin/env node
// Tells Bing, Yandex, Naver, Seznam and the other IndexNow engines about every page of a site.
// Run after each deploy:  npm run indexnow -- <site> [--local]
// The site needs `indexNowKey` in its site.config.js (32 hex characters); its build serves the key
// at /<key>.txt (src/routes/[key=indexnow].txt). The pages come from the live site's sitemap
// (/sitemap.xml is an index: the build's static pages plus the articles the server lists); with
// --local only from this build (build/sitemap-pages.xml).
import fs from 'node:fs';
import path from 'node:path';
import { loadSites } from './lib.mjs';

const args = process.argv.slice(2);
const local = args.includes('--local');
const names = args.filter((a) => !a.startsWith('--'));
const sites = (await loadSites(names)).filter((s) => s.config.indexNowKey);
if (!sites.length) {
	console.error(names.length ? `no such site with an indexNowKey: ${names.join(', ')}` : 'no site has an indexNowKey');
	process.exit(1);
}

const locs = (xml) => [...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1].replace(/&amp;/g, '&'));
async function fromSite(url, depth = 0) {
	const res = await fetch(url);
	if (!res.ok) throw new Error(`${url}: ${res.status} ${res.statusText}`);
	const xml = await res.text();
	// a sitemap index lists sitemaps; follow them (one level is all the server makes)
	if (/<sitemapindex[\s>]/.test(xml) && depth < 2) return (await Promise.all(locs(xml).map((u) => fromSite(u, depth + 1)))).flat();
	return locs(xml);
}

// IndexNow takes at most 10,000 addresses in one request
const BATCH = 10_000;
let failed = false;
for (const site of sites) {
	const origin = new URL(site.config.origin);
	const key = site.config.indexNowKey;
	const all = local ? locs(fs.readFileSync(path.join(site.dir, 'build', 'sitemap-pages.xml'), 'utf8')) : await fromSite(`${origin.origin}/sitemap.xml`);
	if (!all.length) throw new Error(`${site.id}: the sitemap has no URLs`);
	for (let i = 0; i < all.length; i += BATCH) {
		const urlList = all.slice(i, i + BATCH);
		const res = await fetch('https://api.indexnow.org/indexnow', {
			method: 'POST',
			headers: { 'Content-Type': 'application/json; charset=utf-8' },
			body: JSON.stringify({ host: origin.host, key, keyLocation: `${origin.origin}/${key}.txt`, urlList })
		});
		console.log(`${site.id}: IndexNow ${res.status} ${res.statusText} — ${urlList.length} URLs`);
		// 200 and 202 are taken; 403 (the key file is not there yet), 422 or 429 are not
		if (!res.ok) failed = true;
	}
}
if (failed) process.exit(1);
