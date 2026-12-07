// Shared by the Node scripts: where the sites are, their settings, the article database.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { DatabaseSync } from 'node:sqlite';

/** The kit's own folder: in the platform's repository, next to the site server and its schema. */
const KIT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/**
 * The repository of the sites being worked on: `SITE_ROOT`, else the folder the command runs in
 * or the nearest one above it that has `sites/` (npm runs scripts from the repository root).
 */
function siteRoot() {
	if (process.env.SITE_ROOT) return path.resolve(process.env.SITE_ROOT);
	for (let dir = process.cwd(); ; dir = path.dirname(dir)) {
		if (fs.existsSync(path.join(dir, 'sites'))) return dir;
		if (dir === path.dirname(dir)) return process.cwd();
	}
}

export const ROOT = siteRoot();

/** Every site under sites/ that has a site.config.js, or only the ones named. */
export async function loadSites(only) {
	const base = path.join(ROOT, 'sites');
	const out = [];
	for (const name of fs.readdirSync(base).sort()) {
		const file = path.join(base, name, 'site.config.js');
		if (!fs.existsSync(file)) continue;
		const config = (await import(pathToFileURL(file).href)).default;
		if (only?.length && !only.includes(config.id) && !only.includes(name)) continue;
		out.push({ id: config.id, dir: path.join(base, name), config, defaultLang: config.defaultLang ?? 'en' });
	}
	return out;
}

/** Content types kept as files (tool pages), and the ones kept in the database (articles). */
export const fileTypes = (site) => Object.entries(site.config.types ?? {}).filter(([, c]) => c.section !== 'articles').map(([t]) => t);
export const articleTypes = (site) => Object.entries(site.config.types ?? {}).filter(([, c]) => c.section === 'articles').map(([t]) => t);

/**
 * The article database (DB_PATH, default data/sites.sqlite in the sites' repository), with the
 * schema the site server uses. Returns null when it doesn't exist yet and `create` is false.
 */
export function openDb({ create = false } = {}) {
	const file = process.env.DB_PATH ? path.resolve(process.env.DB_PATH) : path.join(ROOT, 'data/sites.sqlite');
	if (!create && !fs.existsSync(file)) return null;
	fs.mkdirSync(path.dirname(file), { recursive: true });
	const db = new DatabaseSync(file);
	db.exec('PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;');
	db.exec(fs.readFileSync(path.join(KIT, '../site-server/schema.sql'), 'utf8'));
	return db;
}

export const today = () => new Date().toISOString().slice(0, 10);

/** Markdown file with YAML front matter → { meta, body }. */
export function splitFrontmatter(raw, YAML) {
	const m = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?([\s\S]*)$/.exec(raw);
	if (!m) return { meta: null, body: raw };
	return { meta: YAML.parse(m[1]) ?? {}, body: m[2] };
}

/** { meta, body } → Markdown file, every front-matter string in double quotes. */
export function joinFrontmatter(meta, body, YAML) {
	return `---\n${YAML.stringify(meta, { lineWidth: 0, defaultStringType: 'QUOTE_DOUBLE', defaultKeyType: 'PLAIN' }).trimEnd()}\n---\n\n${body.trim()}\n`;
}
