<script>
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { app } from '../../lib/state.svelte.js';
	import { ago, plural } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let items = $state(null);
	let error = $state('');
	let sending = $state('');
	let confirm = $state(null);
	let serial = 0;
	let timer;
	let closed = false;

	const key = (s) => s.server + '/' + s.site;
	const short = (sha) => sha?.slice(0, 7);
	const active = (s) => s.pending || s.job?.phase === 'running';
	const actionName = { check: 'Проверка', apply: 'Обновление', rollback: 'Откат' };
	const when = (at) => new Date(at * 1000).toLocaleString('ru-RU');
	const address = (s) => s.origin?.replace(/^https?:\/\//, '') || s.site;

	async function load() {
		const seq = ++serial;
		clearTimeout(timer);
		try {
			const data = await api('/site-updates', { quiet: true });
			if (closed || seq !== serial) return;
			items = data.items;
			// the bell tells of the same list
			app.siteUpdates = data.items;
			error = '';
		} catch (e) {
			if (closed || seq !== serial) return;
			error = e.message;
			if (e.status === 401) return;
		}
		timer = setTimeout(load, items?.some(active) ? 1600 : 30000);
	}
	onMount(() => {
		load();
		return () => { closed = true; clearTimeout(timer); };
	});

	function select(s, action) {
		confirm = { key: key(s), action, current: s.current, commit: action === 'apply' ? s.latest : s.previous };
	}
	async function submit(s, choice) {
		if (sending) return;
		const { action, current, commit } = choice;
		confirm = null;
		sending = key(s);
		let failure = '';
		try {
			await api('/site-updates/' + key(s), { method: 'POST', body: { action, current, commit } });
		} catch (e) {
			failure = e.message;
		}
		await load();
		sending = '';
		if (failure) error = failure;
	}
</script>

<section class="panel" id="site-git">
	<div class="panel-head"><h2>Обновления сайтов из Git</h2></div>
	<div class="panel-body">
		<p class="faint small">Проверка показывает изменения в GitHub. Сайт обновится только после подтверждения выбранной версии.</p>
		{#if error}
			<div class="note warn" role="alert">{error} <button class="link" onclick={load}>Повторить</button></div>
		{/if}
		{#if items === null && !error}
			<div class="skeleton" style="height: 140px"></div>
		{:else if items?.length === 0}
			<p>Нет подключённых репозиториев. Для каждого сайта на сервере задаются его репозиторий, ветка и способ установки.</p>
		{/if}
		{#each items ?? [] as s (key(s))}
			{@const locked = !!sending || active(s) || !s.alive}
			<article>
				<div class="line">
					<h3>{address(s)}</h3>
					<button class="btn small" disabled={locked} onclick={() => submit(s, { action: 'check', current: s.current })}>
						<Icon d={I.refresh} size={14} />Проверить GitHub
					</button>
				</div>
				<div class="small">
					<a class="link" href={s.repo} target="_blank" rel="noopener noreferrer">{s.repo.replace('https://github.com/', '')}</a>
					<span class="faint"> · ветка {s.branch}</span>
				</div>
				<div class="versions">
					<span>На сайте <code title={s.current}>{short(s.current)}</code></span>
					{#if s.latest}<span>В GitHub <code title={s.latest}>{short(s.latest)}</code></span>{/if}
					{#if s.checked}<span class="faint small" title={when(s.checked)}>Проверено {ago(s.checked * 1000)}</span>{/if}
				</div>
				<div aria-live="polite">
					{#if !s.alive}
						<div class="note warn">Служба обновлений сайта не отвечает.</div>
					{:else if active(s)}
						<span class="spinner"></span> {s.job?.phase === 'running' ? s.job.detail : 'Заявка в очереди…'}
					{:else if s.error}
						<div class="note warn">{s.error}</div>
					{:else if s.reason}
						<div class="note warn">{s.reason}</div>
					{:else if s.current === s.latest}
						<div class="ok">На сайте последняя версия</div>
					{:else if s.behind}
						<strong>Доступно обновление</strong>
					{/if}
					{#if !active(s) && s.job?.phase === 'failed' && s.job.detail !== s.error}
						<div class="note warn">{s.job.detail}</div>
					{/if}
				</div>
				{#if s.behind && !s.error}
					<details open>
						<summary>{s.behind} {plural(s.behind, 'коммит', 'коммита', 'коммитов')} · {s.fileCount} {plural(s.fileCount, 'файл', 'файла', 'файлов')}</summary>
						{#each s.commits ?? [] as c}<div><code>{short(c.commit)}</code> {c.subject}</div>{/each}
						{#each s.files ?? [] as f}<div class="mono muted">{f.status} {f.path}</div>{/each}
						<a class="link" href={s.repo + '/compare/' + s.current + '...' + s.latest} target="_blank" rel="noopener noreferrer">Все изменения на GitHub ↗</a>
					</details>
				{/if}
				{#if confirm?.key === key(s)}
					{@const stale = confirm.current !== s.current || confirm.commit !== (confirm.action === 'apply' ? s.latest : s.previous)}
					<div class="note">
						{#if stale}
							Версия изменилась. Выберите её заново.
						{:else}
							{confirm.action === 'apply' ? 'Обновить' : 'Откатить'} {address(s)} с <code>{short(confirm.current)}</code> до <code>{short(confirm.commit)}</code>?
						{/if}
						<div class="actions">
							{#if !stale}
								<button class="btn primary" disabled={locked || (confirm.action === 'apply' && (!s.ready || !!s.error))} onclick={() => submit(s, confirm)}>Подтвердить</button>
							{/if}
							<button class="btn" onclick={() => (confirm = null)}>Отмена</button>
						</div>
					</div>
				{:else}
					<div class="actions">
						{#if s.ready && s.behind && !s.error}
							<button class="btn primary" disabled={locked} onclick={() => select(s, 'apply')}>Обновить сайт</button>
						{/if}
						{#if s.previous && s.previous !== s.current}
							<button class="btn small" disabled={locked} onclick={() => select(s, 'rollback')}>Откатить до {short(s.previous)}</button>
						{/if}
					</div>
				{/if}
				{#if s.history?.length}
					<details>
						<summary>История установок</summary>
						{#each s.history as row}
							<div>{when(row.finished)} · {actionName[row.action]} · <code>{short(row.commit)}</code> · {row.by}<br />{row.detail}</div>
						{/each}
					</details>
				{/if}
			</article>
		{/each}
	</div>
</section>

<style>
	article { display: grid; grid-template-columns: minmax(0, 1fr); gap: 10px; padding: 18px 0; overflow-wrap: anywhere; border-top: 1px solid var(--line); }
	h3, p { margin: 0; }
	p { margin-bottom: 14px; }
	.warn { color: var(--warn); }
	h3 { font-size: 16px; }
	.line, .actions, .versions { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 14px; }
	.line { justify-content: space-between; }
	.versions { font-size: 13px; }
	code { font: 0.95em ui-monospace, monospace; background: color-mix(in srgb, currentColor 7%, transparent); padding: 1px 5px; border-radius: 4px; }
	.ok { color: var(--ok); font-weight: 500; }
	.note .actions { margin-top: 10px; }
	.actions:empty { display: none; }
	details { font-size: 13px; }
	details > div { margin: 7px 0; }
	summary { cursor: pointer; font-weight: 500; }
</style>
