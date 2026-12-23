#!/usr/bin/env node
// Translation pipeline for every site in sites/. The source language (English) is written by hand;
// every other language is a mirror.
//
// The translating itself is done by an AI coding agent (Claude Code or Codex) running on the
// server under a subscription, see AGENTS.md and deploy/agent/. This script only plans the work
// and checks the result, so the agent never decides what is "done":
//
//   npm run translate:plan     # write .translate/queue.json: what is missing or stale, every site
//   npm run translate:verify   # check new and changed translations and accept the valid ones
//   npm run translate:status   # summary per site and language, changes nothing
//   npm run translate:api      # alternative for files: translate through the Claude API (needs a key)
//
// Options: --site tools,photos  --lang de,es  --limit 40 (plan at most N jobs)  --drafts (also
// articles that are not published yet)  --dry (verify: only check, accept nothing; for several
// agents working at once, one real verify runs at the end)  --force (api mode: also redo files edited by hand)
//
// Two kinds of text:
// - Files: sites/<site>/messages/<lang>.json and sites/<site>/content/<lang>/<type>/<slug>.md (tool
//   pages). The site's translations.lock.json remembers, for every target file, the hash of the
//   source it was translated from and the hash of the accepted translation. "missing": no target
//   file; "stale": the source changed after the translation was accepted.
// - Articles: in the database (site-server/schema.sql). A translation records the version of the source
//   text it was made from. A job exports the source to .translate/articles/<site>/<id>/<lang>.md, the
//   agent writes the translation next to it, and verify checks it and stores it in the database.
import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import YAML from 'yaml';
import { LANGUAGES, LANGUAGE_BY_CODE } from '../src/languages.js';
import { ROOT, loadSites, fileTypes, articleTypes, openDb, today, splitFrontmatter, joinFrontmatter, imageInfo } from './lib.mjs';
import { checkArticle, describe, keywordList } from '../src/seo-lint.js';

const QUEUE_FILE = path.join(ROOT, '.translate/queue.json');
const ARTICLE_DIR = path.join(ROOT, '.translate/articles');

// ------------------------------------------------------------------ args

const [mode = 'status', ...rest] = process.argv.slice(2);
const flag = (name) => rest.includes(`--${name}`);
const value = (name) => {
	const i = rest.indexOf(`--${name}`);
	return i >= 0 ? rest[i + 1] : undefined;
};
const list = (name) => value(name)?.split(',').map((s) => s.trim()).filter(Boolean);
const onlyLangs = list('lang');
const LIMIT = value('limit') ? Number(value('limit')) : Infinity;
const DRY = flag('dry');

const SITES = await loadSites(list('site'));
const db = openDb(); // null until the first article is imported: then there are no articles to translate

const targetsOf = (site) =>
	(site.config.languages ?? LANGUAGES.map((l) => l.code))
		.filter((c) => c !== site.defaultLang && (!onlyLangs || onlyLangs.includes(c)))
		.map((c) => LANGUAGE_BY_CODE[c])
		.filter(Boolean);

// ------------------------------------------------------------------ helpers

const sha = (s) => crypto.createHash('sha256').update(s).digest('hex').slice(0, 16);
const read = (p) => fs.readFileSync(p, 'utf8');
const rel = (p) => path.relative(ROOT, p);
const split = (raw) => splitFrontmatter(raw, YAML);

const lockPath = (site) => path.join(site.dir, 'translations.lock.json');
const readLock = (site) => (fs.existsSync(lockPath(site)) ? JSON.parse(read(lockPath(site))) : {});
function writeLock(site, lock) {
	const sorted = Object.fromEntries(Object.keys(lock).sort().map((k) => [k, lock[k]]));
	fs.writeFileSync(lockPath(site), JSON.stringify(sorted, null, '\t') + '\n');
}

/** Every string leaf of a JSON value as { id: 'a.b.0.c', text }. */
function flatten(value, prefix = '', out = []) {
	if (typeof value === 'string') out.push({ id: prefix, text: value });
	else if (Array.isArray(value)) value.forEach((v, i) => flatten(v, prefix ? `${prefix}.${i}` : String(i), out));
	else if (value && typeof value === 'object') for (const [k, v] of Object.entries(value)) flatten(v, prefix ? `${prefix}.${k}` : k, out);
	return out;
}

function unflatten(source, items) {
	const copy = structuredClone(source);
	for (const { id, text } of items) {
		const keys = id.split('.');
		let node = copy;
		for (const k of keys.slice(0, -1)) node = node[k];
		node[keys.at(-1)] = text;
	}
	return copy;
}

const placeholders = (s) => (s.match(/\{[a-zA-Z]+\}/g) ?? []).sort().join(',');
// links may point to a language version of the same page (photos.example.org/ru/), so compare
// the site of each link, and internal links without their language prefix
const CODES = new Set(LANGUAGES.map((l) => l.code));
const linkTarget = (url) => {
	// `article:slug`, `tool:id`, `mailto:`: the same page in every language (its anchor may follow
	// the translated heading)
	if (/^[a-z][a-z0-9+.-]*:/i.test(url) && !/^https?:/i.test(url)) return url.split('#')[0];
	try {
		return new URL(url).hostname;
	} catch {
		const parts = url.split('/');
		if (parts[0] === '' && CODES.has(parts[1])) parts.splice(1, 1);
		return parts.join('/');
	}
};
// `[a](url)` and `[a](url "title")` (images too)
const linkUrls = (s) => [...s.matchAll(/\]\(([^)\s]+)(?:\s+(?:"[^"]*"|'[^']*'))?\)/g)].map((m) => linkTarget(m[1])).sort().join(' ');
const headings = (s) => (s.match(/^#{1,6}\s/gm) ?? []).length;
// `{#id}` after a heading and `{{tool}}` are markup, not text: they must come through unchanged
const anchors = (s) => (s.match(/\{#[\w-]+\}|\{\{\w+\}\}/g) ?? []).sort().join(' ');

// written for readers and translated (`nav`: a page's name in menus; `keywords`: what people search
// for, in the words people use in that language); every other front-matter field is copied as is
const PAGE_TEXT_FIELDS = ['title', 'description', 'h1', 'lead', 'nav', 'keywords', 'faq'];

// ------------------------------------------------------------------ file units

function fileUnits(site) {
	const def = site.defaultLang;
	const units = [{ site, key: 'messages', kind: 'messages', sourcePath: path.join(site.dir, `messages/${def}.json`), target: (l) => path.join(site.dir, `messages/${l}.json`) }];
	for (const type of fileTypes(site)) {
		const dir = path.join(site.dir, 'content', def, type);
		if (!fs.existsSync(dir)) continue;
		for (const file of fs.readdirSync(dir).filter((f) => f.endsWith('.md')).sort()) {
			units.push({ site, key: `${type}/${file}`, kind: 'page', sourcePath: path.join(dir, file), target: (l) => path.join(site.dir, `content/${l}/${type}/${file}`) });
		}
	}
	for (const u of units) u.source = read(u.sourcePath);
	return units;
}

/** 'missing' | 'stale' | 'unverified' | null (up to date). */
function fileState(unit, lang, lock) {
	const target = unit.target(lang);
	if (!fs.existsSync(target)) return 'missing';
	const entry = lock[`${lang}/${unit.key}`];
	if (entry && entry.source !== sha(unit.source)) return 'stale';
	if (!entry || entry.target !== sha(read(target))) return 'unverified';
	return null;
}

// ------------------------------------------------------------------ articles

/** Source texts of the site's articles (published ones, or all with --drafts). */
function articleRows(site) {
	if (!db || !articleTypes(site).length) return [];
	return db
		.prepare(
			`SELECT a.id, a.type, a.slug, s.title, s.description, s.h1, s.lead, s.body, s.faq, s.keywords, s.version
			FROM articles a JOIN texts s ON s.article_id = a.id AND s.lang = ?
			WHERE a.site = ? ${flag('drafts') ? '' : "AND a.status = 'published'"}
			ORDER BY a.published DESC, a.id`
		)
		.all(site.defaultLang, site.id);
}

/** article id → source_version of its translation into `lang`. */
function translatedVersions(site, lang) {
	if (!db) return new Map();
	const rows = db.prepare('SELECT t.article_id AS id, t.source_version AS v FROM texts t JOIN articles a ON a.id = t.article_id WHERE a.site = ? AND t.lang = ?').all(site.id, lang);
	return new Map(rows.map((r) => [r.id, r.v ?? 0]));
}

/** The source text of an article as a Markdown file, the way the agent sees it. */
function articleSource(row) {
	const meta = { article: row.id, version: row.version };
	for (const k of ['title', 'description', 'h1', 'lead', 'keywords']) if (row[k]) meta[k] = row[k];
	const faq = JSON.parse(row.faq || '[]');
	if (faq.length) meta.faq = faq;
	return joinFrontmatter(meta, row.body, YAML);
}

const articlePath = (site, id, lang, suffix = '') => path.join(ARTICLE_DIR, site.id, String(id), `${lang}${suffix}.md`);

function articleTranslation(id, lang) {
	return db.prepare('SELECT title, description, h1, lead, body, faq, keywords FROM texts WHERE article_id = ? AND lang = ?').get(id, lang);
}

// ------------------------------------------------------------------ validation

/** Problems with a translation compared to its source; empty when it is acceptable. */
function validate(unit, text) {
	const problems = [];
	if (unit.kind === 'messages') {
		let data;
		try {
			data = JSON.parse(text);
		} catch (e) {
			return [`not valid JSON: ${e.message}`];
		}
		const src = new Map(flatten(JSON.parse(unit.source)).map((x) => [x.id, x.text]));
		const out = new Map(flatten(data).map((x) => [x.id, x.text]));
		for (const id of src.keys()) if (!out.has(id)) problems.push(`missing key ${id}`);
		for (const id of out.keys()) if (!src.has(id)) problems.push(`unknown key ${id}`);
		let same = 0;
		let wordy = 0;
		for (const [id, en] of src) {
			const t = out.get(id);
			if (typeof t !== 'string') continue;
			if (!t.trim()) problems.push(`empty value ${id}`);
			if (placeholders(t) !== placeholders(en)) problems.push(`placeholders changed in ${id}: ${placeholders(en) || 'none'} → ${placeholders(t) || 'none'}`);
			if (/\p{L}{3,}\s+\p{L}{3,}/u.test(en)) {
				wordy++;
				if (t === en) same++;
			}
		}
		if (wordy && same / wordy > 0.15) problems.push(`${same} of ${wordy} phrases are identical to English: looks untranslated`);
		return problems;
	}

	// pages and articles: Markdown with front matter
	const src = split(unit.source);
	let out;
	try {
		out = split(text);
	} catch (e) {
		return [`front matter is not valid YAML: ${e.message}`];
	}
	if (!out.meta) return ['no front matter (--- block) at the top'];
	const srcKeys = Object.keys(src.meta).sort().join(',');
	const outKeys = Object.keys(out.meta).sort().join(',');
	if (srcKeys !== outKeys) problems.push(`front matter keys differ: expected ${srcKeys}, got ${outKeys}`);
	for (const [k, v] of Object.entries(src.meta)) {
		if (PAGE_TEXT_FIELDS.includes(k)) continue;
		if (JSON.stringify(out.meta[k]) !== JSON.stringify(v)) problems.push(`field "${k}" must stay ${JSON.stringify(v)}`);
	}
	if (Array.isArray(src.meta.faq) && (!Array.isArray(out.meta.faq) || out.meta.faq.length !== src.meta.faq.length)) problems.push(`faq must have ${src.meta.faq.length} items`);
	const srcText = new Map(flatten(Object.fromEntries(PAGE_TEXT_FIELDS.filter((k) => k in src.meta).map((k) => [k, src.meta[k]]))).map((x) => [x.id, x.text]));
	const outText = new Map(flatten(Object.fromEntries(PAGE_TEXT_FIELDS.filter((k) => k in out.meta).map((k) => [k, out.meta[k]]))).map((x) => [x.id, x.text]));
	for (const [id, en] of srcText) {
		const t = outText.get(id);
		if (typeof t !== 'string' || !t.trim()) problems.push(`empty or missing ${id}`);
		else if (placeholders(t) !== placeholders(en)) problems.push(`placeholders changed in ${id}`);
	}
	if (typeof out.meta.title === 'string' && out.meta.title.length > 70) problems.push(`title is ${out.meta.title.length} characters, keep it under 70`);
	const body = out.body.trim();
	if (!body) problems.push('body is empty');
	if (body === src.body.trim() && body.length > 80) problems.push('body is identical to English: looks untranslated');
	if (linkUrls(body) !== linkUrls(src.body)) problems.push(`link URLs changed: expected "${linkUrls(src.body)}", got "${linkUrls(body)}"`);
	if (headings(body) !== headings(src.body)) problems.push(`expected ${headings(src.body)} headings, got ${headings(body)}`);
	if (anchors(body) !== anchors(src.body)) problems.push(`heading ids and {{tool}} must stay exactly: expected "${anchors(src.body)}", got "${anchors(body)}"`);
	return problems;
}

function report(target, problems) {
	console.log(`✗ ${rel(target)}`);
	for (const p of problems.slice(0, 12)) console.log(`    - ${p}`);
	if (problems.length > 12) console.log(`    … and ${problems.length - 12} more`);
}

// ------------------------------------------------------------------ modes

function plan() {
	const jobs = [];
	for (const site of SITES) {
		const lock = readLock(site);
		const units = fileUnits(site);
		const rows = articleRows(site);
		for (const locale of targetsOf(site)) {
			const base = { site: site.id, lang: locale.code, language: `${locale.english} (${locale.name})`, dir: locale.dir };
			for (const unit of units) {
				const state = fileState(unit, locale.code, lock);
				if (state !== 'missing' && state !== 'stale') continue;
				jobs.push({ ...base, kind: unit.kind, source: rel(unit.sourcePath), target: rel(unit.target(locale.code)), reason: state });
			}
			if (!rows.length) continue;
			const have = translatedVersions(site, locale.code);
			for (const row of rows) {
				const v = have.get(row.id);
				const state = v === undefined ? 'missing' : v < row.version ? 'stale' : null;
				if (!state) continue;
				jobs.push({ ...base, kind: 'article', article: row.id, slug: `${row.type}/${row.slug}`, source: rel(articlePath(site, row.id, site.defaultLang)), target: rel(articlePath(site, row.id, locale.code)), reason: state, row });
			}
		}
	}
	const picked = jobs.slice(0, LIMIT);
	// exports from earlier runs that hold no translation in progress are rewritten from scratch
	for (const site of SITES) {
		const dir = path.join(ARTICLE_DIR, site.id);
		if (!fs.existsSync(dir)) continue;
		for (const id of fs.readdirSync(dir)) {
			const folder = path.join(dir, id);
			if (fs.readdirSync(folder).every((f) => f === `${site.defaultLang}.md` || f.endsWith('.old.md'))) fs.rmSync(folder, { recursive: true, force: true });
		}
	}
	// articles: export the source (and, for a stale one, the old translation to reuse) for the picked jobs only
	for (const job of picked) {
		if (job.kind !== 'article') continue;
		const site = SITES.find((s) => s.id === job.site);
		const src = path.join(ROOT, job.source);
		fs.mkdirSync(path.dirname(src), { recursive: true });
		fs.writeFileSync(src, articleSource(job.row));
		if (job.reason === 'stale') {
			const old = articleTranslation(job.article, job.lang);
			const prev = articlePath(site, job.article, job.lang, '.old');
			fs.writeFileSync(prev, articleSource({ ...job.row, ...old, version: job.row.version }));
			job.previous = rel(prev);
		}
		delete job.row;
	}
	fs.mkdirSync(path.dirname(QUEUE_FILE), { recursive: true });
	fs.writeFileSync(QUEUE_FILE, JSON.stringify({ generated: new Date().toISOString(), total: jobs.length, jobs: picked }, null, '\t') + '\n');
	if (!picked.length) {
		console.log('Nothing to translate: every language is complete and up to date.');
		return 0;
	}
	console.log(`${picked.length} job(s) in .translate/queue.json${jobs.length > picked.length ? ` (${jobs.length} pending in total, the rest go to the next run)` : ''}:`);
	for (const j of picked) console.log(`  ${j.reason.padEnd(7)} ${j.source} → ${j.target}`);
	return 0;
}

function verify() {
	let accepted = 0;
	let failed = 0;
	for (const site of SITES) {
		const lock = readLock(site);
		const units = fileUnits(site);
		for (const locale of targetsOf(site)) {
			for (const unit of units) {
				const target = unit.target(locale.code);
				if (!fs.existsSync(target)) continue;
				const key = `${locale.code}/${unit.key}`;
				const text = read(target);
				const entry = lock[key];
				if (entry && entry.source === sha(unit.source) && entry.target === sha(text)) continue; // already accepted
				const problems = validate(unit, text);
				if (problems.length) {
					failed++;
					report(target, problems);
					continue;
				}
				// a source change makes the old translation stale; only a rewritten file is accepted for it
				if (entry && entry.source !== sha(unit.source) && entry.target === sha(text)) {
					failed++;
					report(target, [`the English source changed: update this translation to match ${rel(unit.sourcePath)}`]);
					continue;
				}
				if (!DRY) lock[key] = { source: sha(unit.source), target: sha(text) };
				accepted++;
				console.log(`✓ ${rel(target)}`);
			}
		}
		if (!DRY) writeLock(site, lock);

		// articles the agent translated: .translate/articles/<site>/<id>/<lang>.md
		const dir = path.join(ARTICLE_DIR, site.id);
		if (!fs.existsSync(dir)) continue;
		if (!db) {
			console.log(`✗ ${rel(dir)}: there is no article database (DB_PATH)`);
			failed++;
			continue;
		}
		const langs = new Set(targetsOf(site).map((l) => l.code));
		const sourceOf = db.prepare(
			'SELECT a.id, a.type, a.slug, s.title, s.description, s.h1, s.lead, s.body, s.faq, s.keywords, s.version FROM articles a JOIN texts s ON s.article_id = a.id AND s.lang = ? WHERE a.site = ? AND a.id = ?'
		);
		const upsert = db.prepare(
			`INSERT INTO texts (article_id, lang, title, description, h1, lead, body, faq, keywords, version, source_version, updated)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1, ?, ?)
			ON CONFLICT (article_id, lang) DO UPDATE SET title = excluded.title, description = excluded.description, h1 = excluded.h1,
				lead = excluded.lead, body = excluded.body, faq = excluded.faq, keywords = excluded.keywords, version = texts.version + 1,
				source_version = excluded.source_version, updated = excluded.updated`
		);
		const image = imageInfo(site);
		const revision = db.prepare("INSERT INTO revisions (article_id, lang, saved, author, data) VALUES (?, ?, ?, 'translate', ?)");
		for (const idDir of fs.readdirSync(dir)) {
			const id = Number(idDir);
			const folder = path.join(dir, idDir);
			const row = Number.isInteger(id) ? sourceOf.get(site.defaultLang, site.id, id) : null;
			if (!row) {
				fs.rmSync(folder, { recursive: true, force: true }); // the article was deleted meanwhile
				continue;
			}
			const source = articleSource(row);
			for (const file of fs.readdirSync(folder)) {
				const lang = file.replace(/\.md$/, '');
				if (!file.endsWith('.md') || lang.endsWith('.old') || lang === site.defaultLang || !langs.has(lang)) continue;
				const target = path.join(folder, file);
				const text = read(target);
				let meta;
				try {
					meta = split(text).meta;
				} catch {
					meta = null;
				}
				if (meta && meta.version !== row.version) {
					failed++;
					report(target, ['the English text changed after this job was planned: run translate:plan again and translate the new source']);
					continue;
				}
				const problems = validate({ kind: 'article', source }, text);
				if (problems.length) {
					failed++;
					report(target, problems);
					continue;
				}
				const { meta: m, body } = split(text);
				const t = {
					title: m.title ?? '',
					description: m.description ?? '',
					h1: m.h1 ?? m.title ?? '',
					lead: m.lead ?? '',
					body: body.trim(),
					faq: JSON.stringify(m.faq ?? []),
					keywords: keywordList(Array.isArray(m.keywords) ? m.keywords.join(', ') : m.keywords).join(', ')
				};
				// the SEO checks every article text goes through: errors keep it out, warnings are listed
				const seo = checkArticle(t, { origin: site.config.origin, image });
				const seoErrors = seo.filter((i) => i.level === 'error');
				if (seoErrors.length) {
					failed++;
					report(target, seoErrors.map((i) => describe(i)));
					continue;
				}
				accepted++;
				if (DRY) {
					console.log(`✓ ${rel(target)} (valid)`);
					continue;
				}
				const now = today();
				db.exec('BEGIN');
				try {
					upsert.run(row.id, lang, t.title, t.description, t.h1, t.lead, t.body, t.faq, t.keywords, row.version, now);
					revision.run(row.id, lang, new Date().toISOString(), JSON.stringify(t));
					db.exec('COMMIT');
				} catch (e) {
					db.exec('ROLLBACK');
					throw e;
				}
				fs.rmSync(target);
				fs.rmSync(articlePath(site, row.id, lang, '.old'), { force: true });
				console.log(`✓ ${rel(target)} → database (${site.id} ${row.type}/${row.slug}, ${lang})`);
				for (const i of seo) console.log(`    ! ${describe(i)}`);
			}
		}
	}
	const done = DRY ? 'valid (nothing accepted: --dry)' : 'newly accepted';
	console.log(failed ? `\n${failed} translation(s) need fixing, ${accepted} ${done}.` : `\nAll translations are valid (${accepted} ${done}).`);
	return failed ? 1 : 0;
}

function status() {
	let pending = 0;
	for (const site of SITES) {
		const lock = readLock(site);
		const units = fileUnits(site);
		const rows = articleRows(site);
		console.log(`\n${site.config.name} (${site.id}): ${units.length} files${rows.length ? `, ${rows.length} articles` : ''} per language`);
		for (const locale of targetsOf(site)) {
			const counts = { missing: 0, stale: 0, unverified: 0 };
			for (const unit of units) {
				const s = fileState(unit, locale.code, lock);
				if (s) counts[s]++;
			}
			const art = { missing: 0, stale: 0 };
			if (rows.length) {
				const have = translatedVersions(site, locale.code);
				for (const row of rows) {
					const v = have.get(row.id);
					if (v === undefined) art.missing++;
					else if (v < row.version) art.stale++;
				}
			}
			const parts = [
				...Object.entries(counts).filter(([, n]) => n).map(([k, n]) => `${n} ${k}`),
				...Object.entries(art).filter(([, n]) => n).map(([k, n]) => `${n} article${n > 1 ? 's' : ''} ${k}`)
			];
			pending += counts.missing + counts.stale + counts.unverified + art.missing + art.stale;
			console.log(`  ${locale.code.padEnd(6)} ${locale.english.padEnd(24)} ${parts.length ? parts.join(', ') : 'complete'}`);
		}
	}
	console.log(pending ? `\n${pending} translation(s) pending.` : '\nEvery language is complete.');
	return 0;
}

// ------------------------------------------------------------------ api mode (optional, files only)

async function api() {
	const { default: Anthropic } = await import('@anthropic-ai/sdk');
	const { betaZodOutputFormat } = await import('@anthropic-ai/sdk/helpers/beta/zod');
	const { z } = await import('zod');
	const MODEL = 'claude-opus-5-5';
	const client = new Anthropic({ maxRetries: 4 });
	const Translation = z.object({ items: z.array(z.object({ id: z.string(), text: z.string() })) });

	const system = (site, locale) =>
		[
			`You translate the website ${site.config.name}${site.config.about ? `, ${site.config.about},` : ''} from English into ${locale.english} (${locale.name}).`,
			`"${site.config.name}" is the name of the service: keep it in English exactly as written, never translate it.`,
			'You receive a JSON list of items. Return every item with the same id and the text translated.',
			'Follow the translation rules in AGENTS.md: natural product-site tone, local search wording, Markdown and placeholders kept exactly, URLs unchanged, brand and format names kept, nothing added or explained.'
		].join('\n');

	async function translateItems(site, items, locale, label) {
		const response = await client.beta.messages.parse({
			model: MODEL,
			max_tokens: 16000,
			betas: ['server-side-fallback-2026-07-01'],
			fallbacks: 'default',
			output_config: { effort: 'medium', format: betaZodOutputFormat(Translation) },
			system: system(site, locale),
			messages: [{ role: 'user', content: JSON.stringify({ items }) }]
		});
		if (response.stop_reason === 'refusal') throw new Error(`${label}: the model declined (${response.stop_details?.category ?? 'no category'})`);
		if (response.stop_reason === 'max_tokens') throw new Error(`${label}: output was cut off at max_tokens`);
		const out = response.parsed_output?.items;
		if (!Array.isArray(out)) throw new Error(`${label}: no parsed output`);
		return new Map(out.map((x) => [x.id, x.text]));
	}

	const jobs = [];
	for (const site of SITES) {
		const lock = readLock(site);
		for (const locale of targetsOf(site)) {
			for (const unit of fileUnits(site)) {
				const s = fileState(unit, locale.code, lock);
				if (s === 'missing' || s === 'stale' || (s === 'unverified' && flag('force'))) jobs.push({ site, unit, locale, lock });
			}
		}
	}
	if (!jobs.length) {
		console.log('Nothing to translate (api mode translates files; articles go through translate:plan).');
		return 0;
	}
	console.log(`Translating ${Math.min(jobs.length, LIMIT)} file(s) through the Claude API (${MODEL})…`);
	let failed = 0;
	for (const { site, unit, locale, lock } of jobs.slice(0, LIMIT)) {
		const label = `${site.id}:${locale.code}/${unit.key}`;
		try {
			let text;
			if (unit.kind === 'messages') {
				const source = JSON.parse(unit.source);
				const items = flatten(source);
				const got = await translateItems(site, items, locale, label);
				text = JSON.stringify(unflatten(source, items.map(({ id }) => ({ id, text: got.get(id) ?? '' }))), null, '\t') + '\n';
			} else {
				const { meta, body } = split(unit.source);
				const textMeta = Object.fromEntries(PAGE_TEXT_FIELDS.filter((k) => k in meta).map((k) => [k, meta[k]]));
				const items = [...flatten(textMeta, 'meta'), { id: 'body', text: body.trim() }];
				const got = await translateItems(site, items, locale, label);
				const tMeta = unflatten({ meta: textMeta }, items.filter((x) => x.id !== 'body').map(({ id }) => ({ id, text: got.get(id) ?? '' }))).meta;
				const finalMeta = Object.fromEntries(Object.keys(meta).map((k) => [k, k in tMeta ? tMeta[k] : meta[k]]));
				text = joinFrontmatter(finalMeta, got.get('body') ?? '', YAML);
			}
			const problems = validate(unit, text);
			if (problems.length) throw new Error(problems.join('; '));
			fs.mkdirSync(path.dirname(unit.target(locale.code)), { recursive: true });
			fs.writeFileSync(unit.target(locale.code), text);
			lock[`${locale.code}/${unit.key}`] = { source: sha(unit.source), target: sha(text) };
			writeLock(site, lock);
			console.log(`  ✓ ${label}`);
		} catch (err) {
			failed++;
			const reason =
				err instanceof Anthropic.AuthenticationError
					? 'no valid Anthropic credentials (set ANTHROPIC_API_KEY or run `ant auth login`)'
					: err instanceof Anthropic.RateLimitError
						? 'rate limited, run again later'
						: err instanceof Anthropic.APIError
							? `API error ${err.status}: ${err.message}`
							: err.message;
			console.error(`  ✗ ${label}: ${reason}`);
		}
	}
	return failed ? 1 : 0;
}

// ------------------------------------------------------------------ main

const modes = { plan, verify, status, api };
if (!modes[mode]) {
	console.error(`Unknown mode "${mode}". Use one of: ${Object.keys(modes).join(', ')}`);
	process.exit(2);
}
process.exit(await modes[mode]());
