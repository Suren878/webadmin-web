// Passkeys (Face ID, Touch ID, a phone nearby) for signing in and for adding keys.
import { api } from './api.js';

const enc = (buf) => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const dec = (s) => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4)), (c) => c.charCodeAt(0));

export const supported = () => !!(window.PublicKeyCredential && navigator.credentials?.create);

export function why(e) {
	if (e?.name === 'NotAllowedError') return 'Вход отменён или время вышло. Попробуйте ещё раз.';
	if (e?.name === 'InvalidStateError') return 'Этот ключ уже добавлен.';
	return e?.message || 'Не получилось, попробуйте ещё раз.';
}

function device() {
	const u = navigator.userAgent;
	return /iPhone/.test(u) ? 'iPhone' : /iPad/.test(u) ? 'iPad' : /Macintosh/.test(u) ? 'Mac' : /Android/.test(u) ? 'Android' : /Windows/.test(u) ? 'Windows' : '';
}

export async function signIn() {
	const o = await api('/auth/options', { method: 'POST', body: {} });
	const cred = /** @type {any} */ (await navigator.credentials.get({ publicKey: { challenge: dec(o.challenge), rpId: o.rpId, timeout: o.timeout, userVerification: 'required' } }));
	const r = cred.response;
	await api('/auth/sign-in', {
		method: 'POST',
		body: { id: enc(cred.rawId), clientDataJSON: enc(r.clientDataJSON), authenticatorData: enc(r.authenticatorData), signature: enc(r.signature) }
	});
}

/**
 * Confirms a weighty action with a passkey of the person signed in (the server asks for it when
 * the key was not used in the last ten minutes): see `ConfirmKey.svelte`.
 */
export async function confirmKey() {
	const o = await api('/auth/confirm-options', { method: 'POST', body: {} });
	const allowCredentials = (o.allow ?? []).map((id) => ({ type: 'public-key', id: dec(id) }));
	const cred = /** @type {any} */ (await navigator.credentials.get({ publicKey: { challenge: dec(o.challenge), rpId: o.rpId, timeout: o.timeout, userVerification: 'required', allowCredentials } }));
	const r = cred.response;
	await api('/auth/confirm', {
		method: 'POST',
		body: { id: enc(cred.rawId), clientDataJSON: enc(r.clientDataJSON), authenticatorData: enc(r.authenticatorData), signature: enc(r.signature) }
	});
}

/**
 * A new passkey: for oneself (signed in), by the first admin's link, or by an invitation.
 * @param {{ setup?: string, invite?: string, who?: string }} [how] who — the first admin's name
 */
export async function makeKey(how = {}) {
	const o = await api('/auth/new-options', { method: 'POST', body: how });
	const cred = /** @type {any} */ (
		await navigator.credentials.create({
			publicKey: {
				challenge: dec(o.challenge),
				rp: o.rp,
				user: { id: dec(o.user.id), name: o.user.name, displayName: o.user.displayName },
				pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
				timeout: o.timeout,
				attestation: 'none',
				authenticatorSelection: { residentKey: 'required', requireResidentKey: true, userVerification: 'required' },
				excludeCredentials: o.exclude.map((id) => ({ type: 'public-key', id: dec(id) }))
			}
		})
	);
	const r = cred.response;
	const d = device();
	return api('/auth/new', {
		method: 'POST',
		body: {
			...how,
			id: enc(cred.rawId),
			clientDataJSON: enc(r.clientDataJSON),
			authenticatorData: enc(r.getAuthenticatorData()),
			publicKey: enc(r.getPublicKey()),
			alg: r.getPublicKeyAlgorithm(),
			name: d ? 'Ключ на ' + d : ''
		}
	});
}
