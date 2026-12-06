<script>
	// Where visits go from page to page: after the page they came on (or that they closed the site
	// there), and which page most often follows which — do the links in articles lead to the tool,
	// which tools are used one after another.
	import { num, pct } from '../../lib/format.js';
	import BarRow from '../../components/BarRow.svelte';

	/** @type {{ paths: any, title: (page: string) => string, filter: (k: string, v: string) => void }} */
	let { paths, title, filter } = $props();

	let tab = $state('entries');
	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	let all = $state(false);
	const LIMIT = 12;

	const entries = $derived(paths?.entries ?? []);
	const pairs = $derived(paths?.pairs ?? []);
	const list = $derived(tab === 'entries' ? entries : pairs);
	const shown = $derived(all ? list : list.slice(0, LIMIT));
	const maxVisits = $derived(Math.max(1, ...entries.map((e) => e.visits)));
	const maxPair = $derived(Math.max(1, ...pairs.map((p) => p.n)));
	const name = (page) => title(page) || page;
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Пути</h2>
		<div class="tabs">
			<button class:on={tab === 'entries'} onclick={() => ((tab = 'entries'), (all = false))}>После входа</button>
			<button class:on={tab === 'pairs'} onclick={() => ((tab = 'pairs'), (all = false))}>Частые переходы</button>
		</div>
	</div>
	<div class="panel-body">
		{#if tab === 'entries'}
			{#if entries.length}
				<div class="cols"><span>Страница входа → куда пошли дальше</span><span>Визиты</span><span>Дальше</span><span>Ушли</span></div>
				{#each shown as e (e.page)}
					<BarRow
						frac={e.visits / maxVisits}
						values={[num(e.visits), pct((e.visits - e.left) / Math.max(1, e.visits)), pct(e.left / Math.max(1, e.visits))]}
						open={!!open[e.page]}
						ontoggle={e.next.length ? () => (open[e.page] = !open[e.page]) : null}
						onclick={() => filter('page', e.page)}
						title="Ушли — закрыли сайт, не открыв другой страницы"
					>
						{#snippet label()}
							<span class="ellipsis">{name(e.page)}</span>
							{#if title(e.page)}<span class="path ellipsis">{e.page}</span>{/if}
						{/snippet}
						{#snippet children()}
							{#each e.next as n (n.page)}
								<BarRow sub frac={n.n / Math.max(1, e.visits)} values={[num(n.n), pct(n.n / Math.max(1, e.visits)), '']} onclick={() => filter('page', n.page)}>
									{#snippet label()}<span class="arrow">→</span><span class="ellipsis">{name(n.page)}</span>{/snippet}
								</BarRow>
							{/each}
						{/snippet}
					</BarRow>
				{/each}
			{:else}
				<div class="empty">Нет данных</div>
			{/if}
		{:else if pairs.length}
			<div class="cols"><span>Откуда → куда</span><span>Переходы</span></div>
			{#each shown as p (p.from + '→' + p.to)}
				<BarRow frac={p.n / maxPair} values={[num(p.n)]} onclick={() => filter('page', p.to)} title="{p.from} → {p.to}">
					{#snippet label()}
						<span class="ellipsis from">{name(p.from)}</span>
						<span class="arrow">→</span>
						<span class="ellipsis">{name(p.to)}</span>
					{/snippet}
				</BarRow>
			{/each}
		{:else}
			<div class="empty">Переходов между страницами не было</div>
		{/if}
		{#if list.length > LIMIT}
			<button class="more" onclick={() => (all = !all)}>{all ? 'Свернуть' : `Показать все ${list.length}`}</button>
		{/if}
	</div>
</section>

<style>
	.arrow {
		color: var(--accent-text);
		font-weight: 700;
		flex: none;
	}
	.from {
		max-width: 45%;
		color: var(--muted);
	}
</style>
