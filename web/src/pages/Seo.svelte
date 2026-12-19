<script>
	// SEO of a site: Google's own numbers (Search Console) turned into what to do, the searches,
	// the pages, indexing, the changes made and what they did, and the site walked the way a search
	// engine walks it. The tab, period, filters and the open page live in the address.
	import { withGoal } from '../lib/actions.js';
	import { onMount, untrack } from 'svelte';
	import { fade } from 'svelte/transition';
	import { api, serverApi } from '../lib/api.js';
	import { app, loadGsc, isAdmin } from '../lib/state.svelte.js';
	import { route, setQuery, query, to } from '../lib/router.svelte.js';
	import { num, ago, langName, country, flag, plural } from '../lib/format.js';
	import { SEO_PERIODS, position, share, shortDate, posChange } from '../lib/seo.js';
	import Chart from '../components/Chart.svelte';
	import Delta from '../components/Delta.svelte';
	import Num from '../components/Num.svelte';
	import Icon, { I } from '../components/Icon.svelte';
	import Opportunities from './seo/Opportunities.svelte';
	import Queries from './seo/Queries.svelte';
	import Pages from './seo/Pages.svelte';
	import Indexing from './seo/Indexing.svelte';
	import Changes from './seo/Changes.svelte';
	import PageDetail from './seo/PageDetail.svelte';
	import { sectionName } from '../lib/sections.js';

	/** @type {{ site: any }} */
	let { site } = $props();

	const q = $derived((void route.search, query()));
	const tab = $derived(q.get('tab') || 'todo');
	const days = $derived(Number(q.get('days')) || 28);
	const pagePath = $derived(q.get('page') || '');
	const filters = $derived({ lang: q.get('lang') || '', country: q.get('country') || '', device: q.get('device') || '', q: q.get('q') || '' });
	const key = $derived(`${site.serverId}/${site.id}`);
	const base = $derived(`/gsc/${site.serverId}/${encodeURIComponent(site.id)}`);

	const TABS = [
		{ id: 'todo', label: 'Что улучшить' },
		{ id: 'queries', label: 'Запросы' },
		{ id: 'pages', label: 'Страницы' },
		{ id: 'index', label: 'Индексация' },
		{ id: 'changes', label: 'Правки' }
	];
	const GOOGLE_TABS = ['todo', 'queries', 'pages', 'index'];

	const account = $derived(app.gsc?.account);
	const mine = $derived(app.gsc?.sites?.find((s) => s.site === key) ?? null);
	const usesGoogle = $derived(!!pagePath || GOOGLE_TABS.includes(tab));
	/** the data's last day: a new one means new data (not every refresh of the status) */
	const last = $derived(mine?.last ?? '');

	let summary = $state(/** @type {any} */ (null));
	/** the totals shown are of the period or filters before: their own are on their way */
	let pending = $state(false);
	let body = $state(/** @type {any} */ (null));
	let visits = $state(/** @type {any} */ (null));
	let error = $state('');
	let metric = $state('clicks');
	let ctl;
	let timer = 0;

	function params(extra = {}) {
		const p = new URLSearchParams({ days: String(days), ...extra });
		for (const [k, v] of Object.entries(filters)) if (v && (tab === 'queries' || k !== 'q')) p.set(k, v);
		return p;
	}

	async function load(quiet = false) {
		if (!mine?.last || !usesGoogle || (tab === 'index' && !pagePath)) return;
		ctl?.abort();
		ctl = new AbortController();
		const signal = ctl.signal;
		try {
			if (pagePath) {
				body = await api(`${base}/page?${new URLSearchParams({ path: pagePath, days: String(days) })}`, { signal, quiet });
			} else if (tab === 'todo') {
				const [o, s] = await Promise.all([api(`${base}/opportunities?${withGoal(new URLSearchParams({ days: String(days) }), site)}`, { signal, quiet }), api(`${base}?days=${days}&parts=summary`, { signal, quiet: true })]);
				body = o;
				summary = s;
			} else {
				const parts = tab === 'queries' ? 'summary,queries,langs,countries' : 'summary,pages,countries,devices,langs';
				const v = await api(`${base}?${params({ parts })}`, { signal, quiet });
				summary = v;
				body = v;
				if (tab === 'pages') loadVisits(v.range, signal);
			}
			error = '';
			pending = false;
		} catch (e) {
			if (e?.name !== 'AbortError') {
				error = e.message;
				pending = false;
			}
		}
	}

	/** what the site's own counter saw come from search in the same days */
	async function loadVisits(r, signal) {
		visits = null;
		if (!r?.from) return;
		const from = Date.parse(r.from + 'T00:00:00Z') / 1000;
		const to = Date.parse(r.to + 'T00:00:00Z') / 1000 + 86400;
		// every page that search sent people to, not the site server's first 50
		const p = withGoal(new URLSearchParams({ site: site.id, from: String(from), to: String(to), tz: '0', step: 'day', channel: 'search', parts: 'pages', limit: '1000' }), site);
		if (filters.lang) p.set('lang', filters.lang);
		if (filters.country) p.set('country', filters.country);
		try {
			visits = await serverApi(site.serverId, `stats?${p}`, { signal, quiet: true });
		} catch {
			visits = null;
		}
	}

	// the data follows the address
	$effect(() => {
		void tab;
		void days;
		void pagePath;
		void filters.lang, filters.country, filters.device, filters.q;
		void last;
		body = null;
		pending = true;
		error = '';
		load();
	});

	// a load from Google in progress: watch it, then show its data
	let wasRunning = false;
	$effect(() => {
		const running = !!mine?.progress;
		clearTimeout(timer);
		if (running) timer = setTimeout(loadGsc, 2500);
		else if (wasRunning) load(true);
		wasRunning = running;
	});

	onMount(() => {
		if (!app.gsc) loadGsc();
		return () => {
			clearTimeout(timer);
			clearTimeout(searchTimer);
			ctl?.abort();
		};
	});

	const KPI = [
		{ id: 'clicks', label: 'Клики', fmt: (v) => num(Math.round(v)) },
		{ id: 'impressions', label: 'Показы', fmt: (v) => num(Math.round(v)) },
		{ id: 'ctr', label: 'CTR', fmt: share, points: true },
		{ id: 'position', label: 'Средняя позиция', fmt: position, inverse: true }
	];
	const LABELS = { clicks: 'Клики', impressions: 'Показы', ctr: 'CTR', position: 'Позиция' };
	const FORMATS = { ctr: share, position };
	const activeFilters = $derived(Object.entries(filters).filter(([k, v]) => v && (tab === 'queries' || k !== 'q')));

	let search = $state('');
	let searchTimer = 0;
	// the address's search into the box, unless it is what is being typed (a space at its end)
	$effect(() => {
		const fromUrl = filters.q;
		if (untrack(() => search.trim()) !== fromUrl) search = fromUrl;
	});
	function typed() {
		clearTimeout(searchTimer);
		searchTimer = setTimeout(() => setQuery({ q: search.trim() || null }), 350);
	}
	const setTab = (id) => setQuery({ tab: id === 'todo' ? null : id, page: null, q: null, device: id === 'pages' ? filters.device || null : null }, { replace: false });
</script>

<div class="page">
	<header class="page-head">
		<div class="title">
			<h1>{sectionName('seo')}</h1>
			{#if mine}
				<div class="faint small status">
					<span>Google Search Console · {mine.property.replace('sc-domain:', '')}</span>
					{#if mine.last}<span title="Google ещё уточняет данные за последние дни: отчёты кончаются последним окончательным днём">· данные по {shortDate(mine.final ?? mine.last)}</span>{/if}
					{#if mine.synced && !mine.progress}<span>· обновлено {ago(mine.synced)}</span>{/if}
					{#if mine.progress && mine.last}<span class="loading"><span class="spinner"></span>обновляю: {num(mine.progress.done)} из {num(mine.progress.total)} дн.</span>{/if}
				</div>
			{/if}
		</div>
		{#if mine?.last && usesGoogle && (tab !== 'index' || pagePath)}
			<div class="seg periods" role="tablist" aria-label="Период">
				{#each SEO_PERIODS as p (p.days)}
					<button class:on={days === p.days} onclick={() => setQuery({ days: p.days === 28 ? null : p.days }, { replace: false })}><span class="long">{p.label}</span><span class="short">{p.short}</span></button>
				{/each}
			</div>
		{/if}
	</header>

	{#if mine?.error}<div class="error-box small-box">Google: {mine.error}</div>{/if}

	{#if !pagePath}
		<nav class="tabs main-tabs">
			{#each TABS as t (t.id)}
				<button class:on={tab === t.id} onclick={() => setTab(t.id)}>
					{t.label}
				</button>
			{/each}
		</nav>
	{/if}

	{#if usesGoogle && !mine}
		<!-- not connected: what it gives, and where to connect -->
		<div class="panel connect" in:fade={{ duration: 150 }}>
			<Icon d={I.search} size={26} />
			{#if !app.gsc}
				<div class="skeleton" style="height: 60px; width: 100%"></div>
			{:else if !account}
				<h2>Подключите Google Search Console</h2>
				<p class="muted">
					Тогда здесь появится то, что видит сам Google: по каким запросам находят сайт, на каком месте страницы, сколько кликают — и список дел: запросы почти в топе, страницы,
					которые видят, но не открывают, падения и их причины, языки, на которых показывают не ту версию, и проиндексирована ли каждая страница.
				</p>
				{#if isAdmin()}<a class="btn primary" href={to('/settings#google')}>Подключить</a>{:else}<p class="faint">Подключить Search Console может админ.</p>{/if}
			{:else}
				<h2>Сайт не связан с ресурсом Search Console</h2>
				<p class="muted">
					Среди ресурсов, доступных {account.email}, нет {site.origin}. Добавьте этот адрес в пользователи ресурса в Search Console («Настройки» → «Пользователи и разрешения»,
					достаточно ограниченного доступа) или выберите ресурс вручную.
				</p>
				{#if isAdmin()}<a class="btn primary" href={to('/settings#google')}>Выбрать ресурс</a>{:else}<p class="faint">Связать сайт с ресурсом может админ.</p>{/if}
			{/if}
		</div>
	{:else if usesGoogle && mine && !mine.last && (tab !== 'index' || pagePath)}
		<div class="panel connect">
			<span class="spinner big-spin"></span>
			<h2>Загружаю данные из Google</h2>
			<p class="muted">Первая загрузка берёт всю историю, которую хранит Google (16 месяцев). Обычно это несколько минут; страница обновится сама.</p>
			{#if mine.progress}<div class="track"><span style:width="{mine.progress.total ? (mine.progress.done / mine.progress.total) * 100 : 3}%"></span></div>{/if}
		</div>
	{:else if pagePath}
		{#if error}<div class="error-box">{error}</div>
		{:else if !body?.totals}<div class="panel skeleton" style="height: 320px"></div>
		{:else}{#key pagePath}<div in:fade={{ duration: 160 }}><PageDetail {site} data={body} /></div>{/key}{/if}
	{:else if tab === 'index'}
		<Indexing {site} />
	{:else if tab === 'changes'}
		<Changes {site} />
	{:else}
		{#if tab !== 'todo'}
			<div class="filters">
				{#if tab === 'queries'}
					<label class="search">
						<Icon d={I.search} size={15} />
						<input class="input" placeholder="Найти запрос" bind:value={search} oninput={typed} />
					</label>
				{/if}
				<select class="select" value={filters.lang} onchange={(e) => setQuery({ lang: e.currentTarget.value || null })}>
					<option value="">Все языки</option>
					{#each (summary?.langs ?? []).filter((l) => l.lang) as l (l.lang)}<option value={l.lang}>{langName(l.lang)}</option>{/each}
					{#if filters.lang && !(summary?.langs ?? []).some((l) => l.lang === filters.lang)}<option value={filters.lang}>{langName(filters.lang)}</option>{/if}
				</select>
				<select class="select" value={filters.country} onchange={(e) => setQuery({ country: e.currentTarget.value || null })}>
					<option value="">Все страны</option>
					{#each (summary?.countries ?? []).filter((c) => c.country) as c (c.country)}<option value={c.country}>{flag(c.country)} {country(c.country)}</option>{/each}
					{#if filters.country && !(summary?.countries ?? []).some((c) => c.country === filters.country)}<option value={filters.country}>{country(filters.country)}</option>{/if}
				</select>
				{#if tab === 'pages'}
					<div class="seg">
						{#each [['', 'Все'], ['mobile', 'Телефон'], ['desktop', 'Компьютер']] as [d, label] (d)}
							<button class:on={filters.device === d} onclick={() => setQuery({ device: d || null })}>{label}</button>
						{/each}
					</div>
				{/if}
				{#if activeFilters.length}
					<button class="btn ghost small" onclick={() => setQuery({ lang: null, country: null, device: null, q: null }, { replace: false })}><Icon d={I.x} size={13} />Сбросить</button>
				{/if}
			</div>
		{/if}

		{#if error}
			<div class="error-box">{error}</div>
		{:else if !summary?.totals && !summary?.empty}
			<div class="kpis">{#each KPI as k (k.id)}<div class="kpi skeleton" style="height: 84px"></div>{/each}</div>
			<div class="panel skeleton" style="height: 260px; margin-top: 14px"></div>
		{:else if summary?.empty}
			<div class="panel empty">В Search Console пока нет данных по этому сайту.</div>
		{:else}
			<section class="kpis" class:stale={pending} aria-busy={pending}>
				{#each KPI as k (k.id)}
					<button class="kpi" class:on={tab !== 'todo' && metric === k.id} onclick={() => (metric = k.id)} disabled={tab === 'todo'}>
						<span class="k-label">{k.label}</span>
						<span class="k-value num"><Num value={summary.totals[k.id]} format={k.fmt} /></span>
						{#if summary.previous?.impressions}
							{@const pc = k.id === 'position' ? posChange(summary.totals.position, summary.previous.position) : null}
							<span class="k-delta">
								{#if pc}<span class="pc {pc.cls}" title="Изменение в местах">{pc.text}</span>{:else}<Delta cur={summary.totals[k.id]} prev={summary.previous[k.id]} inverse={k.inverse} points={k.points} />{/if}
								<span class="faint">было {k.fmt(summary.previous[k.id])}</span>
							</span>
						{/if}
					</button>
				{/each}
			</section>
			{#if tab !== 'todo'}
				<section class="panel chart" class:stale={pending}>
					<Chart series={summary.series ?? []} {metric} step="day" labels={LABELS} formats={FORMATS} invert={metric === 'position'} minTop={metric === 'ctr' ? 0.01 : metric === 'position' ? 10 : 4} />
				</section>
			{/if}
			{#if summary.cutDays?.length}
				<div class="note">
					В {num(summary.cutDays.length)} {plural(summary.cutDays.length, 'день', 'дня', 'дней')} периода Google отдал не все страницы (лимит — 50 000 строк в день).
					{summary.totalsBy === 'property' ? 'Итоги и график — по всему сайту, как в Search Console; страницы и запросы — неполные.' : 'Итоги, страницы и запросы за эти дни — неполные.'}
				</div>
			{/if}
			<div class="body">
				{#if tab === 'todo' && body?.striking}
					<div in:fade={{ duration: 160 }}><Opportunities {site} data={body} /></div>
				{:else if tab === 'queries' && body?.queries}
					<div in:fade={{ duration: 160 }}><Queries data={body} /></div>
				{:else if tab === 'pages' && body?.pages}
					<div in:fade={{ duration: 160 }}><Pages {site} data={body} {visits} /></div>
				{:else}
					<div class="panel skeleton" style="height: 300px"></div>
				{/if}
			</div>
		{/if}
	{/if}
</div>

<style>
	.small {
		font-size: 12.5px;
	}
	.title {
		min-width: 0;
	}
	.status {
		display: flex;
		flex-wrap: wrap;
		gap: 4px;
		align-items: center;
		margin-top: 2px;
	}
	.loading {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		color: var(--accent);
	}
	.periods {
		max-width: 100%;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.main-tabs {
		margin: -2px 0 16px;
		border-bottom: 1px solid var(--hairline);
	}
	.main-tabs button {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.small-box {
		margin-bottom: 12px;
		font-size: 13px;
	}
	.connect {
		display: grid;
		justify-items: center;
		gap: 10px;
		padding: 36px 24px;
		text-align: center;
		color: var(--accent);
	}
	.connect h2 {
		margin: 0;
		color: var(--text);
	}
	.connect p {
		max-width: 640px;
		margin: 0;
		line-height: 1.55;
	}
	.big-spin {
		width: 22px;
		height: 22px;
	}
	.track {
		width: min(420px, 100%);
		height: 6px;
		border-radius: 3px;
		background: var(--fill);
		overflow: hidden;
	}
	.track span {
		display: block;
		height: 100%;
		background: var(--accent);
		transition: width 0.5s;
	}
	.filters {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
		margin-bottom: 12px;
	}
	.filters .select {
		width: auto;
		max-width: 200px;
		height: 32px;
	}
	.search {
		position: relative;
		display: flex;
		align-items: center;
		flex: 1 1 220px;
		max-width: 340px;
		color: var(--faint);
	}
	.search :global(svg) {
		position: absolute;
		left: 10px;
		pointer-events: none;
	}
	.search .input {
		height: 32px;
		padding-left: 32px;
	}
	.kpis {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 10px;
	}
	.kpis,
	.chart {
		transition: opacity 0.2s;
	}
	/* the totals of the period or filters before, while their own are on their way */
	.stale {
		opacity: 0.5;
	}
	.kpi {
		display: grid;
		align-content: start;
		gap: 2px;
		padding: 12px 14px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--card);
		color: var(--text);
		text-align: left;
		cursor: pointer;
	}
	.kpi:disabled {
		cursor: default;
	}
	.kpi.on {
		border-color: var(--accent);
		box-shadow: inset 0 -2px 0 var(--accent);
	}
	.k-label {
		font-size: 12.5px;
		color: var(--muted);
		font-weight: 550;
	}
	.k-value {
		font-size: 24px;
		font-weight: 700;
		letter-spacing: -0.02em;
	}
	.k-delta {
		display: flex;
		gap: 6px;
		align-items: baseline;
		font-size: 11.5px;
		white-space: nowrap;
		overflow: hidden;
	}
	.pc {
		font-size: 12px;
		font-weight: 650;
		font-variant-numeric: tabular-nums;
		color: var(--faint);
	}
	.pc.up {
		color: var(--ok);
	}
	.pc.down {
		color: var(--danger);
	}
	.periods .short {
		display: none;
	}
	.chart {
		margin-top: 14px;
		padding: 14px 14px 6px;
	}
	.body {
		margin-top: 14px;
	}
	@media (max-width: 760px) {
		.kpis {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.page-head {
			flex-direction: column;
			align-items: stretch;
		}
		.periods {
			display: flex;
			width: 100%;
		}
		.periods button {
			flex: 1 0 auto;
			padding: 0 6px;
			font-size: 12px;
		}
		.periods .long {
			display: none;
		}
		.periods .short {
			display: inline;
		}
		.main-tabs {
			overflow-x: auto;
			scrollbar-width: none;
		}
		.filters .select {
			flex: 1 1 140px;
			max-width: none;
		}
		.search {
			flex-basis: 100%;
			max-width: none;
		}
	}
</style>
