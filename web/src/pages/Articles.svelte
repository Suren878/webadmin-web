<script>
	// The articles of a site: search, type, status, what lacks an up-to-date translation. A row opens the editor.
	import { serverApi } from '../lib/api.js';
	import { route, setQuery, query, go, to } from '../lib/router.svelte.js';
	import { date, dateTime, ago, num, plural, langName } from '../lib/format.js';
	import Icon, { I } from '../components/Icon.svelte';
	import { untranslated } from '../lib/state.svelte.js';

	/** @type {{ site: any }} */
	let { site } = $props();

	const q = $derived((void route.search, query()));
	const m = $derived(site.manifest);
	const types = $derived(Object.keys(m?.articles ?? {}));
	const langs = $derived(m?.languages ?? []);
	/** languages some articles have no up-to-date text in: what `lacking=` lists */
	const lacking = $derived(untranslated(site));

	let data = $state(/** @type {any} */ (null));
	let error = $state('');
	let loading = $state(false);
	let search = $state(query().get('q') ?? '');
	let ctl;

	async function load() {
		ctl?.abort();
		ctl = new AbortController();
		const p = new URLSearchParams({ site: site.id, per: '50' });
		for (const k of ['type', 'status', 'lacking', 'q', 'page']) if (q.get(k)) p.set(k, q.get(k));
		loading = true;
		try {
			data = await serverApi(site.serverId, `articles?${p}`, { signal: ctl.signal });
			error = '';
		} catch (e) {
			if (e?.name !== 'AbortError') error = e.message;
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		void q.toString();
		load();
	});

	let timer = 0;
	$effect(() => () => clearTimeout(timer));
	function typed() {
		clearTimeout(timer);
		timer = setTimeout(() => setQuery({ q: search.trim() || null, page: null }), 250);
	}

	const typeTitle = (t) => m?.articles?.[t]?.title?.ru || m?.articles?.[t]?.title?.[m.defaultLang] || t;
	const pages = $derived(data ? Math.max(1, Math.ceil(data.total / data.per)) : 1);
</script>

<div class="page">
	<header class="page-head">
		<h1>Статьи</h1>
		<a class="btn primary" href={to(`/articles/${site.key}/new`)}><Icon d={I.plus} size={16} stroke={2.2} />Новая статья</a>
	</header>

	<div class="bar">
		<div class="search">
			<Icon d={I.search} size={15} />
			<input class="input" type="search" placeholder="Поиск по заголовку или адресу" bind:value={search} oninput={typed} />
		</div>
		{#if types.length > 1}
			<select class="select" value={q.get('type') ?? ''} onchange={(e) => setQuery({ type: e.currentTarget.value || null, page: null })}>
				<option value="">Все типы</option>
				{#each types as t (t)}<option value={t}>{typeTitle(t)}</option>{/each}
			</select>
		{/if}
		<div class="seg">
			{#each [['', 'Все'], ['published', 'Опубликованы'], ['scheduled', 'Запланированы'], ['draft', 'Черновики']] as [v, l] (v)}
				<button class:on={(q.get('status') ?? '') === v} onclick={() => setQuery({ status: v || null, page: null })}>{l}</button>
			{/each}
		</div>
		{#if langs.length > 1}
			<select class="select" value={q.get('lacking') ?? ''} onchange={(e) => setQuery({ lacking: e.currentTarget.value || null, page: null })}>
				<option value="">Переводы: все</option>
				<option value="*">Нет актуального перевода на какой-нибудь язык</option>
				{#each langs.filter((l) => l.code !== m.defaultLang) as l (l.code)}<option value={l.code}>Нет актуального перевода: {l.name || langName(l.code)}</option>{/each}
			</select>
		{/if}
		{#if loading}<span class="spinner"></span>{/if}
	</div>

	{#if lacking.length}
		<div class="lacking">
			<Icon d={I.globe} size={15} />
			<span class="strong">Нет актуального перевода:</span>
			{#each lacking.slice(0, 8) as l (l.code)}
				<button
					class="pill warn"
					class:on={q.get('lacking') === l.code}
					onclick={() => setQuery({ lacking: q.get('lacking') === l.code ? null : l.code, page: null })}
					title="Показать статьи без актуального перевода на этот язык: {l.absent ? `нет перевода — ${num(l.absent)}` : ''}{l.absent && l.stale ? ', ' : ''}{l.stale ? `устарел — ${num(l.stale)}` : ''}"
				>
					{langName(l.code) || l.name} · {num(l.missing)}
				</button>
			{/each}
			{#if lacking.length > 8}<button class="pill" onclick={() => setQuery({ lacking: '*', page: null })}>и ещё {lacking.length - 8}</button>{/if}
		</div>
	{/if}

	{#if error}
		<div class="error-box">{error}</div>
	{:else if data}
		<div class="panel">
			<table class="table">
				<thead>
					<tr><th>Статья</th>{#if types.length > 1}<th class="c-type">Тип</th>{/if}<th>Статус</th>{#if langs.length > 1}<th class="c-langs">Языки</th>{/if}<th class="r">Обновлена</th></tr>
				</thead>
				<tbody>
					{#each data.items as a (a.id)}
						{@const stale = Object.values(a.langs).filter((l) => l.state === 'stale').length}
						<tr class="click" onclick={(e) => !(e.metaKey || e.ctrlKey || e.shiftKey || e.target.closest('a')) && go(`/articles/${site.key}/${a.id}`)}>
							<td class="t">
								<a href={to(`/articles/${site.key}/${a.id}`)} class="ellipsis name">{a.title || a.slug}</a>
								<div class="faint mono ellipsis">{a.slug}{a.tool ? ` · ${a.tool}` : ''}</div>
							</td>
							{#if types.length > 1}<td class="muted c-type">{typeTitle(a.type)}</td>{/if}
							<td>{#if a.status === 'published'}<span class="pill ok">Опубликована</span>{:else if a.status === 'scheduled'}<span class="pill accent" title={dateTime(a.publish_at)}>Запланирована</span>{:else}<span class="pill">Черновик</span>{/if}</td>
							{#if langs.length > 1}
								<td class="c-langs">
									<div class="cov" title="Переводы актуальны: {a.fresh} из {a.of}{stale ? `, устарели: ${stale}` : ''}">
										<span class="meter"><span style:width="{(a.fresh / Math.max(1, a.of)) * 100}%"></span></span>
										<span class="num small">{a.fresh}/{a.of}</span>
										{#if stale}<span class="pill warn">{stale} устар.</span>{/if}
									</div>
								</td>
							{/if}
							<td class="r muted small" title={date(a.updated)}>{ago(a.updated)}</td>
						</tr>
					{:else}
						<tr><td colspan="5"><div class="empty">Статей не нашлось</div></td></tr>
					{/each}
				</tbody>
			</table>
		</div>
		{#if pages > 1}
			<div class="pager">
				<button class="btn small" disabled={data.page <= 1} onclick={() => setQuery({ page: data.page - 1 })} aria-label="Предыдущая страница"><Icon d={I.left} size={14} /></button>
				<span class="muted num">{data.page} из {pages} · {num(data.total)} {plural(data.total, 'статья', 'статьи', 'статей')}</span>
				<button class="btn small" disabled={data.page >= pages} onclick={() => setQuery({ page: data.page + 1 })} aria-label="Следующая страница"><Icon d={I.right} size={14} /></button>
			</div>
		{/if}
	{:else}
		<div class="panel skeleton" style="height: 320px"></div>
	{/if}
</div>

<style>
	.lacking {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 8px;
		margin-bottom: 12px;
		padding: 10px 14px;
		border: 1px solid color-mix(in srgb, var(--warn) 35%, transparent);
		border-radius: var(--radius);
		background: color-mix(in srgb, var(--warn) 8%, transparent);
		font-size: 13px;
	}
	.lacking .pill {
		border: 0;
		cursor: pointer;
		font: inherit;
		font-size: 12px;
		font-weight: 600;
	}
	.lacking .pill.on {
		outline: 2px solid var(--warn);
	}
	.bar {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
		margin-bottom: 14px;
	}
	.bar .select {
		width: auto;
	}
	.search {
		position: relative;
		flex: 1 1 240px;
		color: var(--faint);
	}
	.search :global(svg) {
		position: absolute;
		left: 10px;
		top: 50%;
		transform: translateY(-50%);
	}
	.search .input {
		padding-left: 32px;
	}
	.t {
		max-width: 0;
		width: 55%;
	}
	.name {
		display: block;
		font-weight: 600;
	}
	.small {
		font-size: 12.5px;
	}
	.cov {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.meter {
		width: 64px;
		height: 6px;
		border-radius: 3px;
		background: var(--fill);
		overflow: hidden;
	}
	.meter span {
		display: block;
		height: 100%;
		background: var(--ok);
	}
	.pager {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 12px;
		margin-top: 14px;
	}
	@media (max-width: 700px) {
		.c-type,
		.c-langs {
			display: none;
		}
	}
</style>
