<script>
	// Google Search Console for the admin: the service account's key, the properties it sees, and
	// which property each site is. The first load takes the 16 months Google keeps.
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { app, allSites, loadGsc, toast } from '../../lib/state.svelte.js';
	import { ago, num } from '../../lib/format.js';
	import { shortDate } from '../../lib/seo.js';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ focus?: boolean }} */
	let { focus = false } = $props();

	let key = $state('');
	let busy = $state('');
	let el = $state(/** @type {HTMLElement | null} */ (null));
	let timer = 0;

	const g = $derived(app.gsc);
	const sites = $derived(allSites());
	const rowOf = (s) => g?.sites?.find((x) => x.site === s.key) ?? null;
	const running = $derived((g?.sites ?? []).some((s) => s.progress || s.inspecting));

	// asked again after each answer while something runs
	$effect(() => {
		void g;
		clearTimeout(timer);
		if (running) timer = setTimeout(loadGsc, 2500);
	});

	onMount(() => {
		loadGsc();
		if (focus) setTimeout(() => el?.scrollIntoView({ behavior: 'smooth', block: 'start' }), 250);
		return () => clearTimeout(timer);
	});

	async function connect(e) {
		e.preventDefault();
		busy = 'connect';
		try {
			const v = await api('/gsc/account', { method: 'POST', body: { key } });
			key = '';
			toast(v.properties.length ? `Google подключён: ${v.properties.length} ${v.properties.length === 1 ? 'ресурс' : 'ресурса(ов)'}` : 'Ключ принят, но ресурсов пока нет: добавьте адрес аккаунта в Search Console');
			await loadGsc();
		} catch (err) {
			toast(err.message, 'error');
		} finally {
			busy = '';
		}
	}

	function file(e) {
		const f = e.currentTarget.files?.[0];
		if (!f) return;
		f.text().then((t) => (key = t));
	}

	async function disconnect() {
		if (!confirm('Отключить Google Search Console? Загруженные данные останутся, новые загружаться не будут.')) return;
		try {
			await api('/gsc/account', { method: 'DELETE' });
			await loadGsc();
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function setProperty(s, property) {
		if (!property && !confirm(`Отвязать «${s.name}» от Search Console? Загруженные данные сайта удалятся.`)) {
			await loadGsc();
			return;
		}
		try {
			await api(`/gsc/${s.serverId}/${encodeURIComponent(s.id)}`, { method: 'POST', body: { property } });
			await loadGsc();
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function sync(s) {
		try {
			await api(`/gsc/${s.serverId}/${encodeURIComponent(s.id)}/sync`, { method: 'POST', body: {} });
			setTimeout(loadGsc, 500);
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	function copy(text) {
		navigator.clipboard?.writeText(text).then(() => toast('Скопировано'));
	}
</script>

<section class="panel" id="google" bind:this={el}>
	<div class="panel-head">
		<h2>Google Search Console</h2>
		{#if g?.account}<button class="btn ghost small danger" onclick={disconnect}>Отключить</button>{/if}
	</div>
	<div class="panel-body">
		{#if !g}
			<div class="skeleton" style="height: 80px"></div>
		{:else if !g.account}
			<p class="muted small">
				Админка читает Search Console через сервисный аккаунт Google — отдельного «робота» с доступом только на чтение. Один раз:
			</p>
			<ol class="steps small">
				<li>
					В <a class="link" href="https://console.cloud.google.com/projectcreate" target="_blank" rel="noopener">Google Cloud</a> создайте проект (или возьмите любой) и включите в
					нём <a class="link" href="https://console.cloud.google.com/apis/library/searchconsole.googleapis.com" target="_blank" rel="noopener">Google Search Console API</a>.
				</li>
				<li>
					В разделе <a class="link" href="https://console.cloud.google.com/iam-admin/serviceaccounts" target="_blank" rel="noopener">Сервисные аккаунты</a> создайте аккаунт без ролей,
					откройте его → «Ключи» → «Добавить ключ» → JSON. Скачается файл.
				</li>
				<li>
					В <a class="link" href="https://search.google.com/search-console/users" target="_blank" rel="noopener">Search Console</a> у каждого сайта: «Настройки» → «Пользователи и
					разрешения» → «Добавить пользователя» — адрес аккаунта (client_email из файла), доступ «Ограниченный».
				</li>
				<li>Выберите файл ключа или вставьте его содержимое сюда.</li>
			</ol>
			<form class="form" onsubmit={connect}>
				<label class="field">
					<span class="label">Ключ сервисного аккаунта (JSON)</span>
					<textarea class="textarea mono" rows="4" placeholder={'{ "type": "service_account", … }'} bind:value={key} spellcheck="false"></textarea>
				</label>
				<div class="row">
					<label class="btn ghost small file"><Icon d={I.upload} size={14} />Выбрать файл<input type="file" accept=".json,application/json" onchange={file} /></label>
					<button class="btn primary" disabled={!key.trim() || busy === 'connect'}>{#if busy === 'connect'}<span class="spinner"></span>Проверяю…{:else}Подключить{/if}</button>
				</div>
				<p class="faint small">Ключ хранится только в базе админки и уходит только в Google.</p>
			</form>
		{:else}
			<div class="acct">
				<Icon d={I.key} size={16} />
				<span class="mono ellipsis">{g.account.email}</span>
				<button class="btn ghost icon" title="Скопировать адрес" onclick={() => copy(g.account.email)}><Icon d={I.copy} size={14} /></button>
			</div>
			<p class="faint small">Новый сайт: добавьте этот адрес в «Пользователи и разрешения» его ресурса в Search Console — админка свяжет сайт сама.</p>
			{#if g.propertiesError}<div class="error-box small">{g.propertiesError}</div>{/if}
			<div class="sites">
				{#each sites as s (s.key)}
					{@const r = rowOf(s)}
					<div class="site">
						<div class="s-name">
							<span class="strong">{s.name}</span>
							<span class="faint small ellipsis">{s.origin}</span>
						</div>
						<select class="select" value={r?.property ?? ''} onchange={(e) => setProperty(s, e.currentTarget.value)}>
							<option value="">— не связан —</option>
							{#each g.properties as p (p.url)}<option value={p.url}>{p.url.replace('sc-domain:', 'домен: ')}</option>{/each}
							{#if r && !g.properties.some((p) => p.url === r.property)}<option value={r.property}>{r.property} (нет доступа)</option>{/if}
						</select>
						<div class="s-state small">
							{#if r?.progress}
								<span class="accent"><span class="spinner"></span>загрузка {num(r.progress.done)} из {num(r.progress.total)} дн.</span>
							{:else if r?.error}
								<span class="danger" title={r.error}>ошибка: {r.error}</span>
							{:else if r?.last}
								<span class="faint">с {shortDate(r.first)} по {shortDate(r.last)} · {ago(r.synced)}</span>
							{:else if r}
								<span class="faint">ждёт загрузки</span>
							{/if}
							{#if r && !r.progress}<button class="btn ghost small" onclick={() => sync(s)} title="Загрузить новые дни сейчас"><Icon d={I.refresh} size={13} /></button>{/if}
						</div>
					</div>
				{/each}
			</div>
			<p class="faint small">Данные обновляются сами каждые 6 часов; индексацию каждой страницы админка спрашивает у Google раз в неделю.</p>
		{/if}
	</div>
</section>

<style>
	.small {
		font-size: 12.5px;
	}
	.strong {
		font-weight: 600;
	}
	.steps {
		margin: 0 0 12px;
		padding-left: 20px;
		display: grid;
		gap: 6px;
		color: var(--muted);
		line-height: 1.5;
	}
	.form {
		display: grid;
		gap: 10px;
		padding-bottom: 12px;
	}
	.form p,
	.panel-body > p {
		margin: 0 0 10px;
	}
	.row {
		display: flex;
		gap: 8px;
		align-items: center;
	}
	.file {
		position: relative;
		overflow: hidden;
	}
	.file input {
		position: absolute;
		inset: 0;
		opacity: 0;
		cursor: pointer;
	}
	.acct {
		display: flex;
		align-items: center;
		gap: 8px;
		margin-bottom: 4px;
		font-size: 13px;
		color: var(--muted);
	}
	.acct .mono {
		color: var(--text);
	}
	.sites {
		display: grid;
		margin: 4px 0 12px;
	}
	.site {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 220px) minmax(0, 1fr);
		gap: 12px;
		align-items: center;
		padding: 10px 0;
		border-top: 1px solid var(--hairline);
	}
	.s-name {
		display: grid;
		min-width: 0;
	}
	.site .select {
		height: 32px;
	}
	.s-state {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 6px;
		min-width: 0;
	}
	.s-state > span {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.accent {
		color: var(--accent);
	}
	.danger {
		color: var(--danger);
	}
	@media (max-width: 700px) {
		.site {
			grid-template-columns: minmax(0, 1fr);
			gap: 6px;
		}
		.s-state {
			justify-content: flex-start;
		}
	}
</style>
