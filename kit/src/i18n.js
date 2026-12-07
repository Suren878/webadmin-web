import { getContext, setContext } from 'svelte';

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
