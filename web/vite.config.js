// The admin's page: one Svelte app, built into dist/ and served by the admin's Rust server.
// In development the page runs on Vite (:5175) and asks the server (:8090) for /api.
// BASE_PATH=/webadmin builds it for an admin under that path (the server gets the same BASE_PATH).
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

const inner = (process.env.BASE_PATH || '').trim().replace(/^\/+|\/+$/g, '');
const base = inner ? `/${inner}` : '';

export default defineConfig({
	base: base + '/',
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
});
