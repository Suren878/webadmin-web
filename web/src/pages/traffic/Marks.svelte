<script>
	// The marks under the chart: what happened in the period (articles published, translated,
	// edited, a new tool block; titles changed; people's notes) as a list, and a note of one's own.
	import { slide } from 'svelte/transition';
	import { api } from '../../lib/api.js';
	import { toast } from '../../lib/state.svelte.js';
	import { opening } from '../../lib/motion.js';
	import { num } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ marks: any[], site: any, onchange: () => void }} */
	let { marks, site, onchange } = $props();

	let open = $state(false);
	let adding = $state(false);
	const today = () => {
		const d = new Date();
		return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
	};
	let form = $state({ date: today(), text: '' });
	let busy = $state(false);

	const df = new Intl.DateTimeFormat('ru', { day: 'numeric', month: 'short' });
	const KIND = { publish: 'Публикация', translation: 'Перевод', edit: 'Правка', tool: 'Блок инструмента', slug: 'Адрес', seo: 'SEO', note: 'Заметка' };
	const list = $derived([...marks].reverse());
	const counts = $derived(marks.reduce((o, m) => ((o[m.kind] = (o[m.kind] ?? 0) + 1), o), /** @type {Record<string, number>} */ ({})));

	async function add(e) {
		e.preventDefault();
		busy = true;
		try {
			// a past day: its noon; today: now
			const at = form.date === today() ? Math.floor(Date.now() / 1000) : Math.floor(new Date(`${form.date}T12:00:00`).getTime() / 1000);
			await api(`/marks/${site.serverId}/${encodeURIComponent(site.id)}`, { method: 'POST', body: { at, text: form.text } });
			form = { date: today(), text: '' };
			adding = false;
			open = true;
			onchange();
		} catch (err) {
			toast(err.message, 'error');
		} finally {
			busy = false;
		}
	}
	async function remove(m) {
		try {
			await api(`/marks/note/${m.id}`, { method: 'DELETE' });
			onchange();
		} catch (e) {
			toast(e.message, 'error');
		}
	}
</script>

<div class="bar">
	<button class="toggle" onclick={() => (open = !open)} aria-expanded={open} disabled={!marks.length}>
		<Icon d={I.right} size={13} stroke={2.4} class={open ? 'turned' : ''} />
		Отметки
		{#if marks.length}
			<span class="num faint">{num(marks.length)}</span>
			{#each Object.entries(counts).slice(0, 4) as [k, n] (k)}<span class="kind" title="{KIND[k] ?? k}: {n}"><span class="dot {k}"></span>{n}</span>{/each}
		{:else}
			<span class="faint">за период нет</span>
		{/if}
	</button>
	<button class="btn ghost small" onclick={() => (adding = !adding)}><Icon d={I.plus} size={14} />Заметка</button>
</div>

{#if adding}
	<form class="add" onsubmit={add} transition:slide={opening()}>
		<input class="input date" type="date" max={today()} bind:value={form.date} required aria-label="Дата" />
		<input class="input grow" maxlength="200" placeholder="Что произошло: запустили рекламу, обновили главную…" bind:value={form.text} required />
		<button class="btn primary small" disabled={busy}>Добавить</button>
	</form>
{/if}

{#if open && marks.length}
	<div class="list" transition:slide={opening()}>
		{#each list as m, j (j)}
			<div class="item">
				<span class="when faint">{df.format(new Date(m.t * 1000))}</span>
				<span class="dot {m.kind}"></span>
				<span class="k faint">{KIND[m.kind] ?? m.kind}</span>
				<span class="text ellipsis" title={m.text}>{m.text}</span>
				{#if m.kind === 'note' && m.mine}
					<button class="x" onclick={() => remove(m)} aria-label="Убрать заметку" title="Убрать"><Icon d={I.x} size={13} /></button>
				{/if}
			</div>
		{/each}
	</div>
{/if}

<style>
	.bar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		padding: 4px 4px 2px 8px;
	}
	.toggle {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		border: 0;
		background: none;
		color: var(--muted);
		font: inherit;
		font-size: 13px;
		font-weight: 600;
		cursor: pointer;
		padding: 4px 0;
	}
	.toggle:disabled {
		cursor: default;
	}
	.toggle :global(svg) {
		transition: transform 0.2s var(--ease);
	}
	.toggle :global(.turned) {
		transform: rotate(90deg);
	}
	.kind {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		font-size: 12px;
		font-weight: 550;
		color: var(--faint);
	}
	.dot {
		--c: var(--accent);
		flex: none;
		width: 7px;
		height: 7px;
		border-radius: 50%;
		background: var(--c);
	}
	.dot.publish {
		--c: var(--ok);
	}
	.dot.seo {
		--c: var(--warn);
	}
	.dot.translation {
		--c: #60a5fa;
	}
	.dot.edit,
	.dot.tool,
	.dot.slug {
		--c: var(--muted);
	}
	.add {
		display: flex;
		gap: 8px;
		padding: 8px;
	}
	.date {
		width: 150px;
		flex: none;
	}
	.grow {
		flex: 1;
		min-width: 0;
	}
	.list {
		display: grid;
		gap: 2px;
		max-height: 260px;
		overflow-y: auto;
		padding: 4px 8px 8px;
	}
	.item {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 28px;
		font-size: 13px;
	}
	.when {
		width: 58px;
		flex: none;
		font-variant-numeric: tabular-nums;
	}
	.k {
		width: 120px;
		flex: none;
		font-size: 12px;
	}
	.text {
		flex: 1;
		min-width: 0;
	}
	.x {
		display: grid;
		place-items: center;
		width: 24px;
		height: 24px;
		border: 0;
		border-radius: 6px;
		background: none;
		color: var(--faint);
		cursor: pointer;
	}
	.x:hover {
		color: var(--danger);
		background: var(--hover);
	}
	@media (max-width: 600px) {
		.add {
			flex-wrap: wrap;
		}
		.date {
			width: 100%;
		}
		.k {
			display: none;
		}
	}
</style>
