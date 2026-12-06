<script>
	// The funnel of a site: of the visits, how many chose a file, ran the tool, saved the result —
	// in all and by entry page, language, source or device, with the step where each loses people
	// most. A row narrows the whole page to it.
	import { num, pct, DEVICE } from '../../lib/format.js';
	import BarRow from '../../components/BarRow.svelte';

	/** @type {{ funnel: any, title: (page: string) => string, lname: (code: string) => string, filter: (k: string, v: string) => void }} */
	let { funnel, title, lname, filter } = $props();

	const NAMES = { file: 'Выбрали файл', tool_run: 'Запустили', download: 'Скачали' };
	/** the table's narrow columns */
	const SHORT = { file: 'Файл', tool_run: 'Запуск', download: 'Скачали' };
	const SLICES = [
		{ id: 'page', label: 'Страницы входа', filter: 'page' },
		{ id: 'lang', label: 'Языки', filter: 'lang' },
		{ id: 'source', label: 'Источники', filter: 'source' },
		{ id: 'device', label: 'Устройства', filter: 'device' }
	];
	let slice = $state('page');
	let all = $state(false);
	const LIMIT = 12;

	/** the steps this site has: a step never seen (a site without files to choose) is left out */
	const steps = $derived(
		[{ i: 0, name: 'Пришли', short: 'Визиты' }, ...(funnel?.steps ?? []).map((s, k) => ({ i: k + 1, name: NAMES[s] ?? s, short: SHORT[s] ?? s, seen: funnel.seen?.[k] }))].filter((s) => s.i === 0 || s.seen)
	);
	const total = $derived(funnel?.total ?? [0, 0, 0, 0]);
	const rows = $derived(funnel?.[slice] ?? []);
	const shown = $derived(all ? rows : rows.slice(0, LIMIT));
	/** the share of visits that got to step `i`, for a row and for the site */
	const share = (n, i) => (n[0] ? n[i] / n[0] : 0);
	/** of those at the step before, how many got to this one */
	const pass = (n, k) => (n[steps[k - 1].i] ? n[steps[k].i] / n[steps[k - 1].i] : 0);
	/** the step where a row loses the most against the site as a whole (with enough visits to tell) */
	function weakest(n) {
		if (n[0] < 10) return -1;
		let worst = -1;
		let gap = 0.15;
		for (let k = 1; k < steps.length; k++) {
			const site = pass(total, k);
			if (!site) continue;
			const d = (site - pass(n, k)) / site;
			if (d > gap) {
				gap = d;
				worst = k;
			}
		}
		return worst;
	}
	function name(key) {
		if (slice === 'page') return title(key) || key || '—';
		if (slice === 'lang') return lname(key);
		if (slice === 'device') return DEVICE[key] ?? key;
		if (slice === 'source') return key === 'direct' ? 'Прямые заходы' : key;
		return key;
	}
	const max = $derived(Math.max(1, ...rows.map((r) => r.n[0])));
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Воронка</h2>
		<div class="tabs">
			{#each SLICES as s (s.id)}
				<button class:on={slice === s.id} onclick={() => ((slice = s.id), (all = false))}>{s.label}</button>
			{/each}
		</div>
	</div>
	<div class="panel-body">
		{#if !total[0]}
			<div class="empty">За этот период визитов нет</div>
		{:else}
			<div class="steps" style:--n={steps.length}>
				{#each steps as s, k (s.i)}
					<div class="step">
						<div class="s-head">
							<span class="s-name">{s.name}</span>
							{#if k}<span class="s-pass" title="Из дошедших до прошлого шага">{pct(pass(total, k))}</span>{/if}
						</div>
						<div class="s-num num">{num(total[s.i])}</div>
						<div class="s-bar"><span style:width="{share(total, s.i) * 100}%"></span></div>
						<div class="faint small">{k ? `${pct(share(total, s.i), 1)} визитов` : 'визитов'}</div>
					</div>
				{/each}
			</div>

			<div class="cols">
				<span>{SLICES.find((s) => s.id === slice)?.label}</span>
				{#each steps as s (s.i)}<span title={s.name}>{s.short}</span>{/each}
			</div>
			{#each shown as r (r.key)}
				{@const w = weakest(r.n)}
				<BarRow
					frac={r.n[0] / max}
					values={steps.map((s, k) => (k ? pct(share(r.n, s.i)) : num(r.n[0])))}
					onclick={r.key ? () => filter(SLICES.find((s) => s.id === slice).filter, r.key) : undefined}
					title={steps.map((s, k) => `${s.name}: ${num(r.n[s.i])}${k ? ` (${pct(pass(r.n, k))} от прошлого шага)` : ''}`).join('\n')}
				>
					{#snippet label()}
						<span class="ellipsis">{name(r.key)}</span>
						{#if slice === 'page' && title(r.key)}<span class="path ellipsis">{r.key}</span>{/if}
						{#if w > 0}<span class="pill danger" title="Здесь теряется заметно больше людей, чем в среднем по сайту">теряет на шаге «{steps[w].name.toLowerCase()}»</span>{/if}
					{/snippet}
				</BarRow>
			{/each}
			{#if rows.length > LIMIT}
				<button class="more" onclick={() => (all = !all)}>{all ? 'Свернуть' : `Показать все ${rows.length}`}</button>
			{/if}
			<p class="hint">Доля визитов, дошедших до шага. Красная метка — шаг, на котором эта строка теряет людей заметно сильнее, чем сайт в целом.</p>
		{/if}
	</div>
</section>

<style>
	.steps {
		display: grid;
		grid-template-columns: repeat(var(--n), minmax(0, 1fr));
		gap: 10px;
		margin-bottom: 16px;
	}
	.step {
		display: grid;
		gap: 4px;
		padding: 12px 14px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--card);
		min-width: 0;
	}
	.s-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 6px;
	}
	.s-name {
		font-size: 13px;
		color: var(--muted);
		font-weight: 600;
	}
	.s-pass {
		font-size: 12px;
		font-weight: 650;
		color: var(--accent-text);
	}
	.s-num {
		font-size: 22px;
		font-weight: 700;
	}
	.s-bar {
		height: 6px;
		border-radius: 3px;
		background: var(--fill);
		overflow: hidden;
	}
	.s-bar span {
		display: block;
		height: 100%;
		border-radius: 3px;
		background: linear-gradient(90deg, var(--accent), var(--accent-2));
		transition: width 0.5s var(--ease);
	}
	.small {
		font-size: 12px;
	}
	.pill.danger {
		flex: none;
		font-size: 11px;
	}
	@media (max-width: 760px) {
		.steps {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
</style>
