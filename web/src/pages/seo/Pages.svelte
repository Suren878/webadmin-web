<script>
	// Pages in Google: each page with its language versions, against the period before, next to
	// what the site's own counter saw come from search (visitors, target actions). Languages,
	// countries and devices below narrow the whole tab.
	import Chevron from '../../components/Chevron.svelte';
	import { slide } from 'svelte/transition';
	import { opening } from '../../lib/motion.js';
	import { num, country, flag, langName, DEVICE } from '../../lib/format.js';
	import { position, share } from '../../lib/seo.js';
	import { setQuery } from '../../lib/router.svelte.js';
	import { goalOf, actionName } from '../../lib/actions.js';
	import Delta from '../../components/Delta.svelte';
	import BarRow from '../../components/BarRow.svelte';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ site: any, data: any, visits: any }} */
	let { site, data, visits } = $props();

	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	let shown = $state(60);

	/** the counter's numbers of a route (and a language): visitors from search, target actions */
	const own = $derived.by(() => {
		const m = new Map();
		for (const p of visits?.pages ?? []) {
			m.set(p.page, { visitors: p.visitors, goals: p.goals ?? 0 });
			for (const l of p.langs ?? []) m.set(p.page + '|' + l.lang, { visitors: l.visitors, goals: l.goals ?? 0 });
		}
		return m;
	});
	const counted = $derived(!!visits);
	/** the column of the counter's numbers, in full */
	const countedTitle = $derived(visits ? `По счётчику сайта: посетители из поиска · целевые действия («${actionName(site, goalOf(site, visits), visits).toLowerCase()}»)` : '');
	const GSC_DEVICE = { desktop: DEVICE.desktop, mobile: DEVICE.phone, tablet: DEVICE.tablet };
	const detail = (path) => setQuery({ page: path }, { replace: false });
	const maxOf = (list, k) => Math.max(1, ...(list ?? []).map((x) => x[k] ?? 0));
</script>

<section class="panel">
	<div class="panel-head"><h2>Страницы в поиске</h2><span class="faint small">{num(data.pages?.length ?? 0)}</span></div>
	<div class="table">
		<div class="row head" class:counted>
			<span>Страница</span><span>Клики</span><span>Показы</span><span>CTR</span><span>Позиция</span>
			{#if counted}<span title={countedTitle}>Посетители · цель</span>{/if}
		</div>
		{#each (data.pages ?? []).slice(0, shown) as p (p.route)}
			{@const single = p.langs.length === 1}
			{@const o = own.get(p.route)}
			<div class="row" class:counted>
				<span class="main">
					{#if !single}
						<button class="toggle" onclick={() => (open[p.route] = !open[p.route])} aria-expanded={!!open[p.route]} aria-label="Языки">
							<Chevron open={!!open[p.route]} size={13} />
						</button>
					{:else}<span class="toggle-space"></span>{/if}
					<button class="name" onclick={() => (single ? detail(p.langs[0].path) : (open[p.route] = !open[p.route]))} title={p.route}>
						<span class="ellipsis">{p.title || p.route}</span>
						{#if p.title}<span class="faint path ellipsis">{p.route}</span>{/if}
						{#if !single}<span class="pill">{p.langs.length} яз.</span>{:else}<span class="lang">{p.langs[0].lang}</span>{/if}
					</button>
				</span>
				<span class="num" data-l="Клики">{num(p.clicks)} <Delta cur={p.clicks} prev={p.prev?.clicks} /></span>
				<span class="num" data-l="Показы">{num(p.impressions)}</span>
				<span class="num" data-l="CTR">{share(p.ctr)}</span>
				<span class="num" data-l="Позиция"><span class="pos">{position(p.position)}</span></span>
				{#if counted}<span class="num faint" data-l="Посетители · цель" title={countedTitle}>{o ? `${num(o.visitors)} · ${num(o.goals)}` : '—'}</span>{/if}
			</div>
			{#if open[p.route] && !single}
				<div class="langs-box" transition:slide={opening()}>
				{#each p.langs as l (l.path)}
					{@const ol = own.get(p.route + '|' + l.lang)}
					<button class="row sub" class:counted onclick={() => detail(l.path)}>
						<span class="main"><span class="toggle-space"></span><span class="lang">{l.lang}</span><span class="ellipsis">{langName(l.lang)}</span></span>
						<span class="num" data-l="Клики">{num(l.clicks)} <Delta cur={l.clicks} prev={l.prev?.clicks} /></span>
						<span class="num" data-l="Показы">{num(l.impressions)}</span>
						<span class="num" data-l="CTR">{share(l.ctr)}</span>
						<span class="num" data-l="Позиция"><span class="pos">{position(l.position)}</span></span>
						{#if counted}<span class="num faint" data-l="Посетители · цель" title={countedTitle}>{ol ? `${num(ol.visitors)} · ${num(ol.goals)}` : '—'}</span>{/if}
					</button>
				{/each}
				</div>
			{/if}
		{:else}
			<div class="empty">Страниц в поиске за этот период нет.</div>
		{/each}
	</div>
	{#if (data.pages?.length ?? 0) > shown}
		<button class="btn ghost small more" onclick={() => (shown += 100)}>Показать ещё {Math.min(100, data.pages.length - shown)}</button>
	{/if}
</section>

<div class="grid-3">
	<section class="panel">
		<div class="panel-head"><h2>Языки</h2><span class="faint small">клики</span></div>
		<div class="panel-body">
			{#each data.langs ?? [] as l (l.lang)}
				<BarRow frac={l.clicks / maxOf(data.langs, 'clicks')} values={[num(l.clicks)]} onclick={() => setQuery({ lang: l.lang }, { replace: false })}>
					{#snippet label()}<span class="lang">{l.lang || '—'}</span><span class="ellipsis">{langName(l.lang)}</span>{/snippet}
				</BarRow>
			{:else}<div class="empty">Нет данных</div>{/each}
		</div>
	</section>
	<section class="panel">
		<div class="panel-head"><h2>Страны</h2><span class="faint small">клики</span></div>
		<div class="panel-body">
			{#each (data.countries ?? []).slice(0, 15) as c (c.country)}
				<BarRow frac={c.clicks / maxOf(data.countries, 'clicks')} values={[num(c.clicks)]} onclick={() => c.country && setQuery({ country: c.country }, { replace: false })}>
					{#snippet label()}<span>{flag(c.country)}</span><span class="ellipsis">{c.country ? country(c.country) : 'Неизвестно'}</span>{/snippet}
				</BarRow>
			{:else}<div class="empty">Нет данных</div>{/each}
		</div>
	</section>
	<section class="panel">
		<div class="panel-head"><h2>Устройства</h2><span class="faint small">клики</span></div>
		<div class="panel-body">
			{#each data.devices ?? [] as d (d.device)}
				<BarRow frac={d.clicks / maxOf(data.devices, 'clicks')} values={[num(d.clicks)]} onclick={() => setQuery({ device: d.device }, { replace: false })}>
					{#snippet label()}<span class="ellipsis">{GSC_DEVICE[d.device] ?? d.device}</span><span class="faint small">поз. {position(d.position)}</span>{/snippet}
				</BarRow>
			{:else}<div class="empty">Нет данных</div>{/each}
		</div>
	</section>
</div>

<style>
	.small {
		font-size: 12px;
	}
	.table {
		padding: 0 8px 8px;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 96px 84px 64px 70px;
		gap: 10px;
		align-items: center;
		width: 100%;
		padding: 7px 8px;
		border: 0;
		border-radius: 8px;
		background: none;
		color: var(--text);
		font: inherit;
		font-size: 13.5px;
		text-align: left;
	}
	.row.counted {
		grid-template-columns: minmax(0, 1fr) 96px 84px 64px 70px 110px;
	}
	.row:not(.head):hover {
		background: var(--hover);
	}
	.row.head {
		font-size: 11.5px;
		font-weight: 550;
		color: var(--faint);
		padding-bottom: 4px;
	}
	.row > :not(:first-child) {
		text-align: right;
		white-space: nowrap;
	}
	.row.sub {
		cursor: pointer;
		font-size: 13px;
	}
	.main {
		display: flex;
		align-items: center;
		gap: 6px;
		min-width: 0;
	}
	.name {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
		padding: 0;
		border: 0;
		background: none;
		color: var(--text);
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.name:hover > .ellipsis:first-child {
		color: var(--accent);
	}
	.path {
		font-size: 12px;
	}
	.toggle,
	.toggle-space {
		flex: none;
		width: 22px;
		height: 22px;
	}
	.toggle {
		display: grid;
		place-items: center;
		border: 0;
		border-radius: 6px;
		background: none;
		color: var(--faint);
		cursor: pointer;
	}
	.toggle:hover {
		background: var(--fill);
		color: var(--text);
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
	.grid-3 {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 14px;
		margin-top: 14px;
		align-items: start;
	}
	@media (max-width: 1100px) {
		.grid-3 {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	@media (max-width: 700px) {
		.row.head {
			display: none;
		}
		.row,
		.row.counted {
			grid-template-columns: repeat(4, minmax(0, 1fr));
			gap: 4px 8px;
		}
		.row + .row {
			border-top: 1px solid var(--hairline);
			border-radius: 0;
		}
		.row > .main {
			grid-column: 1 / -1;
		}
		.row > :not(:first-child) {
			text-align: left;
		}
		.row > [data-l]::before {
			content: attr(data-l);
			display: block;
			font-size: 11px;
			color: var(--faint);
		}
		.row.counted > :last-child {
			grid-column: 1 / -1;
		}
	}
</style>
