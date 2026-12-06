// The admin's page: one Svelte app, built into dist/ and served by the admin's Rust server.
// In development the page runs on Vite (:5175) and asks the server (:8090) for /api.
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
	plugins: [svelte()],
	server: {
		proxy: { '/api': { target: 'http://127.0.0.1:8090', changeOrigin: false } }
	},
	build: {
		target: 'es2022',
		assetsDir: 'assets',
		cssCodeSplit: false,
		modulePreload: { polyfill: false }
	}
});
