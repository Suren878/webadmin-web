<script>
	import { tick } from 'svelte';
	import { num, pct, country } from '../../lib/format.js';
	import { position, shortDate } from '../../lib/seo.js';
	import { to } from '../../lib/router.svelte.js';
	import Chart from '../../components/Chart.svelte';
	import Icon, { I } from '../../components/Icon.svelte';

	let { site, period, report, tracked, edit } = $props();

	const labels = { position: 'Позиция', impressions: 'Показы', clicks: 'Клики', ctr: 'CTR' };
	const formats = { position, ctr: (n) => pct(n, 1) };
	const external = $derived(report.external?.source ? report.external : null);
	const filters = [
		['all', 'Все запросы'], ['tracked', 'Отслеживаемые'], ['opportunity', 'Возможности'],
		['drop', 'Позиция снизилась'], ['rise', 'Позиция выросла'], ['missing', 'Без данных Google']
	];
	const sorts = $derived([
		['impressions', 'Больше показов'], ['clicks', 'Больше кликов'], ['ctr', 'Выше CTR'],
		['position', 'Лучшая позиция'], ['fall', 'Падение позиции'],
		...(external ? [['volume', 'Выше спрос'], ['difficulty', 'Ниже сложность']] : [])
	]);
	const advice = {
		snippet: 'За три дня или больше набралось не менее 30 показов без кликов. Проверьте, как заголовок и описание отвечают на запрос.',
		near: 'Средняя позиция от 4 до 15 при 30 и более показах минимум за три дня. Проверьте полноту ответа и ссылки на страницу.'
	};
	const opportunity = (m) => !m || m.impressions < 30 || m.days < 3 ? null
		: !m.clicks ? 'snippet' : m.position >= 4 && m.position <= 15 ? 'near' : null;
	const format = (key, n) => n == null ? '—' : (formats[key] ?? num)(n);
	const pageReport = (page) => to('/seo/' + site.key + '?tab=queries&page=' + encodeURIComponent(page));

	let term = $state('');
	let filter = $state('all');
	let sort = $state('impressions');
	let selected = $state('');
	let metric = $state('position');
	let weekly = $state(false);
	let detail = $state();
	const search = $derived(term.toLowerCase().trim());
	const watched = $derived(new Set(tracked.map((q) => q.toLowerCase())));
	const rows = $derived.by(() => {
		const rows = report.rows.map((r) => {
			const current = r.current;
			const fall = current?.position && r.previous?.position ? current.position - r.previous.position : null;
			return { ...r, tracked: watched.has(r.query.toLowerCase()), fall, opportunity: opportunity(current) };
		});
		const known = new Set(rows.map((r) => r.query.toLowerCase()));
		for (const query of tracked) {
			if (!known.has(query.toLowerCase())) rows.push({ query, tracked: true, pending: true });
		}
		return rows;
	});
	const filtered = $derived.by(() => {
		const value = (r) => r.current?.[sort] ?? r[sort];
		return rows.filter((r) => r.query.toLowerCase().includes(search) && (
			filter === 'all' || filter === 'tracked' && r.tracked || filter === 'opportunity' && r.opportunity
			|| filter === 'drop' && r.fall > 0 || filter === 'rise' && r.fall < 0 || filter === 'missing' && !r.current
		)).sort((a, b) => {
			const x = value(a), y = value(b);
			if (x == null || y == null) return Number(x == null) - Number(y == null);
			return ['position', 'difficulty'].includes(sort) ? x - y : y - x;
		});
	});
	let limit = $derived((void filtered, 20));
	const active = $derived(filtered.find((r) => r.query === selected) ?? filtered[0]);
	const weeks = $derived(weekly || !active?.days);
	const series = $derived.by(() => {
		const points = weeks ? active?.weeks : active?.days;
		return (points ?? []).map((p, index) => {
			// Use a local calendar at noon so the chart labels keep the reporting dates.
			const date = new Date(period.to + 'T12:00:00');
			date.setDate(date.getDate() - (points.length - index) * (weeks ? 7 : 1) + 1);
			return { t: date.getTime() / 1000, impressions: p?.[0] ?? null, clicks: p?.[1] ?? null,
				position: p?.[2] ?? null, ctr: p ? p[1] / p[0] : null };
		});
	});

	async function choose(query) {
		selected = query;
		await tick();
		detail?.focus({ preventScroll: true });
		detail?.scrollIntoView({ block: 'nearest' });
	}
</script>

{#snippet movement(fall)}
	{#if fall != null}
		<span class="move" class:up={fall < 0} class:down={fall > 0}>
			{fall === 0 ? 'Без изменений' : (fall > 0 ? '↓ ' : '↑ ') + position(Math.abs(fall))}
		</span>
	{/if}
{/snippet}

<section class="panel">
	<div class="panel-head">
		<h2>Динамика запросов</h2>
		{#if period?.to}<span class="muted">{shortDate(period.from)} — {shortDate(period.to)} · все страны и языки</span>{/if}
		<a class="link" href={to('/seo/' + site.key + '?tab=queries')}>Отчёт Google →</a>
	</div>
	<div class="panel-body">
		<div class="tools">
			<input class="input" type="search" aria-label="Найти запрос" placeholder="Найти запрос" bind:value={term} />
			<select class="select" aria-label="Фильтр запросов" bind:value={filter}>
				{#each filters as [value, label]}<option {value}>{label}</option>{/each}
			</select>
			<select class="select" aria-label="Сортировка запросов" bind:value={sort}>
				{#each sorts as [value, label]}<option {value}>{label}</option>{/each}
			</select>
		</div>
		{#if !period?.to}
			<p class="muted">Ожидаем первую выгрузку Search Console. Пока доступны добавленные вручную запросы и импортированные показатели.</p>
		{:else if report.coverage < 56}
			<p class="muted">Загружено дней — {report.coverage} из 56. Для сравнения нужны два полных периода по 28 дней.</p>
		{/if}
		{#if active}
			<div class="heading" bind:this={detail} tabindex="-1">
				<h3>{active.query}</h3>
				{#if active.tracked}<span class="pill accent">Отслеживается</span>
				{:else if edit}<button class="btn small" onclick={() => edit(active.query)}><Icon d={I.plus} size={14} />Отслеживать</button>{/if}
				{#if active.days}
					<div class="seg" role="group" aria-label="Интервал графика">
						<button class:on={!weeks} aria-pressed={!weeks} onclick={() => weekly = false}>28 дней</button>
						<button class:on={weeks} aria-pressed={weeks} onclick={() => weekly = true}>8 недель</button>
					</div>
				{/if}
			</div>
			{#if series.length}
				<div class="metrics" role="group" aria-label="Показатель на графике">
					{#each Object.entries(labels) as [key, label]}
						<button class:active={metric === key} aria-pressed={metric === key} onclick={() => metric = key}>
							<span>{label} за 28 дн.</span>
							<div class="measure">
								<b>{format(key, active.current?.[key])}</b>
								{#if key === 'position'}{@render movement(active.fall)}{/if}
							</div>
							<span>Ранее {format(key, active.previous?.[key])}</span>
						</button>
					{/each}
				</div>
				<div class="history">
					<Chart {series} {metric} step="day" {labels} {formats}
						invert={metric === 'position'} minTop={metric === 'ctr' ? 0.01 : metric === 'position' ? 10 : 4} />
				</div>
				<div class="muted caption">
					{weeks ? 'По неделям, даты начала интервалов.' : 'По дням.'}
					{metric === 'position' ? 'Позиция взвешена по показам. Чем ближе к 1, тем лучше.' : ''}
					Пропуск означает отсутствие данных.
				</div>
			{/if}
			{#if !active.current}
				<p class="note">{active.pending ? 'Запрос добавлен. Дождитесь следующего расчёта плана.' : 'За последние 28 дней для этой фразы нет открытых данных о показах сайта в Google.'}</p>
			{:else if active.opportunity}
				<p class="note"><b>Что проверить.</b> {advice[active.opportunity]}</p>
			{/if}
			{#if active.pages?.length}
				<b>Страницы с наибольшим числом показов</b>
				{#each active.pages as [path, views, clicks, pos]}
					<div class="landing">
						<a class="link" href={pageReport(path)}>{path}</a>
						<span class="muted">Показы {num(views)} · клики {num(clicks)} · позиция {position(pos)}</span>
					</div>
				{/each}
			{/if}
			<div class="market">
				<span>Спрос в месяц <b>{num(active.volume)}</b></span>
				<span>Сложность <b>{active.difficulty == null ? '—' : active.difficulty + '/100'}</b></span>
				<span class="muted">
					{#if external && (active.volume != null || active.difficulty != null)}
						{external.source} · {external.market === 'GLOBAL' ? 'Все страны' : country(external.market)} · {external.date}
					{:else}Нет внешней оценки для этой фразы{/if}
				</span>
			</div>
		{:else}
			<div class="empty">
				{#if rows.length}Нет запросов по заданным условиям.
					<button class="btn small" onclick={() => { term = ''; filter = 'all'; }}>Сбросить фильтры</button>
				{:else}Список запросов пока пуст.{/if}
			</div>
		{/if}
	</div>
</section>

{#if filtered.length}
	<section class="panel">
		<div class="panel-head">
			<h2>Запросы · {num(filtered.length)}</h2>
			<span class="muted">Выберите строку для просмотра динамики</span>
		</div>
		<div class="panel-body">
			<div class="row head" class:extended={!!external}>
				<span>Запрос</span>
				{#each Object.values(labels) as label}<span>{label}</span>{/each}
				{#if external}<span>Спрос</span><span>Сложность</span>{/if}
			</div>
			{#each filtered.slice(0, limit) as row (row.query)}
				<button class="row" class:extended={!!external} aria-pressed={row.query === active.query} onclick={() => choose(row.query)}>
					<span class="phrase">
						<span>{row.query}</span>
						{#if row.tracked}<span class="marker">Отслеживается</span>{/if}
						{#if row.opportunity}<span class="marker">{row.opportunity === 'near' ? 'Позиция 4–15' : 'Без кликов'}</span>{/if}
					</span>
					{#each Object.entries(labels) as [key, label]}
						<span data-label={label}>{format(key, row.current?.[key])}
							{#if key === 'position' && row.fall}{@render movement(row.fall)}{/if}
						</span>
					{/each}
					{#if external}
						<span data-label="Спрос">{num(row.volume)}</span>
						<span data-label="Сложность">{num(row.difficulty)}</span>
					{/if}
				</button>
			{/each}
			{#if limit < filtered.length}<button class="btn small more" onclick={() => limit += 20}>Показать ещё {Math.min(20, filtered.length - limit)}</button>{/if}
			<p class="muted caption">
				Отслеживаемые запросы и до {report.top} фраз с наибольшим числом показов. Google скрывает часть запросов.
				{#if report.partial}Выборка сокращена из-за размера отчёта.{/if}
			</p>
		</div>
	</section>
{/if}

<style>
	.tools { display: grid; grid-template-columns: minmax(0, 1fr) 200px 180px; gap: 8px; }
	.heading, .market, .landing, .measure {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 5px 12px;
	}
	.heading { padding: 18px 0 12px; }
	.heading:focus { outline: none; }
	h3 { font-size: 17px; }
	.seg { margin-left: auto; }
	.metrics { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px; margin-bottom: 10px; }
	.metrics button, button.row {
		cursor: pointer;
		text-align: left;
		border: none;
		border-radius: 9px;
		background: transparent;
	}
	.metrics button { padding: 10px; color: var(--muted); font-size: 12px; }
	.metrics button:hover, button.row:hover { background: var(--hover); }
	.metrics button.active, button.row[aria-pressed='true'] { background: var(--accent-wash); }
	.metrics button.active { box-shadow: inset 0 0 0 1px var(--accent); color: var(--accent-text); }
	.metrics b { color: var(--text); font-size: 21px; }
	.move { font-size: 12px; font-weight: 600; white-space: nowrap; }
	.up { color: var(--ok); }
	.down { color: var(--danger); }
	/* The chart rerenders one frame after its container shrinks. Keep room for the last date. */
	.history { overflow: clip; padding: 0 16px 0 4px; }
	.caption { font-size: 12px; margin: 10px 0; }
	.landing { justify-content: space-between; padding-top: 6px; }
	.market { margin-top: 12px; border-top: 1px solid var(--hairline); padding-top: 12px; }
	.market b { margin-left: 4px; }
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 106px 84px 68px 63px;
		align-items: center;
		gap: 8px;
		padding: 9px;
		width: 100%;
	}
	.row.extended { grid-template-columns: minmax(0, 1fr) 100px 74px 64px 60px 100px 72px; }
	.row.head { font-size: 12px; color: var(--muted); }
	.row > span:not(:first-child) { text-align: right; }
	.marker { display: inline-block; font-size: 11px; color: var(--accent-text); margin-left: 4px; }
	.more { margin-top: 10px; }
	@container (max-width: 720px) {
		.row, .row.extended { grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 5px; }
		.row.extended { grid-template-columns: repeat(3, minmax(0, 1fr)); }
		.row + .row { border-top: 1px solid var(--hairline); border-radius: 0; }
		.row.head { display: none; }
		.row > span:not(:first-child) { text-align: left; }
		.row [data-label]::before { content: attr(data-label); display: block; color: var(--muted); font-size: 11px; }
		.phrase { grid-column: 1 / -1; font-weight: 550; }
		.move { display: block; }
		.metrics { grid-template-columns: repeat(2, minmax(0, 1fr)); }
		.tools { grid-template-columns: repeat(2, minmax(0, 1fr)); }
		.tools input { grid-column: 1 / -1; }
		.seg { margin-left: 0; }
	}
	@container (max-width: 400px) {
		.tools { grid-template-columns: minmax(0, 1fr); }
		.row, .row.extended { grid-template-columns: repeat(2, minmax(0, 1fr)); }
	}
</style>
