#!/usr/bin/env node
// Articles in the database (site-server/schema.sql), from the command line. The admin does the same
// things in the browser; this is for agents, bulk work and setting up a fresh database.
//
//   npm run articles -- import <site> <dir> [--draft] [--current] [--force]
//       Markdown files <dir>/<lang>/<type>/<slug>.md (front matter title, description, h1, lead,
//       keywords, tool, date, updated, faq) become articles of <site>: the source language creates or
//       updates the article (an edited text gets a new version), other languages become its
//       translations. Every text goes through the SEO checks (../src/seo-lint.js) first: an article
//       with an error in any language is not imported (--force imports it anyway), warnings are listed.
//       --current: take every translation as up to date (a seed written by `export`).
//   npm run articles -- check [<site>] [--lang <code>] [--errors]
//       The SEO checks of every article text in the database; exits with 1 when one has an error.
//   npm run articles -- remove <site> <type>/<slug> [--redirect /compress-pdf/ | --gone]
//       Deletes the article with every translation, by the same rules as the admin. Its old addresses
//       keep their search traffic: each language answers 301 to --redirect in that language, else to
//       the article's tool page in that language (or the default language's), else to the list of
//       articles in that language. --gone answers 410 instead (only for pages that should vanish).
//       A never-published draft leaves nothing behind. Needs the built site (build/_site.json).
//   npm run articles -- export <site> <dir>
//       Writes every article of <site> in every language as <dir>/<lang>/<type>/<slug>.md: a seed
//       that `import --current` turns back into the same database (a fresh server, a backup in git).
//   npm run articles -- list [<site>]
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import YAML from 'yaml';
import { loadSites, articleTypes, openDb, today, splitFrontmatter, joinFrontmatter, imageInfo } from './lib.mjs';
import { checkArticle, describe, keywordList } from '../src/seo-lint.js';

const [cmd, ...args] = process.argv.slice(2);
const flag = (name) => args.includes(`--${name}`);
const value = (name) => {
	const i = args.indexOf(`--${name}`);
	return i >= 0 ? args[i + 1] : undefined;
};
const positional = args.filter((a, i) => !a.startsWith('--') && !(i > 0 && ['--redirect', '--lang'].includes(args[i - 1])));

const sha = (s) => crypto.createHash('sha256').update(s).digest('hex').slice(0, 16);

/** Front matter keywords (a string or a list) → "one, two". */
const keywordsOf = (k) => keywordList(Array.isArray(k) ? k.join(', ') : k).join(', ');

/** Prints the SEO findings of one text; returns how many are errors. */
function report(label, issues, { errorsOnly = false } = {}) {
	const shown = errorsOnly ? issues.filter((i) => i.level === 'error') : issues;
	if (!shown.length) return 0;
	console.log(`  ${label}`);
	for (const i of shown) console.log(`    ${i.level === 'error' ? '✗' : '!'} ${describe(i)}`);
	return issues.filter((i) => i.level === 'error').length;
}

async function siteNamed(id) {
	const [site] = await loadSites([id]);
	if (!site) throw new Error(`no site "${id}" under sites/`);
	if (!articleTypes(site).length) throw new Error(`site "${id}" has no article types (section: 'articles') in site.config.js`);
	return site;
}

/** Path of an article in a language: '/ru/guides/slug/'. */
const pathOf = (site, type, slug, lang) => `${lang === site.defaultLang ? '' : `/${lang}`}${site.config.types[type].route.replace('{slug}', slug)}`;

function textOf(meta, body) {
	return {
		title: String(meta.title ?? ''),
		description: String(meta.description ?? ''),
		h1: String(meta.h1 ?? meta.title ?? ''),
		lead: String(meta.lead ?? meta.description ?? ''),
		body: body.trim(),
		faq: JSON.stringify(meta.faq ?? []),
		keywords: keywordsOf(meta.keywords),
		updated: String(meta.updated ?? meta.date ?? today())
	};
}

async function importDir() {
	const [siteId, dir] = positional;
	if (!siteId || !dir) throw new Error('usage: articles import <site> <dir> [--draft]');
	const site = await siteNamed(siteId);
	const db = openDb({ create: true });
	const def = site.defaultLang;
	const lockFile = path.join(site.dir, 'translations.lock.json');
	const lock = fs.existsSync(lockFile) ? JSON.parse(fs.readFileSync(lockFile, 'utf8')) : {};
	const langs = fs.readdirSync(dir).filter((l) => l !== def && fs.statSync(path.join(dir, l)).isDirectory());

	const findArticle = db.prepare('SELECT id FROM articles WHERE site = ? AND type = ? AND slug = ?');
	const addArticle = db.prepare('INSERT INTO articles (site, type, slug, tool, status, created, published) VALUES (?, ?, ?, ?, ?, ?, ?)');
	const setTool = db.prepare('UPDATE articles SET tool = ? WHERE id = ?');
	const getText = db.prepare('SELECT title, description, h1, lead, body, faq, keywords, version FROM texts WHERE article_id = ? AND lang = ?');
	const putText = db.prepare(
		`INSERT INTO texts (article_id, lang, title, description, h1, lead, body, faq, keywords, version, source_version, updated)
		VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
		ON CONFLICT (article_id, lang) DO UPDATE SET title = excluded.title, description = excluded.description, h1 = excluded.h1,
			lead = excluded.lead, body = excluded.body, faq = excluded.faq, keywords = excluded.keywords, version = excluded.version,
			source_version = excluded.source_version, updated = excluded.updated`
	);
	const revision = db.prepare("INSERT INTO revisions (article_id, lang, saved, author, data) VALUES (?, ?, ?, 'import', ?)");
	const statusOf = db.prepare('SELECT status FROM articles WHERE id = ?');
	const clearGone = db.prepare('DELETE FROM gone WHERE site = ? AND path = ?'); // a live address is no longer removed
	const same = (a, b) => ['title', 'description', 'h1', 'lead', 'body', 'faq', 'keywords'].every((k) => a[k] === b[k]);
	const image = imageInfo(site);
	const origin = site.config.origin;

	let count = 0;
	let skipped = 0;
	for (const type of articleTypes(site)) {
		const srcDir = path.join(dir, def, type);
		if (!fs.existsSync(srcDir)) continue;
		for (const file of fs.readdirSync(srcDir).filter((f) => f.endsWith('.md')).sort()) {
			const slug = file.slice(0, -3);
			const raw = fs.readFileSync(path.join(srcDir, file), 'utf8');
			const { meta, body } = splitFrontmatter(raw, YAML);
			if (!meta?.title || !meta?.description) throw new Error(`${path.join(srcDir, file)}: front matter needs title and description`);
			const t = textOf(meta, body);
			const date = String(meta.date ?? today());
			// the SEO checks of the source and of every translation, before anything is written
			let errors = report(`${def}/${type}/${file}`, checkArticle(t, { slug, source: true, origin, image, tool: meta.tool }));
			for (const lang of langs) {
				const tf = path.join(dir, lang, type, file);
				if (fs.existsSync(tf)) errors += report(`${lang}/${type}/${file}`, checkArticle(textOf(...Object.values(splitFrontmatter(fs.readFileSync(tf, 'utf8'), YAML))), { origin, image, tool: meta.tool }));
			}
			if (errors && !flag('force')) {
				console.log(`✗ ${site.id} ${type}/${slug}: ${errors} error(s), not imported (fix them, or --force)`);
				skipped++;
				continue;
			}
			db.exec('BEGIN');
			try {
				let id = findArticle.get(site.id, type, slug)?.id;
				if (id === undefined) id = Number(addArticle.run(site.id, type, slug, meta.tool ?? null, flag('draft') ? 'draft' : 'published', date, flag('draft') ? null : date).lastInsertRowid);
				else setTool.run(meta.tool ?? null, id);
				const old = getText.get(id, def);
				const version = !old ? 1 : same(old, t) ? old.version : old.version + 1;
				if (!old || version !== old.version) {
					putText.run(id, def, t.title, t.description, t.h1, t.lead, t.body, t.faq, t.keywords, version, null, t.updated);
					revision.run(id, def, new Date().toISOString(), JSON.stringify(t));
				}
				for (const lang of langs) {
					const tf = path.join(dir, lang, type, file);
					if (!fs.existsSync(tf)) continue;
					const traw = fs.readFileSync(tf, 'utf8');
					// a translation the lock accepted for exactly this source is current; any other is stale
					const entry = lock[`${lang}/${type}/${file}`];
					if (entry && entry.target !== sha(traw)) console.warn(`  ! ${lang}/${type}/${file}: not accepted by translate:verify, imported as stale`);
					const current = flag('current') || (entry && entry.target === sha(traw) && entry.source === sha(raw));
					const tt = textOf(...Object.values(splitFrontmatter(traw, YAML)));
					putText.run(id, lang, tt.title, tt.description, tt.h1, tt.lead, tt.body, tt.faq, tt.keywords, 1, current ? version : version - 1, tt.updated);
					revision.run(id, lang, new Date().toISOString(), JSON.stringify(tt));
				}
				if (statusOf.get(id).status === 'published') for (const lang of [def, ...langs]) clearGone.run(site.id, pathOf(site, type, slug, lang));
				db.exec('COMMIT');
			} catch (e) {
				db.exec('ROLLBACK');
				throw e;
			}
			// the article now lives in the database: its files are no longer tracked by the lock
			for (const lang of [def, ...langs]) delete lock[`${lang}/${type}/${file}`];
			count++;
			console.log(`✓ ${site.id} ${type}/${slug}`);
		}
	}
	if (fs.existsSync(lockFile)) fs.writeFileSync(lockFile, JSON.stringify(lock, null, '\t') + '\n');
	console.log(`${count} article(s) imported into ${site.id}.${skipped ? ` ${skipped} not imported because of errors.` : ''}`);
	if (skipped) process.exitCode = 1;
}

async function check() {
	const db = openDb();
	if (!db) return console.log('No article database yet (npm run articles -- import …).');
	const sites = await loadSites(positional[0] ? [positional[0]] : undefined);
	const only = value('lang');
	let errors = 0;
	let warnings = 0;
	let texts = 0;
	for (const site of sites) {
		const image = imageInfo(site);
		const rows = db
			.prepare(
				`SELECT a.type, a.slug, a.status, a.tool, t.lang, t.title, t.description, t.h1, t.lead, t.body, t.faq, t.keywords
				FROM articles a JOIN texts t ON t.article_id = a.id WHERE a.site = ? ORDER BY a.type, a.slug, t.lang`
			)
			.all(site.id)
			.filter((r) => !only || r.lang === only);
		for (const r of rows) {
			const issues = checkArticle(r, { slug: r.slug, source: r.lang === site.defaultLang, origin: site.config.origin, image, tool: r.tool });
			texts++;
			errors += report(`${site.id} ${r.lang}/${r.type}/${r.slug}${r.status === 'draft' ? ' (draft)' : ''}`, issues, { errorsOnly: flag('errors') });
			warnings += issues.filter((i) => i.level === 'warning').length;
		}
	}
	console.log(`${texts} text(s) checked: ${errors} error(s), ${warnings} warning(s).`);
	if (errors) process.exitCode = 1;
}

// Removed addresses, by the server's rules (site-server/src/db.rs `gone`, `add_gone`).

/** Final target of a removed path: a path, null for 410, undefined when the path isn't removed. */
function goneTarget(db, site, p) {
	const get = db.prepare('SELECT redirect FROM gone WHERE site = ? AND path = ?');
	const row = get.get(site, p);
	if (!row) return undefined;
	let target = row.redirect;
	for (let i = 0; i < 10 && target && target !== p; i++) {
		const next = get.get(site, target);
		if (!next) break;
		target = next.redirect;
	}
	return target;
}

/** Records a removed path. Its target resolves through earlier removals (one hop for readers),
 * and earlier redirects to this path now point straight at the new target. */
function addGone(db, site, p, redirect) {
	let target = null;
	if (redirect && redirect !== p) {
		const next = goneTarget(db, site, redirect);
		target = next === undefined || next === p ? redirect : next; // a chain back to p would loop
	}
	if (target === p) target = null;
	db.prepare('INSERT OR REPLACE INTO gone (site, path, redirect, removed) VALUES (?, ?, ?, ?)').run(site, p, target, new Date().toISOString().slice(0, 19) + 'Z');
	db.prepare('UPDATE gone SET redirect = ? WHERE site = ? AND redirect = ?').run(target, site, p);
}

const validRedirect = (s) => s.startsWith('/') && !s.startsWith('//') && s.length <= 500 && !/[\s\\]/.test(s);

async function remove() {
	const [siteId, ref] = positional;
	const [type, slug] = (ref ?? '').split('/');
	if (!siteId || !type || !slug) throw new Error('usage: articles remove <site> <type>/<slug> [--redirect /path/ | --gone]');
	const custom = value('redirect')?.trim() || undefined;
	if (custom && !validRedirect(custom)) throw new Error('--redirect takes a path on this site, starting with "/"');
	const site = await siteNamed(siteId);
	const db = openDb();
	const row = db?.prepare('SELECT id, tool, published FROM articles WHERE site = ? AND type = ? AND slug = ?').get(site.id, type, slug);
	if (!row) throw new Error(`no article ${type}/${slug} in ${site.id}`);
	// the same rules as deleting in the admin (site-server/src/admin.rs `delete`), from the built site
	const file = path.join(site.dir, 'build/_site.json');
	if (!fs.existsSync(file)) throw new Error(`${site.id} isn't built (no build/_site.json): run npm run build first`);
	const m = JSON.parse(fs.readFileSync(file, 'utf8'));
	const kind = m.articles?.[type];
	if (!kind) throw new Error(`the built ${site.id} has no article type "${type}"`);
	const live = new Set(m.languages.map((l) => l.code));
	const prefix = (lang) => (lang === m.defaultLang ? '' : `/${lang}`);
	// a custom path gets each language's prefix, unless it already has one
	const inLang = (lang, p) => (!prefix(lang) || p === `${prefix(lang)}/` || p.startsWith(`${prefix(lang)}/`) ? p : `${prefix(lang)}${p}`);
	// by default: the tool's page in that language (else the default language's), else the type's list
	const toolPath = (lang) => {
		const t = row.tool && m.tools?.[row.tool];
		if (!t) return null;
		const here = (!t.langs?.length || t.langs.includes(lang)) && live.has(lang);
		return `${prefix(here ? lang : m.defaultLang)}${t.route}`;
	};
	const target = (lang) => (flag('gone') ? null : custom ? inLang(lang, custom) : (toolPath(lang) ?? `${prefix(lang)}${kind.index}`));
	// addresses that were ever public; a never-published draft leaves nothing behind
	const langs = row.published ? db.prepare('SELECT lang FROM texts WHERE article_id = ?').all(row.id).map((r) => r.lang).filter((l) => live.has(l)) : [];
	const gone = langs.map((lang) => [`${prefix(lang)}${kind.route.replace('{slug}', slug)}`, target(lang)]);
	db.exec('BEGIN');
	try {
		for (const [p, t] of gone) addGone(db, site.id, p, t);
		db.prepare('DELETE FROM articles WHERE id = ?').run(row.id); // texts and revisions go with it
		db.exec('COMMIT');
	} catch (e) {
		db.exec('ROLLBACK');
		throw e;
	}
	console.log(`✓ removed ${site.id} ${type}/${slug}`);
	if (!gone.length) console.log('  never published: no old addresses to keep');
	for (const [p] of gone) {
		const t = goneTarget(db, site.id, p);
		console.log(`  ${p} → ${t ? `301 ${t}` : '410'}`);
	}
}

async function exportDir() {
	const [siteId, dir] = positional;
	if (!siteId || !dir) throw new Error('usage: articles export <site> <dir>');
	const site = await siteNamed(siteId);
	const db = openDb();
	if (!db) throw new Error('no article database');
	const rows = db
		.prepare(
			`SELECT a.type, a.slug, a.tool, a.status, a.created, a.published, t.lang, t.title, t.description, t.h1, t.lead, t.body, t.faq, t.keywords, t.updated
			FROM articles a JOIN texts t ON t.article_id = a.id WHERE a.site = ? ORDER BY a.id, t.lang`
		)
		.all(site.id);
	for (const r of rows) {
		const meta = { title: r.title, description: r.description, h1: r.h1, lead: r.lead };
		if (r.keywords) meta.keywords = r.keywords;
		if (r.tool) meta.tool = r.tool;
		meta.date = r.published ?? r.created;
		if (r.updated && r.updated !== meta.date) meta.updated = r.updated;
		const faq = JSON.parse(r.faq || '[]');
		if (faq.length) meta.faq = faq;
		const file = path.join(dir, r.lang, r.type, `${r.slug}.md`);
		fs.mkdirSync(path.dirname(file), { recursive: true });
		fs.writeFileSync(file, joinFrontmatter(meta, r.body, YAML));
	}
	console.log(`✓ ${rows.length} text(s) of ${site.id} written to ${dir}`);
}

async function listAll() {
	const db = openDb();
	if (!db) return console.log('No article database yet (npm run articles -- import …).');
	const sites = positional[0] ? [positional[0]] : null;
	const rows = db
		.prepare(
			`SELECT a.site, a.type, a.slug, a.status, a.published, COUNT(t.lang) AS langs FROM articles a LEFT JOIN texts t ON t.article_id = a.id
			GROUP BY a.id ORDER BY a.site, a.type, a.published DESC`
		)
		.all()
		.filter((r) => !sites || sites.includes(r.site));
	for (const r of rows) console.log(`${r.site.padEnd(8)} ${`${r.type}/${r.slug}`.padEnd(48)} ${r.status.padEnd(9)} ${String(r.published ?? '').padEnd(10)} ${r.langs} lang`);
	console.log(`${rows.length} article(s).`);
}

const cmds = { import: importDir, export: exportDir, remove, list: listAll, check };
if (!cmds[cmd]) {
	console.error(`Usage: articles <${Object.keys(cmds).join('|')}> …`);
	process.exit(2);
}
try {
	await cmds[cmd]();
} catch (e) {
	console.error(`✗ ${e.message}`);
	process.exit(1);
}
