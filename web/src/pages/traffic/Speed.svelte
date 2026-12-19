<script>
	// How fast the pages are on the visitors' own devices (Core Web Vitals, as Google judges them:
	// the value 75% of loads are faster than), phones and computers apart: in all and by page.
	import { num, pct } from '../../lib/format.js';
	import BarRow from '../../components/BarRow.svelte';

	/** @type {{ vitals: any, title: (page: string) => string, filter: (k: string, v: string) => void }} */
	let { vitals, title, filter } = $props();

	const METRICS = [
		{ id: 'lcp', name: 'Загрузка', full: 'LCP — когда показалось главное на странице', good: 2500, poor: 4000 },
		{ id: 'inp', name: 'Отклик', full: 'INP — как быстро страница отвечает на нажатия', good: 200, poor: 500 },
		{ id: 'cls', name: 'Сдвиги', full: 'CLS — насколько прыгает вёрстка при загрузке', good: 100, poor: 250 },
		{ id: 'fcp', name: 'Первый кадр', full: 'FCP — когда появилось первое содержимое', good: 1800, poor: 3000 },
		{ id: 'ttfb', name: 'Ответ сервера', full: 'TTFB — когда пришёл первый байт страницы', good: 800, poor: 1800 }
	];
	const MAIN = METRICS.slice(0, 3);
	let device = $state(/** @type {'mobile' | 'desktop'} */ ('mobile'));
	let all = $state(false);
	const LIMIT = 12;

	// phones by default, unless only computers were measured
	$effect(() => {
		if (vitals && !vitals.mobile?.n && vitals.desktop?.n) device = 'desktop';
	});

	const cur = $derived(vitals?.[device] ?? {});
	const pages = $derived((vitals?.pages ?? []).filter((p) => p[device]?.n));
	const shown = $derived(all ? pages : pages.slice(0, LIMIT));
	const max = $derived(Math.max(1, ...pages.map((p) => p[device].n)));

	/** milliseconds as «1,8 с» or «180 мс»; CLS (×1000) as «0,05» */
	function show(id, v) {
		if (v == null) return '—';
		if (id === 'cls') return (v / 1000).toFixed(2).replace('.', ',');
		return v >= 1000 ? `${(v / 1000).toFixed(1).replace('.', ',')} с` : `${Math.round(v)} мс`;
	}
	const grade = (m, v) => (v == null ? '' : v <= m.good ? 'good' : v <= m.poor ? 'ni' : 'poor');
	// the same words for every metric: «медленно» says nothing of the layout's shifts
	const GRADE = { good: 'хорошо', ni: 'можно лучше', poor: 'плохо' };
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Скорость</h2>
		<div class="tabs">
			<button class:on={device === 'mobile'} onclick={() => (device = 'mobile')}>Телефоны {#if vitals?.mobile?.n}<span class="faint">{num(vitals.mobile.n)}</span>{/if}</button>
			<button class:on={device === 'desktop'} onclick={() => (device = 'desktop')}>Компьютеры {#if vitals?.desktop?.n}<span class="faint">{num(vitals.desktop.n)}</span>{/if}</button>
		</div>
	</div>
	<div class="panel-body">
		{#if !vitals?.mobile?.n && !vitals?.desktop?.n}
			<p class="hint">
				Замеров за этот период нет. Их присылают браузеры посетителей, когда уходят со страницы (Chrome, Edge, Firefox; Safari — частично) — после обновления сайта с новым счётчиком.
			</p>
		{:else if !cur.n}
			<div class="empty">С {device === 'mobile' ? 'телефонов' : 'компьютеров'} замеров нет</div>
		{:else}
			<div class="metrics">
				{#each METRICS as m (m.id)}
					{@const v = cur[m.id]}
					<div class="metric {grade(m, v?.p75)}" class:minor={!MAIN.includes(m)} title={m.full}>
						<span class="m-name">{m.name} <span class="faint">{m.id.toUpperCase()}</span></span>
						<span class="m-val num">{show(m.id, v?.p75)}</span>
						{#if v}
							<span class="m-bar" title="Хорошо {pct(v.good)} · можно лучше {pct(1 - v.good - v.poor)} · плохо {pct(v.poor)}">
								<span class="g" style:width="{v.good * 100}%"></span><span class="n" style:width="{(1 - v.good - v.poor) * 100}%"></span><span class="p" style:width="{v.poor * 100}%"></span>
							</span>
							<span class="m-grade">{GRADE[grade(m, v.p75)]}</span>
						{/if}
					</div>
				{/each}
			</div>

			<div class="cols"><span>Страница</span><span>Загрузок</span>{#each MAIN as m (m.id)}<span>{m.name}</span>{/each}</div>
			{#each shown as p (p.page)}
				<BarRow frac={p[device].n / max} values={[num(p[device].n), ...MAIN.map((m) => show(m.id, p[device][m.id]?.p75))]} onclick={() => filter('page', p.page)}>
					{#snippet label()}
						<span class="ellipsis">{title(p.page) || p.page}</span>
						{#each MAIN as m (m.id)}
							{#if grade(m, p[device][m.id]?.p75) === 'poor'}<span class="pill danger">{m.name.toLowerCase()}</span>{/if}
						{/each}
					{/snippet}
				</BarRow>
			{/each}
			{#if pages.length > LIMIT}
				<button class="more" onclick={() => (all = !all)}>{all ? 'Свернуть' : pages.length >= 40 ? `Показать первые ${pages.length}` : `Показать все ${pages.length}`}</button>
			{/if}
			<p class="hint foot">Как оценивает Google: 75% загрузок быстрее этого значения. Хорошо — загрузка до 2,5 с, отклик до 200 мс, сдвиги до 0,1. Фильтры по странице, языку и устройству учитываются, остальные — нет.</p>
		{/if}
	</div>
</section>

<style>
	.metrics {
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
		gap: 10px;
		margin-bottom: 16px;
	}
	.metric {
		display: grid;
		gap: 4px;
		padding: 12px 14px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--card);
		min-width: 0;
		--c: var(--muted);
	}
	.metric.good {
		--c: var(--ok);
	}
	.metric.ni {
		--c: var(--warn);
	}
	.metric.poor {
		--c: var(--danger);
	}
	.m-name {
		font-size: 13px;
		font-weight: 600;
		color: var(--muted);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.m-name .faint {
		font-size: 11px;
		font-weight: 650;
	}
	.m-val {
		font-size: 22px;
		font-weight: 700;
		color: var(--c);
	}
	.minor .m-val {
		font-size: 18px;
	}
	.m-bar {
		display: flex;
		height: 6px;
		border-radius: 3px;
		overflow: hidden;
		background: var(--fill);
	}
	.m-bar .g {
		background: var(--ok);
	}
	.m-bar .n {
		background: var(--warn);
	}
	.m-bar .p {
		background: var(--danger);
	}
	.m-grade {
		font-size: 12px;
		color: var(--c);
		font-weight: 600;
	}
	.pill.danger {
		flex: none;
		font-size: 11px;
	}
	.foot {
		margin: 10px 0 0 !important;
		font-size: 12.5px !important;
	}
	.tabs .faint {
		font-size: 11.5px;
		margin-left: 3px;
	}
	@media (max-width: 1100px) {
		.metrics {
			grid-template-columns: repeat(3, minmax(0, 1fr));
		}
	}
	@media (max-width: 600px) {
		.metrics {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
</style>
