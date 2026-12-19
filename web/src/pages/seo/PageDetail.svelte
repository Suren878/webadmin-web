<script>
	// One page in Google: its clicks, impressions, CTR and position by day, the searches it was
	// shown for, countries and devices, Google's word on its indexing, its snippet as the last
	// check read it, and its changes with what followed.
	import { num, country, flag, langName, DEVICE } from '../../lib/format.js';
	import { position, share, coverage, shortDate, width, FIELD, VERDICT, posChange } from '../../lib/seo.js';
	import { setQuery, to } from '../../lib/router.svelte.js';
	import Chart from '../../components/Chart.svelte';
	import Delta from '../../components/Delta.svelte';
	import Num from '../../components/Num.svelte';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ site: any, data: any }} */
	let { site, data } = $props();

	let metric = $state('clicks');
	let shownQ = $state(30);
	const KPI = [
		{ id: 'clicks', label: 'Клики', fmt: (v) => num(Math.round(v)) },
		{ id: 'impressions', label: 'Показы', fmt: (v) => num(Math.round(v)) },
		{ id: 'ctr', label: 'CTR', fmt: share, points: true },
		{ id: 'position', label: 'Средняя позиция', fmt: position, inverse: true }
	];
	const LABELS = { clicks: 'Клики', impressions: 'Показы', ctr: 'CTR', position: 'Позиция' };
	const FORMATS = { ctr: share, position };
	const GSC_DEVICE = { desktop: DEVICE.desktop, mobile: DEVICE.phone, tablet: DEVICE.tablet };
	const ins = $derived(data.inspection ? coverage(data.inspection.coverage || data.inspection.verdict) : null);
	const back = () => setQuery({ page: null }, { replace: false });
</script>

<div class="head">
	<button class="btn ghost small" onclick={back}><Icon d={I.left} size={14} />Назад</button>
	<div class="title">
		<h2 class="ellipsis">{data.title || data.route}</h2>
		<div class="sub">
			<span class="lang">{data.lang}</span>
			<span class="faint">{langName(data.lang)}</span>
			<a class="link ellipsis" href={site.base + data.path} target="_blank" rel="noopener">{data.path} <Icon d={I.external} size={12} /></a>
		</div>
	</div>
	<div class="acts">
		{#if data.article}<a class="btn small" href={to(`/articles/${site.key}/${data.article}`)}><Icon d={I.edit} size={14} />Статья</a>{/if}
		<a class="btn small ghost" href={to(`/traffic/${site.key}?period=30d&page=${encodeURIComponent(data.route)}&lang=${encodeURIComponent(data.lang)}`)}><Icon d={I.chart} size={14} />Посещаемость</a>
	</div>
</div>

<section class="kpis">
	{#each KPI as k (k.id)}
		<button class="kpi" class:on={metric === k.id} onclick={() => (metric = k.id)}>
			<span class="k-label">{k.label}</span>
			<span class="k-value num"><Num value={data.totals[k.id]} format={k.fmt} /></span>
			{#if data.previous?.impressions}
				{@const pc = k.id === 'position' ? posChange(data.totals.position, data.previous.position) : null}
				<span class="k-delta">
					{#if pc}<span class="pc {pc.cls}" title="Изменение в местах">{pc.text}</span>{:else}<Delta cur={data.totals[k.id]} prev={data.previous[k.id]} inverse={k.inverse} points={k.points} />{/if}
					<span class="faint">было {k.fmt(data.previous[k.id])}</span>
				</span>
			{/if}
		</button>
	{/each}
</section>
<section class="panel chart">
	<Chart series={data.series} {metric} step="day" labels={LABELS} formats={FORMATS} invert={metric === 'position'} minTop={metric === 'ctr' ? 0.01 : metric === 'position' ? 10 : 4} />
</section>

<div class="grid">
	<section class="panel">
		<div class="panel-head"><h2>Запросы</h2><span class="faint small">{num(data.queries.length)}</span></div>
		<div class="q-list">
			<div class="qrow head"><span>Запрос</span><span>Клики</span><span>Показы</span><span>CTR</span><span>Позиция</span></div>
			{#each data.queries.slice(0, shownQ) as q (q.query)}
				<div class="qrow">
					<span class="q">{q.query}</span>
					<span class="num">{num(q.clicks)}</span>
					<span class="num">{num(q.impressions)}</span>
					<span class="num">{share(q.ctr)}</span>
					<span class="num"><span class="pos">{position(q.position)}</span></span>
				</div>
			{:else}
				<div class="empty">Запросов не видно (Google скрывает редкие).</div>
			{/each}
		</div>
		{#if data.queries.length > shownQ}<button class="btn ghost small more" onclick={() => (shownQ += 100)}>Показать ещё</button>{/if}
	</section>

	<div class="col">
		<section class="panel box">
			<h3>Google об этой странице</h3>
			{#if ins}
				<div class="state {ins.kind}"><span class="dot {ins.kind === 'ok' ? 'ok' : ins.kind}"></span>{ins.title}</div>
				{#if ins.help}<p class="muted small">{ins.help}</p>{/if}
				<div class="facts">
					{#if data.inspection.crawled}<span><span class="faint">Сканировал:</span> {shortDate(data.inspection.crawled)}</span>{/if}
					{#if data.inspection.googleCanonical && data.inspection.googleCanonical !== data.inspection.userCanonical}
						<span><span class="faint">Главной считает:</span> {data.inspection.googleCanonical.replace(site.origin, '')}</span>
					{/if}
					<span class="faint">Проверено {shortDate(data.inspection.checked)}</span>
				</div>
			{:else}
				<p class="muted small">Ещё не проверена: админка спрашивает Google о каждой странице раз в неделю.</p>
			{/if}
		</section>

		<section class="panel box">
			<h3>Как видит поисковик</h3>
			{#if data.meta}
				<div class="snippet">
					<div class="s-title">{data.meta.title}</div>
					<div class="s-url">{site.origin}{data.path}</div>
					<div class="s-desc">{data.meta.description}</div>
				</div>
				<div class="facts">
					<span class:over={width(data.meta.title) > 60}><span class="faint">Title:</span> {width(data.meta.title)} из 60</span>
					<span class:over={width(data.meta.description) > 160}><span class="faint">Описание:</span> {width(data.meta.description)} из 160</span>
					{#if data.meta.h1}<span><span class="faint">H1:</span> {data.meta.h1}</span>{/if}
				</div>
			{:else}
				<p class="muted small">Появится после проверки сайта (вкладка «Аудит»).</p>
			{/if}
		</section>

		{#if data.changes?.length}
			<section class="panel box">
				<h3>Правки</h3>
				{#each data.changes as c (c.date + c.field)}
					{@const v = VERDICT[c.verdict]}
					<div class="chg">
						<div><span class="faint">{shortDate(c.date)} · {FIELD[c.field] ?? c.field}</span> {#if v}<span class="verdict {v[1]}">{v[0]}</span>{/if}</div>
						<div class="was">{c.before}</div>
						<div>{c.after}</div>
					</div>
				{/each}
			</section>
		{/if}

		<section class="panel box">
			<h3>Страны и устройства</h3>
			<div class="mini">
				{#each data.countries.slice(0, 8) as c (c.country)}
					<div class="mrow"><span>{flag(c.country)}</span><span class="ellipsis">{c.country ? country(c.country) : 'Неизвестно'}</span><span class="num">{num(c.clicks)}</span><span class="num faint">{num(c.impressions)}</span></div>
				{/each}
				{#each data.devices as d (d.device)}
					<div class="mrow dev"><span></span><span class="ellipsis">{GSC_DEVICE[d.device] ?? d.device}</span><span class="num">{num(d.clicks)}</span><span class="num faint">поз. {position(d.position)}</span></div>
				{/each}
			</div>
		</section>
	</div>
</div>

<style>
	.small {
		font-size: 12.5px;
	}
	.head {
		display: flex;
		align-items: center;
		gap: 12px;
		margin-bottom: 14px;
	}
	.title {
		flex: 1;
		min-width: 0;
	}
	.title h2 {
		margin: 0;
		font-size: 18px;
	}
	.sub {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
		font-size: 13px;
	}
	.link {
		display: inline-flex;
		align-items: center;
		gap: 4px;
	}
	.acts {
		display: flex;
		gap: 8px;
	}
	.lang {
		flex: none;
		min-width: 26px;
		height: 18px;
		padding: 0 5px;
		border-radius: 5px;
		background: var(--fill);
		color: var(--muted);
		font-size: 10.5px;
		font-weight: 700;
		line-height: 18px;
		text-align: center;
		text-transform: uppercase;
	}
	.kpis {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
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
		color: var(--text);
		text-align: left;
		cursor: pointer;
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
	.chart {
		margin: 14px 0;
		padding: 14px 14px 6px;
	}
	.grid {
		display: grid;
		grid-template-columns: minmax(0, 1.3fr) minmax(0, 1fr);
		gap: 14px;
		align-items: start;
	}
	.col {
		display: grid;
		gap: 14px;
		min-width: 0;
	}
	.q-list {
		padding: 0 8px 6px;
	}
	.qrow {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 60px 70px 60px 64px;
		gap: 10px;
		align-items: center;
		padding: 6px 8px;
		border-radius: 8px;
		font-size: 13px;
	}
	.qrow:not(.head):hover {
		background: var(--hover);
	}
	.qrow.head {
		font-size: 11.5px;
		color: var(--faint);
		font-weight: 550;
	}
	.qrow > :not(:first-child) {
		text-align: right;
	}
	.q {
		overflow-wrap: anywhere;
	}
	.pos {
		display: inline-block;
		min-width: 34px;
		padding: 0 5px;
		border-radius: 6px;
		background: var(--fill);
		font-weight: 600;
		text-align: center;
	}
	.more {
		margin: 0 0 12px 16px;
	}
	.box {
		padding: 14px 16px;
		display: grid;
		gap: 8px;
	}
	.box h3 {
		margin: 0;
		font-size: 14px;
	}
	.box p {
		margin: 0;
		line-height: 1.5;
	}
	.state {
		display: flex;
		align-items: center;
		gap: 8px;
		font-weight: 600;
	}
	.state.ok {
		color: var(--ok);
	}
	.state.warn {
		color: var(--warn);
	}
	.state.danger {
		color: var(--danger);
	}
	.facts {
		display: grid;
		gap: 3px;
		font-size: 12.5px;
		overflow-wrap: anywhere;
	}
	.over {
		color: var(--warn);
	}
	.snippet {
		display: grid;
		gap: 2px;
		font-family: Arial, sans-serif;
	}
	.s-title {
		font-size: 17px;
		color: #8ab4f8;
		overflow-wrap: anywhere;
	}
	:global([data-theme='light']) .s-title {
		color: #1a0dab;
	}
	.s-url {
		font-size: 12.5px;
		color: var(--ok);
		overflow-wrap: anywhere;
	}
	.s-desc {
		font-size: 13px;
		color: var(--muted);
		line-height: 1.45;
	}
	.chg {
		display: grid;
		gap: 2px;
		font-size: 13px;
	}
	.chg + .chg {
		padding-top: 8px;
		border-top: 1px solid var(--hairline);
	}
	.was {
		color: var(--faint);
		text-decoration: line-through;
	}
	.verdict {
		margin-left: 6px;
		padding: 1px 6px;
		border-radius: 5px;
		background: var(--fill);
		font-size: 11.5px;
		font-weight: 600;
	}
	.verdict.ok {
		color: var(--ok);
	}
	.verdict.danger {
		color: var(--danger);
	}
	.mini {
		display: grid;
		gap: 2px;
	}
	.mrow {
		display: grid;
		grid-template-columns: 22px minmax(0, 1fr) 50px 70px;
		gap: 8px;
		align-items: center;
		font-size: 13px;
		padding: 2px 0;
	}
	.mrow > .num {
		text-align: right;
	}
	.mrow.dev:first-of-type,
	.mrow:not(.dev) + .dev {
		margin-top: 6px;
		padding-top: 8px;
		border-top: 1px solid var(--hairline);
	}
	@media (max-width: 1000px) {
		.grid {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	@media (max-width: 700px) {
		.head {
			flex-wrap: wrap;
		}
		.title {
			order: 3;
			flex-basis: 100%;
		}
		.kpis {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.qrow {
			grid-template-columns: minmax(0, 1fr) 44px 56px 52px;
		}
		.qrow > :nth-child(4) {
			display: none;
		}
	}
</style>
