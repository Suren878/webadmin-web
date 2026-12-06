<script>
	// The servers the admin manages, Google Search Console, the people (these three for admins) and
	// one's own passkeys; shown in the settings dialog (`part` scrolls to a section: 'google', 'keys').
	import { to } from '../lib/router.svelte.js';
	import { onMount } from 'svelte';
	import { api } from '../lib/api.js';
	import { app, loadSites, toast, isAdmin, ROLE } from '../lib/state.svelte.js';
	import { makeKey, why } from '../lib/passkey.js';
	import { ago, date, plural } from '../lib/format.js';
	import Icon, { I } from '../components/Icon.svelte';
	import GoogleSettings from './seo/GoogleSettings.svelte';
	import People from './People.svelte';
	import AiSettings from './AiSettings.svelte';

	/** @type {{ part?: string }} */
	let { part = '' } = $props();

	let keys = $state(/** @type {any[] | null} */ (null));
	let adding = $state(false);
	let form = $state({ name: '', url: '', key: '' });
	let busy = $state('');
	let editing = $state(/** @type {any} */ (null));

	async function loadKeys() {
		try {
			keys = (await api('/keys')).keys;
		} catch (e) {
			toast(e.message, 'error');
		}
	}
	onMount(() => {
		if (part === 'keys') setTimeout(() => document.getElementById('keys')?.scrollIntoView({ behavior: 'smooth', block: 'start' }), 250);
		loadKeys();
		loadSites();
	});

	async function addServer(e) {
		e.preventDefault();
		busy = 'add';
		try {
			const v = await api('/servers', { method: 'POST', body: form });
			toast(`Сервер подключён: ${v.sites.length} ${plural(v.sites.length, 'сайт', 'сайта', 'сайтов')}`);
			form = { name: '', url: '', key: '' };
			adding = false;
			await loadSites();
		} catch (err) {
			toast(err.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function saveServer(e) {
		e.preventDefault();
		busy = 'edit';
		try {
			await api(`/servers/${editing.id}`, { method: 'POST', body: { name: editing.name, url: editing.url, key: editing.key || undefined } });
			toast('Сохранено');
			editing = null;
			await loadSites();
		} catch (err) {
			toast(err.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function removeServer(s) {
		if (!confirm(`Отключить сервер «${s.name}»? Сам сервер и его сайты не изменятся — админка просто забудет его адрес и ключ.`)) return;
		try {
			await api(`/servers/${s.id}`, { method: 'DELETE' });
			toast('Сервер отключён');
			await loadSites();
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function newKey() {
		busy = 'key';
		try {
			const v = await makeKey();
			toast(`Ключ добавлен: ${v.name}`);
			await loadKeys();
		} catch (e) {
			toast(why(e), 'error');
		} finally {
			busy = '';
		}
	}

	async function renameKey(k, name) {
		if (!name.trim() || name.trim() === k.name) return;
		try {
			await api(`/keys/${encodeURIComponent(k.id)}`, { method: 'POST', body: { name } });
			await loadKeys();
			if (k.current) app.auth = await api('/auth/state');
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function removeKey(k) {
		if (!confirm(`Удалить ключ «${k.name}»? Им больше нельзя будет войти.`)) return;
		try {
			await api(`/keys/${encodeURIComponent(k.id)}`, { method: 'DELETE' });
			toast('Ключ удалён');
			await loadKeys();
		} catch (e) {
			toast(e.message, 'error');
		}
	}
</script>

<div class="settings">
	{#if isAdmin()}
	<section class="panel">
		<div class="panel-head">
			<h2>Серверы сайтов</h2>
			{#if !adding}<button class="btn small" onclick={() => ((adding = true), (editing = null))}><Icon d={I.plus} size={14} />Подключить</button>{/if}
		</div>
		<div class="panel-body">
			{#if adding}
				<form class="form" onsubmit={addServer}>
					<p class="muted small">Сервер сайтов отдаёт статьи и посещаемость админке по ключу. Задайте на нём переменную <span class="mono">ADMIN_API_KEY</span> (например, <span class="mono">openssl rand -hex 32</span>), перезапустите его и введите тот же ключ здесь.</p>
					<label class="field"><span class="label">Адрес сервера</span><input class="input" required placeholder="https://pdfmx.com" bind:value={form.url} /></label>
					<label class="field"><span class="label">Ключ API</span><input class="input mono" required type="password" autocomplete="off" bind:value={form.key} /></label>
					<label class="field"><span class="label">Название (необязательно)</span><input class="input" placeholder="Основной сервер" bind:value={form.name} /></label>
					<div class="row">
						<button class="btn primary" disabled={busy === 'add'}>{#if busy === 'add'}<span class="spinner"></span>Проверяю…{:else}Проверить и подключить{/if}</button>
						<button type="button" class="btn ghost" onclick={() => (adding = false)}>Отмена</button>
					</div>
				</form>
			{/if}
			{#each app.servers ?? [] as s (s.id)}
				<div class="srv">
					{#if editing?.id === s.id}
						<form class="form" onsubmit={saveServer}>
							<label class="field"><span class="label">Название</span><input class="input" bind:value={editing.name} /></label>
							<label class="field"><span class="label">Адрес</span><input class="input" bind:value={editing.url} /></label>
							<label class="field"><span class="label">Новый ключ API (оставьте пустым, чтобы не менять)</span><input class="input mono" type="password" autocomplete="off" bind:value={editing.key} /></label>
							<div class="row">
								<button class="btn primary" disabled={busy === 'edit'}>Сохранить</button>
								<button type="button" class="btn ghost" onclick={() => (editing = null)}>Отмена</button>
							</div>
						</form>
					{:else}
						<div class="srv-head">
							<Icon d={I.server} size={18} />
							<div class="ellipsis grow">
								<div class="strong">{s.name}</div>
								<div class="faint small ellipsis">{s.url}</div>
							</div>
							<button class="btn ghost small" onclick={() => ((editing = { id: s.id, name: s.name, url: s.url, key: '' }), (adding = false))}>Изменить</button>
							<button class="btn ghost small danger" onclick={() => removeServer(s)}>Отключить</button>
						</div>
						{#if s.error}
							<div class="error-box small">{s.error}</div>
						{:else}
							<div class="sites">
								{#each s.sites as site (site.host + (site.manifest?.id ?? ''))}
									<a class="site" href={to(`/traffic/${s.id}/${site.manifest?.id ?? site.host}`)}>
										<span class="dot ok"></span>
										<span class="strong">{site.manifest?.name ?? site.host}</span>
										<span class="faint">{site.host || site.base}</span>
										{#if site.error}<span class="pill warn" title={site.error}>нет _site.json</span>{/if}
									</a>
								{/each}
							</div>
						{/if}
					{/if}
				</div>
			{:else}
				{#if !adding}<div class="empty">Серверов пока нет</div>{/if}
			{/each}
		</div>
	</section>

	<GoogleSettings focus={part === 'google'} />

	<People />

	<AiSettings />
	{/if}

	<section class="panel" id="keys">
		<div class="panel-head">
			<h2>Мои ключи входа</h2>
			<button class="btn small" disabled={busy === 'key'} onclick={newKey}><Icon d={I.key} size={14} />Добавить ключ</button>
		</div>
		<div class="panel-body">
			<p class="muted small">
				{app.auth?.person ?? ''} · {ROLE[app.auth?.role] ?? ''}. Ключ доступа (passkey) живёт в связке ключей устройства или менеджере паролей: добавьте ключ с каждого устройства, с которого
				входите.{#if !isAdmin()} Серверы, Google Search Console и участников настраивает админ.{/if}
			</p>
			{#each keys ?? [] as k (k.id)}
				<div class="key">
					<Icon d={I.key} size={16} />
					<div class="grow">
						<div class="strong"><input class="name" value={k.name} maxlength="60" size={Math.max(6, k.name.length + 1)} aria-label="Название ключа" title="Переименовать" onchange={(e) => renameKey(k, e.currentTarget.value)} /> {#if k.current}<span class="pill accent">этот браузер</span>{/if}</div>
						<div class="faint small">создан {date(k.created)}{k.used ? ` · последний вход ${ago(k.used)}` : ''}{k.here ? '' : ` · для ${k.site}`}</div>
					</div>
					<button class="btn ghost icon danger" title="Удалить ключ" onclick={() => removeKey(k)}><Icon d={I.trash} size={15} /></button>
				</div>
			{/each}
		</div>
	</section>
</div>

<style>
	section.panel,
	.settings :global(#google),
	.settings :global(#people) {
		margin-bottom: 16px;
	}
	.small {
		font-size: 12.5px;
	}
	.strong {
		font-weight: 600;
	}
	.grow {
		flex: 1;
		min-width: 0;
	}
	.form {
		display: grid;
		gap: 12px;
		padding: 4px 0 16px;
	}
	.form p {
		margin: 0;
	}
	.row {
		display: flex;
		gap: 8px;
	}
	.srv {
		padding: 12px 0;
		border-top: 1px solid var(--hairline);
		display: grid;
		gap: 10px;
	}
	.srv:first-child {
		border-top: 0;
	}
	.srv-head {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.sites {
		display: grid;
		gap: 2px;
		padding-left: 28px;
	}
	.site {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 5px 8px;
		border-radius: 8px;
		font-size: 13px;
	}
	.site:hover {
		background: var(--hover);
	}
	.key {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 10px 0;
		border-top: 1px solid var(--hairline);
	}
	.name {
		max-width: 70%;
		padding: 2px 6px;
		margin-left: -6px;
		border: 1px solid transparent;
		border-radius: 6px;
		background: none;
		color: inherit;
		font: inherit;
	}
	.name:hover {
		border-color: var(--line);
	}
	.name:focus {
		outline: none;
		border-color: var(--accent);
		background: var(--field-bg);
	}
	@media (max-width: 600px) {
		.srv-head {
			flex-wrap: wrap;
			row-gap: 4px;
		}
		.srv-head .grow {
			flex-basis: calc(100% - 28px);
		}
		.srv-head .btn:first-of-type {
			margin-left: 20px;
		}

	}
</style>
