// Server-only: what every page of a site needs from its language layout. A site's
// [[lang=locale]]/+layout.server.js returns this plus its own: { ...layoutData(params.lang), … }.
import { error } from '@sveltejs/kit';
import { messagesFor, LIVE_LOCALES } from './i18n.js';
import { LOCALE_BY_CODE, DEFAULT_LOCALE } from '../locales.js';

export function layoutData(lang = DEFAULT_LOCALE) {
	if (!LIVE_LOCALES.some((l) => l.code === lang)) error(404, 'Not found');
	return {
		lang,
		dir: LOCALE_BY_CODE[lang].dir,
		hreflang: LOCALE_BY_CODE[lang].hreflang,
		messages: messagesFor(lang),
		// every live language under its own name
		live: LIVE_LOCALES.map(({ code, name, hreflang }) => ({ code, name, hreflang })),
		// "this page is in your language": each language's own sentence, for the banner
		langTexts: Object.fromEntries(LIVE_LOCALES.map((l) => [l.hreflang.toLowerCase(), { text: messagesFor(l.code).lang.banner, open: messagesFor(l.code).lang.open }]))
	};
}
