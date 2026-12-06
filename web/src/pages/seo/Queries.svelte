<script>
	// What people searched for: clicks, impressions, CTR and position against the period before,
	// sortable; each search names the page Google showed (a click opens that page's report).
	import { num } from '../../lib/format.js';
	import { position, share } from '../../lib/seo.js';
	import { setQuery } from '../../lib/router.svelte.js';
	import Delta from '../../components/Delta.svelte';

	/** @type {{ data: any }} */
	let { data } = $props();

	const COLS = [
		{ id: 'clicks', label: 'Клики' },
		{ id: 'impressions', label: 'Показы' },
		{ id: 'ctr', label: 'CTR' },
		{ id: 'position', label: 'Позиция' }
	];
	let sort = $state('clicks');
	let desc = $state(true);
	let shown = $state(100);

	const rows = $derived.by(() => {
		const list = [...(data.queries ?? [])];
		const k = sort;
		// position: smaller is better, and «no position» last
		list.sort((a, b) => {
			const x = a[k] ?? 0;
			const y = b[k] ?? 0;
			return (desc ? y - x : x - y) || b.impressions - a.impressions;
		});
		return list;
	});

	function by(k) {
		if (sort === k) desc = !desc;
		else {
			sort = k;
			desc = k !== 'position';
		}
	}
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Запросы</h2>
		<span class="faint small">{num(data.queriesTotal ?? 0)}{data.queriesTotal > (data.queries?.length ?? 0) ? `, показаны первые ${num(data.queries.length)}` : ''}</span>
	</div>
	<div class="table-wrap">
		<div class="row head">
			<span>Запрос</span>
			{#each COLS as c (c.id)}
				<button class="sort" class:on={sort === c.id} onclick={() => by(c.id)}>{c.label}{sort === c.id ? (desc ? ' ↓' : ' ↑') : ''}</button>
			{/each}
		</div>
		{#each rows.slice(0, shown) as x (x.query)}
			<div class="row">
				<span class="main">
					<span class="q">{x.query}</span>
					{#if x.page}
						<button class="pg ellipsis" onclick={() => setQuery({ page: x.page }, { replace: false })} title="Отчёт страницы">
							{x.page}{x.pages > 1 ? ` и ещё ${x.pages - 1}` : ''}
						</button>
					{/if}
				</span>
				<span class="num" data-l="Клики">{num(x.clicks)} <Delta cur={x.clicks} prev={x.prev?.clicks} /></span>
				<span class="num" data-l="Показы">{num(x.impressions)}</span>
				<span class="num" data-l="CTR">{share(x.ctr)}</span>
				<span class="num" data-l="Позиция">
					<span class="pos">{position(x.position)}</span>
					{#if x.prev?.position && Math.abs(x.prev.position - x.position) >= 0.5}
						<span class="mv" class:up={x.position < x.prev.position} title="Было {position(x.prev.position)}">{x.position < x.prev.position ? '↑' : '↓'}{position(Math.abs(x.prev.position - x.position))}</span>
					{/if}
				</span>
			</div>
		{:else}
			<div class="empty">Запросов нет{data.range ? ' за этот период' : ''}.</div>
		{/each}
	</div>
	{#if rows.length > shown}
		<button class="btn ghost small more" onclick={() => (shown += 200)}>Показать ещё {Math.min(200, rows.length - shown)}</button>
	{/if}
	<p class="foot faint">Google не называет редкие запросы: их показы есть в итогах, но не в этом списке.</p>
</section>

<style>
	.small {
		font-size: 12.5px;
	}
	.table-wrap {
		padding: 0 8px 6px;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 96px 84px 64px 92px;
		gap: 10px;
		align-items: center;
		padding: 7px 8px;
		border-radius: 8px;
		font-size: 13.5px;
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
	.sort {
		border: 0;
		background: none;
		padding: 0;
		color: inherit;
		font: inherit;
		cursor: pointer;
		text-align: right;
	}
	.sort:hover,
	.sort.on {
		color: var(--text);
	}
	.main {
		display: grid;
		min-width: 0;
		gap: 1px;
	}
	.q {
		overflow-wrap: anywhere;
	}
	.pg {
		max-width: 100%;
		padding: 0;
		border: 0;
		background: none;
		color: var(--faint);
		font-size: 12px;
		text-align: left;
		cursor: pointer;
	}
	.pg:hover {
		color: var(--accent);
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
	.mv {
		margin-left: 4px;
		font-size: 11.5px;
		font-weight: 650;
		color: var(--danger);
	}
	.mv.up {
		color: var(--ok);
	}
	.more {
		margin: 0 0 6px 16px;
	}
	.foot {
		margin: 2px 16px 12px;
		font-size: 12px;
	}
	@media (max-width: 700px) {
		.row.head > span {
			display: none;
		}
		.row {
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
		.row:not(.head) > :not(:first-child) {
			text-align: left;
		}
		.row.head {
			grid-template-columns: repeat(4, minmax(0, 1fr));
			display: grid;
		}
		.row.head > .sort {
			text-align: left;
		}
	}
</style>
