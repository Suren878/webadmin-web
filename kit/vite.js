// The Vite plugin every site puts in its vite.config.js. It points `#site` at the site's own
// site.config.js, so the shared code knows the name, address and languages of the site it builds.
import path from 'node:path';

/** Origins the site's CSP must allow for analytics: none, the visits go to the site's own server. */
export const cspSources = () => [];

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
		}
	};
}
