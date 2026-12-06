<script>
	// What changed on the pages (titles, descriptions, H1, as the daily check saw them) and what
	// followed in search: two weeks before against two weeks after.
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { num } from '../../lib/format.js';
	import { position, share, shortDate, perDay, FIELD, VERDICT } from '../../lib/seo.js';
	import { setQuery } from '../../lib/router.svelte.js';

	/** @type {{ site: any }} */
	let { site } = $props();

	let data = $state(/** @type {any} */ (null));
	let error = $state('');
	let shown = $state(40);

	onMount(async () => {
		try {
			data = await api(`/gsc/${site.serverId}/${encodeURIComponent(site.id)}/changes`);
		} catch (e) {
			error = e.message;
		}
	});

	const detail = (path) => setQuery({ page: path, tab: null }, { replace: false });
	/** green or red only for a change of 5% and more */
	const diff = (a, b, better) => (a == null || b == null || Math.abs(b - a) <= Math.abs(a) * 0.05 ? '' : (b > a) === better ? 'up' : 'down');
</script>

{#if error}
	<div class="error-box">{error}</div>
{:else if !data}
	<div class="panel skeleton" style="height: 200px"></div>
{:else if data.connected === false || !data.items?.length}
	<div class="panel intro">
		<h2>Правки и их эффект</h2>
		<p class="muted">
			Админка каждый день проверяет сайт и замечает, когда на странице меняются заголовок (title), описание или H1. Через неделю после правки здесь будет видно, что она дала: клики,
			показы, CTR и позиция за две недели до и после. Правок пока не было.
		</p>
	</div>
{:else}
	<section class="panel">
		<div class="panel-head"><h2>Правки и их эффект</h2><span class="faint small">две недели до и после</span></div>
		<div class="list">
			{#each data.items.slice(0, shown) as x (x.path + x.date + x.field)}
				{@const v = VERDICT[x.verdict]}
				{@const b = x.metrics?.before}
				{@const a = x.metrics?.after}
				<div class="change">
					<div class="c-head">
						<span class="date faint">{shortDate(x.date)}</span>
						<button class="where" onclick={() => detail(x.path)}>
							<span class="lang">{x.lang}</span>
							<span class="ellipsis">{x.title || x.route}</span>
							<span class="faint path ellipsis">{x.path}</span>
						</button>
						{#if v}<span class="verdict {v[1]}">{v[0]}</span>{/if}
					</div>
					<div class="field faint">{FIELD[x.field] ?? x.field}</div>
					<div class="texts">
						<span class="was">{x.before}</span>
						<span class="now">{x.after}</span>
					</div>
					{#if b && a}
						<div class="metrics">
							<span><span class="faint">Клики в день</span> {perDay(b.clicks)} → <b class={diff(b.clicks, a.clicks, true)}>{perDay(a.clicks)}</b></span>
							<span><span class="faint">Показы в день</span> {perDay(b.impressions)} → <b class={diff(b.impressions, a.impressions, true)}>{perDay(a.impressions)}</b></span>
							<span><span class="faint">CTR</span> {share(b.ctr)} → <b class={diff(b.ctr, a.ctr, true)}>{share(a.ctr)}</b></span>
							<span><span class="faint">Позиция</span> {position(b.position)} → <b class={diff(b.position, a.position, false)}>{position(a.position)}</b></span>
							{#if x.verdict === 'early'}<span class="faint">после правки {num(a.days)} дн. — нужна неделя</span>{/if}
						</div>
					{/if}
				</div>
			{/each}
		</div>
		{#if data.items.length > shown}<button class="btn ghost small more" onclick={() => (shown += 60)}>Показать ещё</button>{/if}
	</section>
{/if}

<style>
	.small {
		font-size: 12.5px;
	}
	.intro {
		padding: 28px 24px;
		display: grid;
		gap: 8px;
	}
	.intro h2 {
		margin: 0;
	}
	.intro p {
		margin: 0;
		max-width: 720px;
		line-height: 1.55;
	}
	.list {
		padding: 0 8px 8px;
	}
	.change {
		display: grid;
		gap: 6px;
		padding: 12px 8px;
	}
	.change + .change {
		border-top: 1px solid var(--hairline);
	}
	.c-head {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
	}
	.date {
		flex: none;
		width: 56px;
		font-size: 12.5px;
	}
	.where {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		min-width: 0;
		flex: 1;
		padding: 0;
		border: 0;
		background: none;
		color: var(--text);
		font-size: 13.5px;
		font-weight: 600;
		text-align: left;
		cursor: pointer;
	}
	.where:hover .ellipsis:not(.path) {
		color: var(--accent);
	}
	.path {
		font-weight: 400;
		font-size: 12px;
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
	.verdict {
		flex: none;
		height: 22px;
		padding: 0 8px;
		border-radius: 6px;
		background: var(--fill);
		color: var(--muted);
		font-size: 12px;
		font-weight: 600;
		line-height: 22px;
	}
	.verdict.ok {
		background: color-mix(in srgb, var(--ok) 15%, transparent);
		color: var(--ok);
	}
	.verdict.danger {
		background: color-mix(in srgb, var(--danger) 14%, transparent);
		color: var(--danger);
	}
	.field {
		margin-left: 66px;
		font-size: 12px;
	}
	.texts {
		display: grid;
		gap: 2px;
		margin-left: 66px;
		font-size: 13.5px;
	}
	.was {
		color: var(--faint);
		text-decoration: line-through;
		overflow-wrap: anywhere;
	}
	.now {
		overflow-wrap: anywhere;
	}
	.metrics {
		display: flex;
		flex-wrap: wrap;
		gap: 6px 18px;
		margin-left: 66px;
		font-size: 12.5px;
		font-variant-numeric: tabular-nums;
	}
	b.up {
		color: var(--ok);
	}
	b.down {
		color: var(--danger);
	}
	.more {
		margin: 0 0 12px 16px;
	}
	@media (max-width: 700px) {
		.c-head {
			flex-wrap: wrap;
		}
		.field,
		.texts,
		.metrics {
			margin-left: 0;
		}
	}
</style>
