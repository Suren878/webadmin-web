// The admin's page: one Svelte app, built into dist/ and served by the admin's Rust server.
// In development the page runs on Vite (:5175) and asks the server (:8090) for /api.
// `npm run build` does not fix the page's address: it carries a placeholder there, which the
// server replaces with its own BASE_PATH when it starts (server/src/page.rs), so one build works
// under any path. BASE_PATH=/webadmin builds it (and runs it in development) for that path only.
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const inner = (process.env.BASE_PATH || '').trim().replace(/^\/+|\/+$/g, '');
const base = inner ? `/${inner}` : '';
/** the same as `PLACEHOLDER` in server/src/page.rs */
const PLACEHOLDER = '/__webadmin_base__/';

export default defineConfig(({ command }) => ({
	base: inner || command !== 'build' ? base + '/' : PLACEHOLDER,
	plugins: [svelte()],
	server: {
		proxy: { [base + '/api']: { target: 'http://127.0.0.1:8090', changeOrigin: false } },
		// the article editor takes the SEO checks from the kit (../kit/src/seo-lint.js)
		fs: { allow: ['.', '../kit/src'] }
	},
	build: {
		target: 'es2022',
		assetsDir: 'assets',
		cssCodeSplit: false,
		modulePreload: { polyfill: false }
	}
}));
