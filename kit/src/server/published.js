// A translation is published only after `npm run translate:verify` accepted it:
// translations.lock.json must hold the hash of exactly this file. A file an agent left
// half-done or broken stays on disk but never reaches the site. The source language is always published.
// scripts/entries.js applies the same rule when it lists the pages to prerender.
import { createHash } from 'node:crypto';
import { DEFAULT_LOCALE } from '../locales.js';

const lockFiles = import.meta.glob('/translations.lock.json', { eager: true, import: 'default' });
const LOCK = Object.values(lockFiles)[0] ?? {};

const sha = (text) => createHash('sha256').update(text).digest('hex').slice(0, 16);

/** @param {string} key 'messages' or '<type>/<slug>.md' */
export function isPublished(lang, key, text) {
	if (lang === DEFAULT_LOCALE) return true;
	const entry = LOCK[`${lang}/${key}`];
	return !!entry && entry.target === sha(text);
}
