// GET for the site's src/routes/manifest.webmanifest/+server.js: name, icons and colors when the
// site is added to a home screen (the icons are the site's static/icon-192.png, icon-512.png and
// favicon.svg).
import { SITE } from '../site.js';
import { DEFAULT_LOCALE } from '../locales.js';
import { getPage } from '../server/content.js';
import { messagesFor } from '../server/i18n.js';

export function GET() {
	const body = {
		name: SITE.name,
		short_name: SITE.name,
		start_url: '/',
		scope: '/',
		display: 'standalone',
		background_color: '#0b0b0c',
		theme_color: SITE.themeColor ?? '#0b0b0c',
		description: getPage(DEFAULT_LOCALE, 'tools', 'home')?.meta.description ?? messagesFor(DEFAULT_LOCALE).meta?.homeDescription ?? '',
		icons: [
			{ src: '/icon-192.png', sizes: '192x192', type: 'image/png' },
			{ src: '/icon-512.png', sizes: '512x512', type: 'image/png' },
			{ src: '/favicon.svg', sizes: 'any', type: 'image/svg+xml' }
		]
	};
	return new Response(JSON.stringify(body, null, 2), { headers: { 'Content-Type': 'application/manifest+json' } });
}
