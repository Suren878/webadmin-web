<script>
	import { app, loadAuth, loadSites, loadGsc } from '../lib/state.svelte.js';
	import { signIn, makeKey, supported, why } from '../lib/passkey.js';
	import Icon, { I } from './Icon.svelte';

	const setup = new URLSearchParams(location.hash.slice(1)).get('setup') || '';
	if (setup) history.replaceState(null, '', location.pathname + location.search);

	let busy = $state(false);
	let message = $state('');

	async function run(job) {
		busy = true;
		message = '';
		try {
			await job();
			await loadAuth();
			if (app.signedIn) {
				await loadSites();
				loadGsc();
			}
		} catch (e) {
			message = why(e);
		} finally {
			busy = false;
		}
	}

	const hasKeys = $derived(!!app.auth?.hasKeys);
	const here = $derived(app.auth?.passkeysHere !== false);
</script>

<main class="login">
	<div class="card">
		<div class="logo"><img src="/favicon.svg" alt="" width="44" height="44" /></div>
		{#if !supported()}
			<h1>WebAdmin</h1>
			<p class="muted">Этот браузер не умеет входить по ключу доступа. Откройте админку в Safari, Chrome или Edge.</p>
		{:else if !here}
			<h1>WebAdmin</h1>
			<p class="muted">Ключи доступа работают только на адресе админки по https (или на localhost). Откройте админку по её основному адресу.</p>
		{:else if setup && !hasKeys}
			<h1>Первый вход</h1>
			<p class="muted">Создайте ключ доступа: он сохранится в связке ключей этого устройства (Face ID, Touch ID или телефон рядом). Пароль не нужен.</p>
			<button class="btn primary big" disabled={busy} onclick={() => run(() => makeKey(setup))}>
				{#if busy}<span class="spinner"></span>{:else}<Icon d={I.key} size={18} />{/if}
				Создать ключ и войти
			</button>
		{:else if hasKeys}
			<h1>Вход в админку</h1>
			<p class="muted">По ключу доступа: Face ID, Touch ID или телефон рядом.</p>
			<button class="btn primary big" disabled={busy} onclick={() => run(signIn)}>
				{#if busy}<span class="spinner"></span>{:else}<Icon d={I.key} size={18} />{/if}
				Войти с ключом
			</button>
		{:else}
			<h1>WebAdmin</h1>
			<p class="muted">Ключа для входа ещё нет. Ссылку, которая создаёт первый ключ, сервер админки пишет в свой журнал при запуске.</p>
		{/if}
		{#if message}<p class="error-box">{message}</p>{/if}
	</div>
</main>

<style>
	.login {
		min-height: 100vh;
		display: grid;
		place-items: center;
		padding: 24px;
		background: radial-gradient(800px 500px at 50% 20%, var(--accent-wash), transparent);
	}
	.card {
		width: min(400px, 100%);
		padding: 32px 28px;
		border-radius: 22px;
		background: var(--card);
		border: 1px solid var(--hairline);
		box-shadow: var(--shadow);
		text-align: center;
		display: grid;
		gap: 14px;
		justify-items: center;
	}
	.logo img {
		display: block;
	}
	p {
		margin: 0;
	}
	.big {
		height: 42px;
		padding: 0 18px;
		font-size: 15px;
		width: 100%;
	}
	.error-box {
		width: 100%;
	}
</style>
