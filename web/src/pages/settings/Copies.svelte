<script>
	// The daily copies of the databases (for admins): the admin's own and each site server's. How
	// many are kept (none, one or two), and the ones there are.
	import { onMount } from 'svelte';
	import { api, serverApi } from '../../lib/api.js';
	import { app, loadSites, toast } from '../../lib/state.svelte.js';
	import { dateTime, plural } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	const WHAT = { admin: 'Настройки админки', search: 'Данные Google', sites: 'Статьи', visits: 'Посещаемость' };

	/** what each place answered, by its id (0: the admin) @type {Record<number, any>} */
	let got = $state({});
	let busy = $state(false);

	const places = $derived([{ id: 0, name: 'Админка', url: 'участники, серверы, данные Google' }, ...(app.servers ?? [])]);
	const ask = (id, o) => (id ? serverApi(id, 'backups', o) : api('/backups', o));

	async function load(id) {
		try {
			got[id] = await ask(id);
		} catch (e) {
			got[id] = { error: e.status === 404 ? 'Этот сервер сайтов старой версии и ещё не умеет настраивать копии. Обновите его.' : e.message };
		}
	}
	onMount(async () => {
		load(0);
		await loadSites();
		for (const s of app.servers ?? []) load(s.id);
	});

	/** the places that answered; the number they all keep, if it is one */
	const ready = $derived(places.filter((p) => got[p.id] && !got[p.id].error));
	const all = $derived(new Set(ready.map((p) => got[p.id].keep)).size === 1 ? got[ready[0].id].keep : -1);
	/** daily copies beyond `n` of each database, removed at once when `n` is chosen */
	const beyond = (v, n) => (n ? Object.keys(WHAT).reduce((sum, k) => sum + Math.max(0, v.copies.filter((c) => c.daily && c.name === k).length - n), 0) : 0);

	/** `list`: one place, or all of them */
	async function choose(list, n) {
		const change = list.filter((p) => got[p.id].keep !== n);
		if (!change.length) return;
		const extra = change.reduce((sum, p) => sum + beyond(got[p.id], n), 0);
		if (extra && !confirm(`Лишние старые копии (${extra}) будут удалены сразу и без возврата. Продолжить?`)) return;
		if (!n && !confirm('Новых ежедневных копий не будет: после сбоя восстановить свежие данные будет не из чего. Выключить?')) return;
		busy = true;
		const failed = [];
		// one after another: the first may ask for the passkey
		for (const p of change) {
			try {
				got[p.id] = await ask(p.id, { method: 'POST', body: { keep: n } });
			} catch (e) {
				failed.push(`${p.name}: ${e.message}`);
				if (e.status === 403) break;
			}
		}
		busy = false;
		if (failed.length) toast(failed.join('; '), 'error');
		else toast('Сохранено');
	}

	const size = (b) => {
		const [n, unit] = b >= 1e9 ? [b / 1e9, 'ГБ'] : b >= 1e6 ? [b / 1e6, 'МБ'] : [b / 1e3, 'КБ'];
		return `${n.toLocaleString('ru', { maximumFractionDigits: n < 10 ? 1 : 0 })} ${unit}`;
	};
	const total = (v) => v.copies.reduce((sum, c) => sum + c.bytes, 0);
	const label = (n) => (n ? `${n} ${plural(n, 'копия', 'копии', 'копий')}` : 'Не делать');
</script>

{#snippet pick(list, keep, max, where)}
	<div class="seg" role="group" aria-label="Сколько копий хранить: {where}">
		{#each Array.from({ length: max + 1 }, (_, i) => i) as n (n)}
			<button class:on={keep === n} aria-pressed={keep === n} disabled={busy} onclick={() => choose(list, n)}>{label(n)}</button>
		{/each}
	</div>
{/snippet}

<section class="panel">
	<div class="panel-head"><h2>Копии данных</h2></div>
	<div class="panel-body">
		<p class="muted small intro">Раз в день сохраняется полная копия базы. Когда копий больше, чем выбрано, самая старая удаляется.</p>
		{#if ready.length > 1}
			<div class="place">
				<div class="head">
					<Icon d={I.copy} size={18} />
					<div class="grow">
						<div class="strong">Везде сразу</div>
						<div class="faint small">все копии занимают {size(ready.reduce((sum, p) => sum + total(got[p.id]), 0))}</div>
					</div>
					{@render pick(ready, all, got[ready[0].id].max, 'везде')}
				</div>
			</div>
		{/if}
		{#each places as p (p.id)}
			{@const v = got[p.id]}
			<div class="place">
				<div class="head">
					<Icon d={p.id ? I.server : I.gear} size={18} />
					<div class="grow">
						<div class="strong ellipsis">{p.name}</div>
						<div class="faint small ellipsis">{p.url}</div>
					</div>
					{#if v && !v.error}
						{@render pick([p], v.keep, v.max, p.name)}
					{/if}
				</div>
				{#if !v}
					<div class="skeleton" style="height: 20px"></div>
				{:else if v.error}
					<div class="note warn small">{v.error}</div>
				{:else if v.copies.length}
					<details>
						<summary class="small muted">Последняя: {dateTime(new Date(v.copies[0].at * 1000).toISOString())} · занимают {size(total(v))}</summary>
						<ul>
							{#each v.copies as c, i (i)}
								<li><span>{WHAT[c.name] ?? c.name}{#if !c.daily}<span class="faint"> · перед обновлением</span>{/if}</span><span class="faint num">{dateTime(new Date(c.at * 1000).toISOString())}</span><span class="num">{size(c.bytes)}</span></li>
							{/each}
						</ul>
					</details>
				{:else}
					<div class="faint small">{v.keep ? 'Копий пока нет: первая появится в течение часа' : 'Копий нет'}</div>
				{/if}
			</div>
		{/each}
		<p class="faint small intro">Ещё до двух копий каждой базы делается перед обновлением, которое меняет её устройство: по ним можно вернуться на прежнюю версию. Все копии лежат на том же диске, поэтому важное иногда сохраняйте и в другом месте.</p>
	</div>
</section>

<style>
	.small {
		font-size: 12.5px;
	}
	.intro {
		margin: 0 0 12px;
	}
	p.faint.intro {
		margin: 12px 0 0;
	}
	.strong {
		font-weight: 600;
	}
	.place {
		display: grid;
		gap: 10px;
		padding: 14px 0;
		border-top: 1px solid var(--hairline);
	}
	.head {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.grow {
		flex: 1;
		min-width: 0;
	}
	summary {
		cursor: pointer;
	}
	ul {
		list-style: none;
		margin: 8px 0 0;
		padding: 0;
		font-size: 13px;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto 70px;
		gap: 14px;
		padding: 5px 0;
	}
	li .num:last-child {
		text-align: right;
	}
	@media (max-width: 600px) {
		.head {
			flex-wrap: wrap;
		}
		.grow {
			flex-basis: calc(100% - 28px);
		}
	}
</style>
