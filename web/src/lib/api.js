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

/**
 * A weighty action the server wants confirmed with the passkey (`confirm` in its answer): one
 * dialog for all that wait (`ConfirmKey.svelte` answers `app.confirming`), then they are sent again.
 * @type {Promise<void> | null}
 */
let confirming = null;
function confirmed() {
	confirming ??= new Promise((resolve, reject) => {
		app.confirming = { resolve: () => resolve(), reject: () => reject(new ApiError(403, 'Действие не подтверждено ключом входа')) };
	}).finally(() => {
		confirming = null;
		app.confirming = null;
	});
	return confirming;
}

async function request(path, method, body, signal, again = true) {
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
	if (res.status === 403 && data?.confirm && again) {
		await confirmed();
		return request(path, method, body, signal, false);
	}
	if (!res.ok) throw new ApiError(res.status, data?.error || `Сервер ответил ${res.status}`);
	return data;
}

/** A site server's admin API, through the admin: `serverApi(1, 'articles?site=tools')`. */
export const serverApi = (server, path, o) => api(`/s/${server}/${path}`, o);
