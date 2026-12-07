// Server-only: every language's messages are read at build time,
// and each page ships only its own language to the browser.
import { LOCALES, DEFAULT_LOCALE } from '../locales.js';
import { isPublished } from './published.js';

const modules = import.meta.glob('/messages/*.json', { eager: true, query: '?raw', import: 'default' });

/** @type {Record<string, any>} only languages whose messages passed translate:verify */
export const MESSAGES = {};
for (const [path, raw] of Object.entries(modules)) {
	const code = path.split('/').pop().replace('.json', '');
	if (isPublished(code, 'messages', String(raw))) MESSAGES[code] = JSON.parse(String(raw));
}

/** Languages that are live: the ones that have a messages file, in LOCALES order. */
export const LIVE_LOCALES = LOCALES.filter((l) => MESSAGES[l.code]);

function deepMerge(base, over) {
	if (typeof base !== 'object' || base === null) return over ?? base;
	const out = Array.isArray(base) ? [...base] : { ...base };
	for (const [k, v] of Object.entries(over ?? {})) {
		out[k] = typeof v === 'object' && v !== null && !Array.isArray(v) ? deepMerge(base[k] ?? {}, v) : v;
	}
	return out;
}

/** Messages for a language with English filling any key not translated yet. */
export function messagesFor(lang) {
	return deepMerge(MESSAGES[DEFAULT_LOCALE], MESSAGES[lang] ?? {});
}
