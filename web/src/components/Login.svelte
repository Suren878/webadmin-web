<script>
	// Signing in with a passkey; and the two links that make one: the first admin's (#setup=…,
	// printed by the server) and an invitation (#invite=…, made by an admin).
	import { to } from '../lib/router.svelte.js';
	import { app, loadAuth, loadSites, loadGsc, loadUpdate } from '../lib/state.svelte.js';
	import { api } from '../lib/api.js';
	import { date } from '../lib/format.js';
	import { signIn, makeKey, supported, why } from '../lib/passkey.js';
	import Icon, { I } from './Icon.svelte';

	const link = new URLSearchParams(location.hash.slice(1));
	const setup = link.get('setup') || '';
	const code = link.get('invite') || '';
	if (setup || code) history.replaceState(null, '', location.pathname + location.search);

	let busy = $state(false);
	let message = $state('');
	/** the first admin's name */
	let name = $state('');
	/** whom the invitation is for ({ name, role, until }); false — it does not work */
	let invite = $state(/** @type {any} */ (null));
	if (code) {
		api('/auth/invite', { method: 'POST', body: { invite: code } }).then(
			(v) => (invite = v),
			() => (invite = false)
		);
	}
	const ROLE_TEXT = {
		admin: 'админом: сайты, серверы, Google Search Console и участники',
		manager: 'менеджером: статьи и переводы, посещаемость, SEO'
	};

	async function run(job) {
		busy = true;
		message = '';
		try {
			await job();
			await loadAuth();
			if (app.signedIn) {
				await loadSites();
				loadGsc();
				loadUpdate();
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
		<div class="logo"><img src={to('/favicon.svg')} alt="" width="44" height="44" /></div>
		{#if !supported()}
			<h1>WebAdmin</h1>
			<p class="muted">Этот браузер не умеет входить по ключу доступа. Откройте админку в Safari, Chrome или Edge.</p>
		{:else if !here}
			<h1>WebAdmin</h1>
			<p class="muted">Ключи доступа работают только на адресе админки по https (или на localhost). Откройте админку по её основному адресу.</p>
		{:else if code}
			{#if invite === null}
				<span class="spinner"></span>
			{:else if invite}
				<h1>Приглашение в WebAdmin</h1>
				<p class="muted">{invite.name}, вас пригласили {ROLE_TEXT[invite.role] ?? ''}.</p>
				<p class="muted">Создайте ключ доступа: он сохранится на этом устройстве (Face ID, Touch ID или телефон рядом). Пароль не нужен, дальше вход — этим ключом.</p>
				<button class="btn primary big" disabled={busy} onclick={() => run(() => makeKey({ invite: code }))}>
					{#if busy}<span class="spinner"></span>{:else}<Icon d={I.key} size={18} />{/if}
					Создать ключ и войти
				</button>
				<p class="faint small">Ссылка одноразовая, действует до {date(invite.until * 1000)}</p>
			{:else}
				<h1>Ссылка не действует</h1>
				<p class="muted">Приглашение уже использовано, отменено или устарело. Попросите у админа новую ссылку.</p>
				{#if hasKeys}
					<button class="btn big" disabled={busy} onclick={() => run(signIn)}><Icon d={I.key} size={18} />Войти с ключом</button>
				{/if}
			{/if}
		{:else if setup && !hasKeys}
			<h1>Первый вход</h1>
			<p class="muted">Вы — первый админ. Создайте ключ доступа: он сохранится на этом устройстве (Face ID, Touch ID или телефон рядом). Пароль не нужен.</p>
			<label class="field who">
				<span class="label">Как вас зовут</span>
				<input class="input" maxlength="60" placeholder="Например, Сурен" autocomplete="name" bind:value={name} />
			</label>
			<button class="btn primary big" disabled={busy} onclick={() => run(() => makeKey({ setup, who: name }))}>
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
			<p class="muted">Ключа для входа ещё нет. Ссылку, которая создаёт первый ключ, печатает установка (install.sh) и сервер админки при запуске.</p>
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
	.error-box,
	.who {
		width: 100%;
	}
	.who {
		text-align: left;
	}
	.small {
		font-size: 12.5px;
	}
</style>
