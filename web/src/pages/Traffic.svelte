<script>
	// Visits of one site: totals against the period before, the chart, and the reports. Pages open
	// into their language versions; a click on any row narrows the whole page to it.
	import { goalParam, goalOf, chooseGoal, withGoal, actionName, goalChoices, isToolStep } from '../lib/actions.js';
	import { onMount } from 'svelte';
	import { api, serverApi } from '../lib/api.js';
	import { route, setQuery, query } from '../lib/router.svelte.js';
	import { PERIODS, range, timeZone } from '../lib/period.js';
	import { num, pct, dur, durShort, plural, country, flag, langName, DEVICE, CHANNEL } from '../lib/format.js';
	import Chart from '../components/Chart.svelte';
	import Funnel from './traffic/Funnel.svelte';
	import Paths from './traffic/Paths.svelte';
	import Speed from './traffic/Speed.svelte';
	import Marks from './traffic/Marks.svelte';
	import BarRow from '../components/BarRow.svelte';
	import Delta from '../components/Delta.svelte';
	import Num from '../components/Num.svelte';
	import { fade } from 'svelte/transition';
	import Icon, { I } from '../components/Icon.svelte';

	/** @type {{ site: any }} */
	let { site } = $props();

	const FILTERS = ['page', 'lang', 'source', 'channel', 'country', 'device', 'browser', 'os', 'campaign', 'event', 'visitor'];
	const q = $derived((void route.search, query()));
	const period = $derived(q.get('period') || '7d');
	const filters = $derived(Object.fromEntries(FILTERS.map((k) => [k, q.get(k)]).filter(([, v]) => v !== null)));
	const metric = $derived(q.get('metric') || 'visitors');

	/** a person's choices of the goal made here: the goal is read again after each */
	let chosen = $state(0);
	/** The goal asked for: a person's choice for this site, else the site's own ('' leaves it to the site's server). */
	const asked = $derived((void chosen, goalParam(site)));
	function setGoal(g) {
		chooseGoal(site, g);
		chosen++;
	}

	let data = $state(/** @type {any} */ (null));
	/** what `data` was asked for: until a new answer comes, the numbers on the page are of it */
	let dataFor = $state({ period: '', filters: '', goal: '' });
	let error = $state('');
	let loading = $state(false);
	let ctl;
	/** the most rows of a list asked for (the site's server gives up to 1000, 50 unasked) */
	const ROWS = 500;

	/** @param {boolean} [quiet] a refresh in the background: no loading bar */
	async function load(quiet = false) {
		ctl?.abort();
		ctl = new AbortController();
		const r = range(period);
		const p = withGoal(new URLSearchParams({ site: site.id, from: String(r.from), to: String(r.to), ...timeZone(), step: r.step, limit: String(ROWS) }), site);
		// a period that runs until now is compared with the same hours of the one before
		if (r.prevFrom != null) p.set('prevFrom', String(r.prevFrom));
		for (const [k, v] of Object.entries(filters)) p.set(k, v);
		const asking = { period, filters: filterKey, goal: asked };
		loading = true;
		const mine = ctl;
		try {
			data = await serverApi(site.serverId, `stats?${p}`, { signal: ctl.signal, quiet });
			dataFor = asking;
			error = '';
		} catch (e) {
			if (e?.name !== 'AbortError') error = e.message;
		} finally {
			// a newer request runs on: its spinner stays
			if (ctl === mine) loading = false;
		}
	}

	// what happened in the period, for the chart: articles, titles changed, people's notes
	let marks = $state(/** @type {any[]} */ ([]));
	async function loadMarks() {
		const r = range(period);
		try {
			const v = await api(`/marks/${site.serverId}/${encodeURIComponent(site.id)}?from=${r.from}&to=${r.to}`, { quiet: true });
			marks = sameDay(v.marks).map((m) => ({ ...m, text: markText(m) }));
		} catch {
			marks = [];
		}
	}
	$effect(() => {
		void period;
		void site.key;
		loadMarks();
	});
	/** the translations of one article made on one day are one mark (a site with 30 languages) */
	function sameDay(list) {
		const out = [];
		const at = new Map();
		for (const m of list) {
			if (m.kind !== 'translation') {
				out.push(m);
				continue;
			}
			const k = `${m.page}|${Math.floor(m.t / 86400)}`;
			const seen = at.get(k);
			if (seen) seen.langs.push(m.lang);
			else {
				const g = { ...m, langs: [m.lang] };
				at.set(k, g);
				out.push(g);
			}
		}
		return out;
	}
	const SEO_FIELD = { title: 'Title', description: 'Description', h1: 'H1' };
	/** a mark in words */
	function markText(m) {
		const name = m.title ? `«${m.title}»` : m.page;
		const lang = m.lang ? ` (${m.lang.toUpperCase()})` : '';
		switch (m.kind) {
			case 'publish':
				return `Опубликована ${name}`;
			case 'translation':
				return m.langs?.length > 1 ? `Переводы (${m.langs.length} яз.): ${name}` : `Новый перевод${lang}: ${name}`;
			case 'edit':
				return `Правка текста${lang}: ${name}`;
			case 'tool':
				return `Сменился блок инструмента: ${name}`;
			case 'slug':
				return `Новый адрес: ${name}`;
			case 'seo':
				return `${SEO_FIELD[m.field] ?? m.field} изменён на ${m.page}: «${m.after}»`;
			case 'note':
				return `${m.text}${m.author ? ` — ${m.author}` : ''}`;
			default:
				return m.text ?? m.kind;
		}
	}

	/** the filters as one value: a new object with the same filters is no change */
	const filterKey = $derived(JSON.stringify(filters));
	/** the numbers shown are of another period, filters or goal than asked: a new answer is on its way */
	const stale = $derived(!!data && (dataFor.period !== period || dataFor.filters !== filterKey || dataFor.goal !== asked));
	/** what the shown numbers are compared with, in words: of their own period, not the one just picked */
	const compare = $derived(range(dataFor.period || period).compare);
	$effect(() => {
		// reload when the period or a filter changes (not the chart's metric)
		void period;
		void asked;
		void filterKey;
		load();
	});

	onMount(() => {
		const t = setInterval(() => {
			if (document.visibilityState === 'visible' && range(period).live) load(true);
		}, 60_000);
		return () => {
			clearInterval(t);
			ctl?.abort();
		};
	});

	const filter = (k, v) => setQuery({ [k]: v }, { replace: false });
	const unfilter = (k) => setQuery({ [k]: null }, { replace: false });

	// names
	const languages = $derived(Object.fromEntries((data?.languages ?? []).map((l) => [l.code, l])));
	const lname = (code) => (code ? languages[code]?.name || langName(code) : 'Без языка');
	const pageUrl = (page, lang) => (data?.origin ? data.origin + (languages[lang]?.prefix ?? '') + page : '');
	const title = (page) => data?.titles?.[page] || '';
	const eventLabel = (e) => actionName(site, e, data);
	/** the goal the numbers on the page are of */
	const goal = $derived(goalOf(site, data));
	/** A tool's id as its page is called: `word-online` → «Word online, free»; `x:pdf` → «… · PDF» */
	function toolName(detail) {
		const [id, format] = detail.split(':');
		if (!id) return format ? `Без инструмента · ${format.toUpperCase()}` : 'Без инструмента';
		const route = site.manifest?.tools?.[id]?.route ?? `/${id}/`;
		const name = (route && site.manifest?.pages?.find((p) => p.route === route)?.title) || id;
		return format ? `${name} · ${format.toUpperCase()}` : name;
	}

	const FILTER_NAMES = { page: 'Страница', lang: 'Язык', source: 'Источник', channel: 'Канал', country: 'Страна', device: 'Устройство', browser: 'Браузер', os: 'Система', campaign: 'Кампания', event: 'Действие', visitor: 'Посетители' };
	const VISITOR = { new: 'Новые', returning: 'Вернувшиеся', unknown: 'Без номера' };
	function filterValue(k, v) {
		if (k === 'lang') return lname(v);
		if (k === 'country') return v === '-' ? 'Неизвестно' : country(v);
		if (k === 'device') return DEVICE[v] ?? v;
		if (k === 'channel') return CHANNEL[v] ?? v;
		if (k === 'source') return v === 'direct' ? 'Прямые заходы' : v;
		if (k === 'event') {
			const [n, d] = v.split(':');
			return eventLabel(n) + (d ? `: ${isToolStep(site, n, data) ? toolName(d) : d}` : '');
		}
		if (k === 'page') return title(v) || v;
		if (k === 'visitor') return VISITOR[v]?.toLowerCase() ?? v;
		return v;
	}

	// the KPIs
	const KPI = [
		{ id: 'visitors', label: 'Посетители', chart: true },
		{ id: 'visits', label: 'Визиты', chart: true },
		{ id: 'pageviews', label: 'Просмотры', chart: true },
		{ id: 'goals', label: 'Целевые действия', chart: true },
		{ id: 'bounce', label: 'Отказы', inverse: true, points: true, fmt: (v) => pct(v), hint: 'Визиты в одну страницу короче 10 секунд и без действий' },
		{ id: 'duration', label: 'Время на сайте', fmt: (v) => dur(v), hint: 'Среднее время, когда страница была перед глазами' }
	];
	const CHART_LABELS = { visitors: 'Посетители', visits: 'Визиты', pageviews: 'Просмотры', goals: 'Целевые действия' };
	const goalOptions = $derived(goalChoices(site, data));

	// pages: the most visited, entries, exits, missing
	let pagesTab = $state('top');
	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	let showAll = $state(/** @type {Record<string, boolean>} */ ({}));
	const LIMIT = 12;
	const shown = (key, list) => (showAll[key] ? list : list.slice(0, LIMIT));
	/** the words of a list's button; a list as long as was asked for may have been cut by the server */
	function moreText(key, n, cut = n >= ROWS) {
		if (showAll[key]) return cut ? `Свернуть · показаны первые ${num(n)}` : 'Свернуть';
		return cut ? `Показать первые ${num(n)}` : `Показать все ${num(n)}`;
	}
	const maxOf = (list, k) => Math.max(1, ...list.map((r) => r[k] ?? 0));

	let sourcesTab = $state('channels');
	/** where the links were (`via`): its name, what it is, what a row inside it is */
	const VIA = {
		site: ['С сайтов', 'ссылка на другом сайте', 'Сайт, с которого перешли'],
		app: ['Из приложений', 'Telegram, Facebook, Gmail…', 'Приложение, из которого перешли'],
		tagged: ['По ссылкам с меткой', 'адреса нет, есть utm_source', 'utm_source ссылки'],
		direct: ['Без источника', 'ввели адрес, закладка, мессенджер', '']
	};
	let devicesTab = $state('devices');
	let eventsTab = $state('');
	const eventNames = $derived([...new Set((data?.events ?? []).map((e) => e.name))]);
	const currentEvent = $derived(eventNames.includes(eventsTab) ? eventsTab : eventNames[0]);
	const eventRows = $derived((data?.events ?? []).filter((e) => e.name === currentEvent));
	const countriesKnown = $derived((data?.countries ?? []).some((c) => c.country));
	/** Known countries first, «unknown» (visits before the country base) last. */
	const countries = $derived([...(data?.countries ?? []).filter((c) => c.country), ...(data?.countries ?? []).filter((c) => !c.country)]);

	let liveOpen = $state(false);
</script>

<div class="page" class:stale aria-busy={stale}>
	<header class="page-head">
		<div class="title">
			<h1>Посещаемость</h1>
			{#if data?.live}
				<button class="live-btn" onclick={() => (liveOpen = !liveOpen)} title="Посетители за последние 5 минут">
					<span class="dot live"></span>
					<span class="num">{num(data.live.visitors)}</span>
					<span class="muted">сейчас на сайте</span>
					{#each (data.live.countries ?? []).filter((c) => c.country).slice(0, 4) as c (c.country)}
						<span class="live-flag" title="{country(c.country)}: {c.visitors}">{flag(c.country)}</span>
					{/each}
				</button>
			{/if}
		</div>
		<div class="tools">
			{#if loading}<span class="spinner"></span>{/if}
			<label class="goal" title="Какое действие считать целевым">
				<span class="faint">Цель:</span>
				<select class="select" value={goal} onchange={(e) => setGoal(e.currentTarget.value)}>
					{#each goalOptions as g (g)}<option value={g}>{eventLabel(g)}</option>{/each}
				</select>
			</label>
			<div class="seg" role="tablist" aria-label="Период">
				{#each PERIODS as p (p.id)}
					<button class:on={period === p.id} onclick={() => setQuery({ period: p.id === '7d' ? null : p.id }, { replace: false })}>{p.label}</button>
				{/each}
			</div>
		</div>
	</header>

	{#if liveOpen && data?.live}
		<div class="panel live-panel">
			{#if data.live.countries?.some((c) => c.country)}
				<div class="live-countries">
					{#each data.live.countries as c (c.country)}
						<span class="live-country"><span>{flag(c.country)}</span>{country(c.country)} <b class="num">{c.visitors}</b></span>
					{/each}
				</div>
			{/if}
			{#if data.live.pages.length}
				{#each data.live.pages as p (p.page + p.lang)}
					<div class="live-row"><span class="ellipsis">{title(p.page) || p.page}</span><span class="pill">{p.lang || '—'}</span><b class="num">{p.visitors}</b></div>
				{/each}
			{:else}
				<div class="empty">Сейчас на сайте никого</div>
			{/if}
		</div>
	{/if}

	{#if Object.keys(filters).length}
		<div class="chips">
			<Icon d={I.filter} size={15} class="faint" />
			{#each Object.entries(filters) as [k, v] (k)}
				<button class="chip" onclick={() => unfilter(k)} title="Убрать фильтр">
					<span class="muted">{FILTER_NAMES[k]}:</span>
					<span class="ellipsis">{filterValue(k, v)}</span>
					<Icon d={I.x} size={13} stroke={2.2} />
				</button>
			{/each}
			<button class="btn ghost small" onclick={() => setQuery(Object.fromEntries(FILTERS.map((k) => [k, null])), { replace: false })}>Сбросить</button>
		</div>
	{/if}

	{#if error}
		<div class="error-box">{error}</div>
	{:else if !data}
		<div class="kpis">{#each KPI as k (k.id)}<div class="kpi skeleton" style="height: 86px"></div>{/each}</div>
		<div class="panel skeleton" style="height: 280px; margin-top: 14px"></div>
	{:else}
		<section class="kpis">
			{#each KPI as k (k.id)}
				{@const cur = data.totals?.[k.id]}
				{@const prev = data.previous?.[k.id]}
				<button class="kpi" class:on={k.chart && metric === k.id} disabled={!k.chart} title={k.hint ?? ''} onclick={() => setQuery({ metric: k.id === 'visitors' ? null : k.id })}>
					<span class="k-label">{k.label}</span>
					<span class="k-value num"><Num value={cur} format={k.fmt ?? ((v) => num(Math.round(v)))} /></span>
					{#if data.previous?.visits}
						<span class="k-delta">
							<Delta {cur} {prev} inverse={k.inverse} points={k.points} />
							<span class="faint">{compare}: {k.fmt ? k.fmt(prev) : num(prev)}</span>
						</span>
					{/if}
					{#if k.id === 'visitors' && data.totals.returningVisitors}
						<span class="k-sub faint" title="Новых {num(data.totals.newVisitors)}, вернулись {num(data.totals.returningVisitors)}">{num(data.totals.returningVisitors)} вернулись</span>
					{:else if k.id === 'goals'}
						{#if (filters.page || filters.lang) && data.goalsBy === 'visit'}
							<!-- the actions and the conversion are both of the visits with the filter's pages -->
							<span class="k-sub faint" title="Целевые действия и конверсия — визитов, в которых были страницы фильтра; цель могла быть достигнута на любой странице сайта">в визитах с этими страницами · конверсия {pct(data.totals.conversion, 1)}</span>
						{:else if filters.page || filters.lang}
							<!-- an older site server: the actions are counted on the pages of the filter, the conversion is of whole visits -->
							<span class="k-sub faint" title="Целевые действия — только сделанные на страницах фильтра; конверсия — доля визитов с этими страницами, в которых цель достигнута где угодно на сайте">на этих страницах · визитов с целью {pct(data.totals.conversion, 1)}</span>
						{:else}
							<span class="k-sub faint">конверсия {pct(data.totals.conversion, 1)}</span>
						{/if}
					{/if}
				</button>
			{/each}
		</section>

		<section class="panel chart-panel">
			<Chart series={data.series ?? []} metric={CHART_LABELS[metric] ? metric : 'visitors'} step={data.step} labels={CHART_LABELS} {marks} />
			<Marks {marks} {site} onchange={loadMarks} />
		</section>

		{#if data.funnel}<Funnel {site} report={data} {title} {lname} {filter} {compare} />{/if}

		<!-- pages -->
		<section class="panel">
			<div class="panel-head">
				<h2>Что смотрят на сайте</h2>
				<div class="tabs">
					<button class:on={pagesTab === 'top'} onclick={() => (pagesTab = 'top')}>Все страницы</button>
					<button class:on={pagesTab === 'entries'} onclick={() => (pagesTab = 'entries')}>Первые в визите</button>
					<button class:on={pagesTab === 'exits'} onclick={() => (pagesTab = 'exits')}>Последние в визите</button>
					<button class:on={pagesTab === 'missing'} onclick={() => (pagesTab = 'missing')}>Не найдены {#if data.missing?.length}<span class="pill danger">{data.missing.length}</span>{/if}</button>
				</div>
			</div>
			{#key pagesTab}
			<div class="panel-body" in:fade={{ duration: 180 }}>
				{#if pagesTab === 'top'}
					<div class="cols"><span>Страница</span><span>Посетители</span><span>Просмотры</span><span title="Целевые действия: {eventLabel(goal).toLowerCase()}">Целевые</span><span>Время</span></div>
					{#each shown('pages', data.pages ?? []) as p (p.page)}
						<BarRow
							frac={p.visitors / maxOf(data.pages, 'visitors')}
							values={[num(p.visitors), num(p.pageviews), num(p.goals ?? 0), durShort(p.time)]}
							open={!!open[p.page]}
							ontoggle={p.langs.length > 0 ? () => (open[p.page] = !open[p.page]) : null}
							onclick={() => filter('page', p.page)}
							href={pageUrl(p.page, data.defaultLang)}
							title={p.page}
						>
							{#snippet label()}
								<span class="ellipsis">{title(p.page) || p.page}</span>
								{#if title(p.page)}<span class="path ellipsis">{p.page}</span>{/if}
								{#if p.langs.length > 1}<span class="pill">{p.langs.length} яз.</span>{/if}
							{/snippet}
							{#snippet children()}
								{#each p.langs as l (l.lang)}
									<BarRow
										sub
										frac={l.visitors / Math.max(1, p.langs[0].visitors)}
										values={[num(l.visitors), num(l.pageviews), num(l.goals ?? 0), durShort(l.time)]}
										onclick={() => setQuery({ page: p.page, lang: l.lang }, { replace: false })}
										href={pageUrl(p.page, l.lang)}
									>
										{#snippet label()}
											<span class="lang-code">{l.lang || '—'}</span>
											<span class="ellipsis">{lname(l.lang)}</span>
											<span class="faint share">{pct(l.visitors / Math.max(1, p.visitors))}</span>
										{/snippet}
									</BarRow>
								{/each}
							{/snippet}
						</BarRow>
					{:else}
						<div class="empty">За этот период просмотров нет</div>
					{/each}
					{#if (data.pages?.length ?? 0) > LIMIT}
						<button class="more" onclick={() => (showAll.pages = !showAll.pages)}>{moreText('pages', data.pages.length)}</button>
					{/if}
				{:else if pagesTab === 'entries' || pagesTab === 'exits'}
					{@const list = data[pagesTab] ?? []}
					<div class="cols"><span>{pagesTab === 'entries' ? 'С неё начали визит' : 'На ней закончили визит'}</span><span>Визиты</span><span>Конверсия</span><span>Отказы</span></div>
					{#each shown(pagesTab, list) as p (p.page)}
						<BarRow frac={p.visits / maxOf(list, 'visits')} values={[num(p.visits), pct(p.conversion, 1), pct(p.bounce)]} onclick={() => filter('page', p.page)}>
							{#snippet label()}
								<span class="ellipsis">{title(p.page) || p.page}</span>
								{#if title(p.page)}<span class="path ellipsis">{p.page}</span>{/if}
							{/snippet}
						</BarRow>
					{:else}
						<div class="empty">Нет данных</div>
					{/each}
					{#if list.length > LIMIT}
						<button class="more" onclick={() => (showAll[pagesTab] = !showAll[pagesTab])}>{moreText(pagesTab, list.length)}</button>
					{/if}
				{:else}
					<p class="hint">Адреса, по которым приходили люди, а страницы нет. Если адрес знакомый — сделайте перенаправление или верните страницу.</p>
					<div class="cols"><span>Адрес</span><span>Просмотры</span><span>Посетители</span></div>
					{#each data.missing ?? [] as m (m.path)}
						<BarRow frac={m.pageviews / maxOf(data.missing, 'pageviews')} values={[num(m.pageviews), num(m.visitors)]} href={data.origin ? data.origin + m.path : ''}>
							{#snippet label()}<span class="mono ellipsis">{m.path}</span>{/snippet}
						</BarRow>
					{:else}
						<div class="empty">Битых адресов не было</div>
					{/each}
					{#if (data.missing?.length ?? 0) >= ROWS}<p class="hint small-top">Показаны первые {num(data.missing.length)} {plural(data.missing.length, 'адрес', 'адреса', 'адресов')}.</p>{/if}
				{/if}
			</div>
			{/key}
		</section>

		{#if data.paths}<Paths paths={data.paths} {title} {filter} />{/if}

		<div class="grid-2">
			<!-- sources -->
			<section class="panel">
				<div class="panel-head">
					<h2>Откуда пришли</h2>
					<div class="tabs">
						<button class:on={sourcesTab === 'channels'} onclick={() => (sourcesTab = 'channels')}>Каналы</button>
						<button class:on={sourcesTab === 'sources'} onclick={() => (sourcesTab = 'sources')}>Источники</button>
						<button class:on={sourcesTab === 'campaigns'} onclick={() => (sourcesTab = 'campaigns')}>Кампании</button>
						{#if data.via}<button class:on={sourcesTab === 'via'} onclick={() => (sourcesTab = 'via')} title="Где была ссылка: на сайте, в приложении, в письме с меткой">Сайт или приложение</button>{/if}
					</div>
				</div>
				<div class="panel-body">
					<div class="cols"><span></span><span>Посетители</span><span>Конверсия</span></div>
					{#if sourcesTab === 'channels'}
						{#each data.channels ?? [] as c (c.channel)}
							<BarRow frac={c.visitors / maxOf(data.channels, 'visitors')} values={[num(c.visitors), pct(c.conversion, 1)]} onclick={() => filter('channel', c.channel)}>
								{#snippet label()}<span class="ellipsis">{CHANNEL[c.channel] ?? c.channel}</span>{/snippet}
							</BarRow>
						{:else}<div class="empty">Нет данных</div>{/each}
					{:else if sourcesTab === 'sources'}
						{#each shown('sources', data.sources ?? []) as s (s.source)}
							<BarRow
								frac={s.visitors / maxOf(data.sources, 'visitors')}
								values={[num(s.visitors), pct(s.conversion, 1)]}
								onclick={() => filter('source', s.source)}
								open={!!open['src:' + s.source]}
								ontoggle={s.hosts.length > 1 ? () => (open['src:' + s.source] = !open['src:' + s.source]) : null}
							>
								{#snippet label()}
									<span class="ellipsis">{s.source === 'direct' ? 'Прямые заходы' : s.source}</span>
									<span class="faint small">{CHANNEL[s.channel] ?? ''}</span>
								{/snippet}
								{#snippet children()}
									{#each s.hosts as h (h.host)}
										<BarRow sub frac={h.visits / Math.max(1, s.hosts[0].visits)} values={[`${num(h.visits)} виз.`]} title="Визиты с этого адреса">
											{#snippet label()}<span class="ellipsis">{h.host}</span>{/snippet}
										</BarRow>
									{/each}
								{/snippet}
							</BarRow>
						{:else}<div class="empty">Нет данных</div>{/each}
						{#if (data.sources?.length ?? 0) > LIMIT}
							<button class="more" onclick={() => (showAll.sources = !showAll.sources)}>{moreText('sources', data.sources.length)}</button>
						{/if}
					{:else if sourcesTab === 'via' && data.via}
						{#each data.via as v (v.via)}
							{@const key = 'via:' + v.via}
							{@const toggle = v.places?.length ? () => (open[key] = !open[key]) : undefined}
							<BarRow frac={v.visitors / maxOf(data.via, 'visitors')} values={[num(v.visitors), pct(v.conversion, 1)]} onclick={toggle} open={!!open[key]} ontoggle={toggle ?? null}>
								{#snippet label()}
									<span class="ellipsis">{VIA[v.via]?.[0] ?? v.via}</span>
									<span class="faint small ellipsis">{VIA[v.via]?.[1] ?? ''}</span>
								{/snippet}
								{#snippet children()}
									{#each v.places as p (p.name)}
										<BarRow sub frac={p.visits / Math.max(1, v.places[0].visits)} values={[`${num(p.visits)} виз.`, pct(p.conversion, 1)]} title={VIA[v.via]?.[2] ?? ''}>
											{#snippet label()}<span class="ellipsis">{p.name}</span>{/snippet}
										</BarRow>
									{/each}
								{/snippet}
							</BarRow>
						{:else}<div class="empty">Нет данных</div>{/each}
						<p class="hint small-top">
							Приложение видно, когда оно само сообщает о себе (приложения на Android) или открывает ссылку в своём браузере (Facebook, Instagram, TikTok, Telegram на Android…).
							Почта, мессенджеры на iPhone и документы обычно не сообщают ничего — такие переходы попадают в «Без источника», если у ссылки нет метки utm.
						</p>
					{:else}
						{#each data.campaigns ?? [] as c (c.source + c.medium + c.campaign)}
							<BarRow frac={c.visitors / maxOf(data.campaigns, 'visitors')} values={[num(c.visitors), pct(c.conversion, 1)]} onclick={() => c.campaign && filter('campaign', c.campaign)}>
								{#snippet label()}
									<span class="ellipsis">{c.campaign || 'без названия'}</span>
									<span class="faint small ellipsis">{[c.source, c.medium].filter(Boolean).join(' / ')}</span>
								{/snippet}
							</BarRow>
						{:else}
							<div class="empty">Нет визитов с метками utm_*</div>
						{/each}
						{#if (data.campaigns?.length ?? 0) >= ROWS}<p class="hint small-top">Показаны первые {num(data.campaigns.length)} {plural(data.campaigns.length, 'кампания', 'кампании', 'кампаний')}.</p>{/if}
					{/if}
				</div>
			</section>

			<!-- countries -->
			<section class="panel">
				<div class="panel-head">
					<h2>Страны</h2>
					{#if data.geo === 'dbip'}<a class="faint small" href="https://db-ip.com" target="_blank" rel="noopener">IP Geolocation by DB-IP</a>{/if}
				</div>
				<div class="panel-body">
					{#if !countriesKnown}
						<p class="hint">
							{#if data.geo}
								За этот период визитов со страной ещё нет: страну знают визиты после того, как сервер получил базу стран.
							{:else}
								Сервер сайтов ещё не получил базу стран: он скачивает её сам при запуске (бесплатная DB-IP, обновляется раз в месяц) — нужен выход в интернет. Или задайте свой файл в <span class="mono">GEOIP_DB</span>.
							{/if}
						</p>
					{:else}
						<div class="cols"><span></span><span>Посетители</span><span>Конверсия</span></div>
						{#each shown('countries', countries) as c (c.country)}
							<BarRow frac={c.visitors / maxOf(data.countries, 'visitors')} values={[num(c.visitors), pct(c.conversion, 1)]} onclick={() => filter('country', c.country || '-')}>
								{#snippet label()}<span>{flag(c.country)}</span><span class="ellipsis">{country(c.country)}</span>{/snippet}
							</BarRow>
						{/each}
						{#if (data.countries?.length ?? 0) > LIMIT}
							<button class="more" onclick={() => (showAll.countries = !showAll.countries)}>{moreText('countries', data.countries.length)}</button>
						{/if}
					{/if}
				</div>
			</section>

			<!-- new and returning -->
			<section class="panel">
				<div class="panel-head"><h2>Новые и вернувшиеся</h2></div>
				<div class="panel-body">
					{#if data.visitorTypes?.length}
						<div class="cols"><span></span><span>Посетители</span><span>Визиты</span><span>Конверсия</span></div>
						{#each data.visitorTypes as t (t.type)}
							<BarRow
								frac={t.visitors / maxOf(data.visitorTypes, 'visitors')}
								values={[num(t.visitors), num(t.visits), pct(t.conversion, 1)]}
								onclick={t.type === 'unknown' ? undefined : () => filter('visitor', t.type)}
								title={t.type === 'unknown' ? 'Браузер не хранит номер посетителя (запрещено хранилище) — такие визиты считаются по дням' : ''}
							>
								{#snippet label()}<span class="ellipsis">{VISITOR[t.type]}</span>{/snippet}
							</BarRow>
						{/each}
						{#if data.totals.visits}
							<p class="hint small-top">В среднем {(data.totals.visits / Math.max(1, data.totals.visitors)).toFixed(1).replace('.', ',')} визита на посетителя.</p>
						{/if}
					{:else}
						<div class="empty">Нет данных</div>
					{/if}
				</div>
			</section>

			<!-- languages -->
			<section class="panel">
				<div class="panel-head"><h2>Языки страниц</h2><span class="faint small">по языковым версиям</span></div>
				<div class="panel-body">
					<div class="cols"><span></span><span>Посетители</span><span title="Целевые действия: {eventLabel(goal).toLowerCase()}">Целевые</span></div>
					{#each shown('langs', data.langs ?? []) as l (l.lang)}
						<BarRow frac={l.visitors / maxOf(data.langs, 'visitors')} values={[num(l.visitors), num(l.goals ?? 0)]} onclick={l.lang ? () => filter('lang', l.lang) : undefined}>
							{#snippet label()}
								<span class="lang-code">{l.lang || '—'}</span>
								<span class="ellipsis">{lname(l.lang)}</span>
							{/snippet}
						</BarRow>
					{:else}<div class="empty">Нет данных</div>{/each}
					{#if (data.langs?.length ?? 0) > LIMIT}
						<button class="more" onclick={() => (showAll.langs = !showAll.langs)}>{moreText('langs', data.langs.length, data.langs.length >= 1000)}</button>
					{/if}
				</div>
			</section>

			<!-- devices -->
			<section class="panel">
				<div class="panel-head">
					<h2>Устройства</h2>
					<div class="tabs">
						<button class:on={devicesTab === 'devices'} onclick={() => (devicesTab = 'devices')}>Тип</button>
						<button class:on={devicesTab === 'browsers'} onclick={() => (devicesTab = 'browsers')}>Браузеры</button>
						<button class:on={devicesTab === 'os'} onclick={() => (devicesTab = 'os')}>Системы</button>
					</div>
				</div>
				<div class="panel-body">
					<div class="cols"><span></span><span>Посетители</span><span>Конверсия</span></div>
					{#if devicesTab === 'devices'}
						{#each data.devices ?? [] as d (d.device)}
							<BarRow frac={d.visitors / maxOf(data.devices, 'visitors')} values={[num(d.visitors), pct(d.conversion, 1)]} onclick={() => filter('device', d.device)}>
								{#snippet label()}<span class="ellipsis">{DEVICE[d.device] ?? d.device}</span>{/snippet}
							</BarRow>
						{:else}<div class="empty">Нет данных</div>{/each}
					{:else}
						{@const list = data[devicesTab] ?? []}
						{@const key = devicesTab === 'browsers' ? 'browser' : 'os'}
						{#each shown(devicesTab, list) as d (d[key])}
							<BarRow frac={d.visitors / maxOf(list, 'visitors')} values={[num(d.visitors), pct(d.conversion, 1)]} onclick={() => filter(key, d[key])}>
								{#snippet label()}<span class="ellipsis">{d[key] === 'Other' ? 'Другой' : d[key]}</span>{/snippet}
							</BarRow>
						{:else}<div class="empty">Нет данных</div>{/each}
						{#if list.length > LIMIT}
							<button class="more" onclick={() => (showAll[devicesTab] = !showAll[devicesTab])}>{moreText(devicesTab, list.length)}</button>
						{/if}
					{/if}
				</div>
			</section>

			<!-- events -->
			<section class="panel">
				<div class="panel-head">
					<h2>Действия</h2>
					<div class="tabs">
						{#each eventNames as e (e)}
							<button class:on={currentEvent === e} onclick={() => (eventsTab = e)}>{eventLabel(e)}</button>
						{/each}
					</div>
				</div>
				<div class="panel-body">
					{#if eventRows.length}
						<div class="cols"><span>{currentEvent === 'outbound' ? 'Сайт' : currentEvent === 'language' ? 'Язык' : 'Инструмент'}</span><span>Раз</span><span>Посетители</span></div>
						{#each shown('ev:' + currentEvent, eventRows) as e (e.detail)}
							<BarRow frac={e.count / maxOf(eventRows, 'count')} values={[num(e.count), num(e.visitors)]} onclick={() => filter('event', `${e.name}:${e.detail}`)}>
								{#snippet label()}<span class="ellipsis">{currentEvent === 'language' ? lname(e.detail) : currentEvent === 'outbound' ? e.detail : e.detail ? toolName(e.detail) : '—'}</span>{/snippet}
							</BarRow>
						{/each}
						{#if eventRows.length > LIMIT}
							<button class="more" onclick={() => (showAll['ev:' + currentEvent] = !showAll['ev:' + currentEvent])}>{moreText('ev:' + currentEvent, eventRows.length, (data.events?.length ?? 0) >= ROWS * 4)}</button>
						{/if}
					{:else}
						<div class="empty">За этот период действий не было</div>
					{/if}
				</div>
			</section>
		</div>

		{#if data.vitals}<Speed vitals={data.vitals} {title} {filter} />{/if}

		<p class="foot faint">
			Счётчик сайта: без cookies и без сохранения IP. Посетитель — браузер со случайным номером (хранится в нём 13 месяцев; без него считается по дням). Чтобы не считать свои визиты, откройте сайт один раз с адресом
			<a class="link" href="{site.base}/#no-stats" target="_blank" rel="noopener">{site.host}/#no-stats</a>.
		</p>
	{/if}
</div>

<style>
	.title {
		display: flex;
		align-items: center;
		gap: 14px;
		flex-wrap: wrap;
	}
	.tools {
		display: flex;
		align-items: center;
		gap: 10px;
		max-width: 100%;
		overflow-x: auto;
	}
	.live-btn {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		height: 28px;
		padding: 0 10px;
		border: 1px solid var(--hairline);
		border-radius: 999px;
		background: var(--card);
		font-size: 13px;
		cursor: pointer;
	}
	.live-btn .num {
		font-weight: 700;
	}
	.live-flag {
		font-size: 14px;
		line-height: 1;
	}
	.live-countries {
		display: flex;
		flex-wrap: wrap;
		gap: 6px 14px;
		padding: 4px 0 8px;
		margin-bottom: 4px;
		border-bottom: 1px solid var(--hairline);
		font-size: 13px;
	}
	.live-country {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	.live-panel {
		padding: 8px 14px;
		margin-bottom: 14px;
	}
	.live-row {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 5px 0;
	}
	.live-row .ellipsis {
		flex: 1;
	}
	.chips {
		display: flex;
		align-items: center;
		gap: 8px;
		flex-wrap: wrap;
		margin: -4px 0 14px;
		color: var(--faint);
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		max-width: 320px;
		height: 28px;
		padding: 0 8px 0 10px;
		border: 1px solid var(--accent-soft);
		border-radius: 8px;
		background: var(--accent-wash);
		color: var(--text);
		font-size: 13px;
		cursor: pointer;
	}
	.chip:hover {
		border-color: var(--accent);
	}
	.page > :global(*) {
		transition: opacity 0.2s;
	}
	/* the numbers of the period before the one just picked, while its own are on their way */
	.page.stale > :global(:not(.page-head, .chips, .error-box)) {
		opacity: 0.5;
	}
	.kpis {
		display: grid;
		grid-template-columns: repeat(6, minmax(0, 1fr));
		gap: 10px;
	}
	.kpi {
		display: grid;
		align-content: start;
		gap: 2px;
		padding: 12px 14px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--card);
		text-align: left;
		cursor: pointer;
		min-width: 0;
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
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.chart-panel {
		padding: 14px 12px 6px;
		margin: 14px 0;
	}
	section.panel {
		margin-bottom: 14px;
	}
	.grid-2 > .panel {
		margin-bottom: 0;
	}
	.grid-2 {
		margin-bottom: 14px;
	}
	.page :global(.cols) {
		display: flex;
		gap: 6px;
		padding: 0 0 4px 28px;
		font-size: 11.5px;
		font-weight: 550;
		color: var(--faint);
	}
	.page :global(.cols span:first-child) {
		flex: 1;
		padding-left: 9px;
	}
	.page :global(.cols span:not(:first-child)) {
		width: 72px;
		text-align: right;
		white-space: nowrap;
	}
	.page :global(.path) {
		color: var(--faint);
		font-size: 12px;
		flex: 0 1 auto;
	}
	.page :global(.lang-code) {
		display: inline-grid;
		place-items: center;
		min-width: 28px;
		height: 18px;
		padding: 0 4px;
		border-radius: 5px;
		background: var(--fill);
		font-size: 11px;
		font-weight: 700;
		text-transform: uppercase;
		color: var(--muted);
	}
	.page :global(.share) {
		margin-left: auto;
		font-size: 12px;
	}
	.small {
		font-size: 12px;
	}
	.page :global(.more) {
		margin: 6px 0 0 28px;
		border: 0;
		background: none;
		color: var(--accent-text);
		font-weight: 550;
		font-size: 13px;
		cursor: pointer;
		padding: 4px 9px;
	}
	.goal {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-size: 13px;
	}
	.goal .select {
		width: auto;
		height: 30px;
	}
	.k-sub {
		font-size: 11.5px;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.small-top {
		margin: 8px 0 0 28px !important;
	}
	.page :global(.hint) {
		margin: 0 0 10px;
		font-size: 13px;
		color: var(--muted);
	}
	.foot {
		font-size: 12.5px;
		margin: 6px 2px 0;
	}
	@media (max-width: 1100px) {
		.kpis {
			grid-template-columns: repeat(3, minmax(0, 1fr));
		}
	}
	@media (max-width: 600px) {
		.kpis {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.tools {
			flex-wrap: wrap;
			width: 100%;
			overflow: visible;
		}
		.goal {
			flex: 1;
			min-width: 0;
		}
		.goal .select {
			flex: 1;
			min-width: 0;
		}
		.tools .seg {
			display: flex;
			width: 100%;
			overflow-x: auto;
			scrollbar-width: none;
		}
		.tools .seg::-webkit-scrollbar {
			display: none;
		}
		.tools .seg button {
			flex: 1 0 auto;
			padding: 0 6px;
			font-size: 12px;
		}
	}
	@container (max-width: 360px) {
		.page :global(.cols span:not(:first-child):not(:nth-child(2))) {
			display: none;
		}
	}
</style>
