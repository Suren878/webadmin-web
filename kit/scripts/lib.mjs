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
	// columns added after a database was made (the site server adds them the same way)
	if (!db.prepare('PRAGMA table_info(texts)').all().some((c) => c.name === 'keywords')) db.exec("ALTER TABLE texts ADD COLUMN keywords TEXT NOT NULL DEFAULT ''");
	return db;
}

/**
 * What the SEO checks need to know about an image of a site's article: its file in the site's
 * static/ (size in bytes, width and height), null when there is none, undefined for addresses
 * that aren't the site's own files.
 */
export function imageInfo(site) {
	const origin = String(site.config.origin ?? '').replace(/\/$/, '');
	return (src) => {
		let p = origin && src.startsWith(`${origin}/`) ? src.slice(origin.length) : src;
		if (!p.startsWith('/') || p.startsWith('//')) return undefined;
		p = p.split(/[?#]/)[0];
		let rel;
		try {
			rel = decodeURIComponent(p).replace(/^\/+/, '');
		} catch {
			return null;
		}
		if (rel.split('/').some((part) => part === '..' || part === '')) return null;
		const file = path.join(site.dir, 'static', rel);
		if (!fs.existsSync(file) || !fs.statSync(file).isFile()) return null;
		const head = Buffer.alloc(256 * 1024);
		const fd = fs.openSync(file, 'r');
		const n = fs.readSync(fd, head, 0, head.length, 0);
		fs.closeSync(fd);
		return { bytes: fs.statSync(file).size, ...(imageSize(head.subarray(0, n)) ?? {}) };
	};
}

/** Width and height from the start of an image file (PNG, GIF, JPEG, WebP, AVIF), as the site server reads them. */
export function imageSize(b) {
	const u16 = (i) => b.readUInt16BE(i);
	if (b.length >= 24 && b.readUInt32BE(0) === 0x89504e47) return { width: b.readUInt32BE(16), height: b.readUInt32BE(20) };
	if (b.length >= 10 && b.toString('latin1', 0, 4) === 'GIF8') return { width: b.readUInt16LE(6), height: b.readUInt16LE(8) };
	if (b.length >= 4 && b[0] === 0xff && b[1] === 0xd8) {
		for (let i = 2; i + 9 < b.length; ) {
			if (b[i] !== 0xff) {
				i++;
				continue;
			}
			const m = b[i + 1];
			if (m === 0xff || m === 0x01 || (m >= 0xd0 && m <= 0xd8)) {
				i += m === 0xff ? 1 : 2;
				continue;
			}
			if (m >= 0xc0 && m <= 0xcf && m !== 0xc4 && m !== 0xc8 && m !== 0xcc) return { width: u16(i + 7), height: u16(i + 5) };
			i += 2 + u16(i + 2);
		}
		return null;
	}
	if (b.length >= 30 && b.toString('latin1', 0, 4) === 'RIFF' && b.toString('latin1', 8, 12) === 'WEBP') {
		const kind = b.toString('latin1', 12, 16);
		if (kind === 'VP8 ') return { width: b.readUInt16LE(26) & 0x3fff, height: b.readUInt16LE(28) & 0x3fff };
		if (kind === 'VP8L') return { width: 1 + (b[21] | ((b[22] & 0x3f) << 8)), height: 1 + ((b[22] >> 6) | (b[23] << 2) | ((b[24] & 0x0f) << 10)) };
		if (kind === 'VP8X') return { width: 1 + b.readUIntLE(24, 3), height: 1 + b.readUIntLE(27, 3) };
		return null;
	}
	if (b.length >= 12 && b.toString('latin1', 4, 8) === 'ftyp') {
		const at = b.indexOf('ispe', 0, 'latin1');
		if (at >= 0 && at + 16 <= b.length) return { width: b.readUInt32BE(at + 8), height: b.readUInt32BE(at + 12) };
	}
	return null;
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
