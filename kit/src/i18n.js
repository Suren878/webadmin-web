import { getContext, setContext } from 'svelte';
import { localePath } from './locales.js';

const KEY = Symbol('i18n');

function lookup(dict, key) {
	return key.split('.').reduce((o, k) => (o == null ? undefined : o[k]), dict);
}

/** Build a translator from one language's messages (already merged with the English fallback). */
export function createT(messages) {
	return (key, vars) => {
		let s = lookup(messages, key);
		if (typeof s !== 'string') return key;
		if (vars) for (const [k, v] of Object.entries(vars)) s = s.replaceAll(`{${k}}`, String(v));
		return s;
	};
}

/** @param {{ lang: string, dir: string, t: (key: string, vars?: object) => string, path: (p: string) => string, toolPath: (slug: string) => string }} value */
export function setI18n(value) {
	setContext(KEY, value);
}

/** @returns {{ lang: string, dir: string, t: (key: string, vars?: object) => string, path: (p: string) => string, toolPath: (slug: string) => string }} */
export function useI18n() {
	return getContext(KEY);
}

/**
 * Sets the page's language for everything under a site's language layout, from its data (which
 * changes when the reader moves to another language). Called by that layout itself: pages are its
 * children, not the frame's.
 * @param {() => { lang: string, dir: string, messages: any }} get the layout's data
 * @param {(id: string) => string} toolPath the address of a tool in this language
 */
export function provideI18n(get, toolPath) {
	/** @type {any} */
	let seen;
	/** @type {(key: string, vars?: object) => string} */
	let t = (key) => key;
	const tr = () => {
		const m = get().messages;
		if (m !== seen) {
			seen = m;
			t = createT(m);
		}
		return t;
	};
	setI18n({
		get lang() {
			return get().lang;
		},
		get dir() {
			return get().dir;
		},
		t: (key, vars) => tr()(key, vars),
		path: (p) => localePath(get().lang, p),
		toolPath
	});
}
