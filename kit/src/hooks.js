// The site's src/hooks.server.js re-exports `handle`: it puts the page language and
// direction on <html> at prerender time.
import { LOCALE_BY_CODE, DEFAULT_LOCALE } from './locales.js';

export async function handle({ event, resolve }) {
	const locale = LOCALE_BY_CODE[event.params?.lang ?? DEFAULT_LOCALE] ?? LOCALE_BY_CODE[DEFAULT_LOCALE];
	return resolve(event, {
		transformPageChunk: ({ html }) => html.replace('%lang%', locale.hreflang).replace('%dir%', locale.dir)
	});
}
