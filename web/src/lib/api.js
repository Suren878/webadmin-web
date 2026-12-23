// Talking to the admin's server. Errors carry the server's own words (Russian, ready to show).
import { untrack } from 'svelte';
import { app } from './state.svelte.js';
import { BASE } from './router.svelte.js';

export class ApiError extends Error {
	constructor(status, message) {
		super(message);
		this.status = status;
	}
}

/**
 * @param {string} path after /api
 * @param {{ method?: string, body?: unknown, signal?: AbortSignal, quiet?: boolean }} [o] quiet: no loading bar
 */
export async function api(path, { method = 'GET', body, signal, quiet = false } = {}) {
	// counted outside of any effect that calls this: reading the counter there would loop
	if (!quiet) untrack(() => app.busy++);
	try {
		return await request(path, method, body, signal);
	} finally {
		if (!quiet) untrack(() => app.busy--);
	}
}

async function request(path, method, body, signal) {
	let res;
	try {
		res = await fetch(BASE + '/api' + path, {
			method,
			signal,
			cache: 'no-store',
			credentials: 'same-origin',
			headers: body === undefined ? { accept: 'application/json' } : { accept: 'application/json', 'content-type': 'application/json' },
			body: body === undefined ? undefined : JSON.stringify(body)
		});
	} catch (e) {
		if (e?.name === 'AbortError') throw e;
		throw new ApiError(0, 'Нет связи с админкой. Проверьте интернет и попробуйте ещё раз.');
	}
	let data = null;
	try {
		data = await res.json();
	} catch {
		data = null;
	}
	if (res.status === 401 && !path.startsWith('/auth/')) app.signedIn = false;
	if (!res.ok) throw new ApiError(res.status, data?.error || `Сервер ответил ${res.status}`);
	return data;
}

/** A site server's admin API, through the admin: `serverApi(1, 'articles?site=tools')`. */
export const serverApi = (server, path, o) => api(`/s/${server}/${path}`, o);
