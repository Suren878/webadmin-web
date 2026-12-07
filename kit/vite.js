// The Vite side of the kit. `siteConfig(site, …)` is a site's whole vite.config.js: SvelteKit with
// the static adapter, every page × language prerendered, one CSP for all the sites, and `siteKit()`,
// which points `#site` at the site's own site.config.js (so the shared code knows the name,
// address and languages of the site it builds) and serves /theme.js (the theme before first paint).
import fs from 'node:fs';
import path from 'node:path';
import { sveltekit } from '@sveltejs/kit/vite';
import adapter from '@sveltejs/adapter-static';
import { prerenderEntries, prerenderErrors } from './scripts/entries.js';

const THEME = fs.readFileSync(new URL('./src/ui/theme.js', import.meta.url), 'utf8');

export function siteKit({ config = 'site.config.js' } = {}) {
	return {
		name: 'site-kit',
		config(c) {
			const root = path.resolve(c.root ?? process.cwd());
			return {
				resolve: { alias: { '#site': path.join(root, config) } },
				// bundle the kit into the server build, where the alias applies (Node knows no `#site`)
				ssr: { noExternal: ['@sites/kit'] }
			};
		},
		configureServer(server) {
			server.middlewares.use('/theme.js', (_req, res) => {
				res.setHeader('content-type', 'text/javascript; charset=utf-8');
				res.end(THEME);
			});
		},
		generateBundle() {
			this.emitFile({ type: 'asset', fileName: 'theme.js', source: THEME });
		}
	};
}

/** The CSP of every site: the page talks only to its own origin; files people bring are blob: URLs. */
const CSP = {
	'default-src': ['self'],
	'script-src': ['self'],
	'worker-src': ['self', 'blob:'],
	'img-src': ['self', 'data:', 'blob:'],
	'media-src': ['self', 'blob:'],
	// the editors set fonts, colors and sizes as inline styles
	'style-src': ['self', 'unsafe-inline'],
	'font-src': ['self'],
	'connect-src': ['self', 'blob:', 'data:'],
	'object-src': ['none'],
	'base-uri': ['self'],
	'form-action': ['self']
};

/**
 * A site's whole Vite config.
 * @param {any} site its site.config.js
 * @param {{ plugins?: any[], csp?: Record<string, string[]>, vite?: Record<string, any> }} [o]
 *   `plugins`: the site's own (before SvelteKit's); `csp`: sources added to the shared CSP
 *   (`{ 'script-src': ['wasm-unsafe-eval'] }`); `vite`: more Vite settings.
 */
export function siteConfig(site, { plugins = [], csp = {}, vite = {} } = {}) {
	const directives = Object.fromEntries(Object.entries(CSP).map(([k, v]) => [k, [...v, ...(csp[k] ?? [])]]));
	for (const [k, v] of Object.entries(csp)) directives[k] ??= v;
	return {
		plugins: [
			siteKit(),
			...plugins,
			sveltekit({
				adapter: adapter({ pages: 'build', assets: 'build', fallback: '404.html', precompress: true }),
				// absolute asset paths: article pages are shells the server serves at other depths
				paths: { relative: false },
				prerender: {
					// every page × every translated language is listed; crawling only adds safety on top
					entries: ['*', ...prerenderEntries(site), ...(site.indexNowKey ? [`/${site.indexNowKey}.txt`] : [])],
					handleHttpError: prerenderErrors(site),
					// in article shells `#tool` is where the tool goes after loading, `#@@toc.id@@` a token
					handleMissingId: ({ path: p, message }) => {
						if (!/\/_shell\//.test(p)) throw new Error(message);
					}
				},
				csp: { mode: 'hash', directives }
			})
		],
		worker: { format: 'es' },
		// fonts stay files: the CSP allows fonts only from this origin, not data: URLs
		build: { target: 'es2022', assetsInlineLimit: (file) => (/\.(woff2?|ttf)$/.test(file) ? false : undefined) },
		...vite
	};
}
