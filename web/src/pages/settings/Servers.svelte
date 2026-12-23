<script>
	// The site servers the admin manages (for admins): their address and API key, and their sites.
	import { onMount } from 'svelte';
	import { to } from '../../lib/router.svelte.js';
	import { api } from '../../lib/api.js';
	import { app, loadSites, toast } from '../../lib/state.svelte.js';
	import { plural } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let adding = $state(false);
	let form = $state({ name: '', url: '', key: '' });
	let busy = $state('');
	let editing = $state(/** @type {any} */ (null));

	onMount(loadSites);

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
</script>

<section class="panel" id="servers">
	<div class="panel-head">
		<h2>Серверы сайтов</h2>
		{#if !adding}<button class="btn small" onclick={() => ((adding = true), (editing = null))}><Icon d={I.plus} size={14} />Подключить</button>{/if}
	</div>
	<div class="panel-body">
		{#if adding}
			<form class="form" onsubmit={addServer}>
				<p class="muted small">Сервер сайтов отдаёт статьи и посещаемость админке по ключу. Задайте на нём переменную <span class="mono">ADMIN_API_KEY</span> (например, <span class="mono">openssl rand -hex 32</span>), перезапустите его и введите тот же ключ здесь.</p>
				<label class="field"><span class="label">Адрес сервера</span><input class="input" required placeholder="https://tools.example.com" bind:value={form.url} /></label>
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

<style>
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
