// The languages of the site being built, in the order of its site.config.js (all of them when it
// lists none). A language goes live as soon as messages/<code>.json exists; a page goes live in a
// language as soon as content/<code>/<type>/<slug>.md exists. The default language (the source,
// English) lives at the site root, the others under /<code>/.
import SITE from '#site';
import { LANGUAGES, LANGUAGE_BY_CODE } from './languages.js';

export const DEFAULT_LOCALE = SITE.defaultLang ?? 'en';

export const LOCALES = SITE.languages ? SITE.languages.map((code) => LANGUAGE_BY_CODE[code]).filter(Boolean) : LANGUAGES;

export const LOCALE_BY_CODE = Object.fromEntries(LOCALES.map((l) => [l.code, l]));

/** URL prefix for a language: '' for the default one, '/ru' for Russian. */
export function prefix(lang) {
	return lang === DEFAULT_LOCALE ? '' : `/${lang}`;
}

/** Path of a page in a language. `path` starts and ends with '/'. */
export function localePath(lang, path = '/') {
	return `${prefix(lang)}${path}`;
}
