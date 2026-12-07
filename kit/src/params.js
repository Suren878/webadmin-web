// Route parameter matchers for the site's src/params/index.js. SvelteKit loads that file with
// plain Node at build time, where `#site` does not resolve, so the site passes its config in.
// In SvelteKit 3 a matcher returns the value to accept it and `undefined` to reject it.
import { LANGUAGES } from './languages.js';

/** Matcher for a non-default language prefix such as `ru` or `zh-tw`. */
export function localeParam(site) {
	const def = site.defaultLang ?? 'en';
	const codes = new Set((site.languages ?? LANGUAGES.map((l) => l.code)).filter((c) => c !== def));
	return (param) => (codes.has(param) ? param : undefined);
}

/** Matcher for the IndexNow key file's name, /<key>.txt (none without `indexNowKey`). */
export function indexNowParam(site) {
	return (param) => (site.indexNowKey && param === site.indexNowKey ? param : undefined);
}
