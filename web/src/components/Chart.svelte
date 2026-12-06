<script>
	// One line over time with its area; the hovered point shows every number of that bucket.
	// `formats` writes a metric's numbers (shares, positions); `invert` puts small values on top
	// (a position: 1 is the best); a missing value (null) breaks the line. `marks` are what
	// happened (an article published, a title changed, a note): a dot under their bucket, and the
	// list in its tip.
	import { bucketLabel } from '../lib/period.js';
	import { num, compact } from '../lib/format.js';

	/**
	 * @type {{ series: any[], metric: string, step: string, labels: Record<string, string>, formats?: Record<string, (v: number) => string>,
	 *   invert?: boolean, minTop?: number, marks?: { t: number, kind: string, text: string }[] }}
	 */
	let { series, metric, step, labels, formats = {}, invert = false, minTop = 4, marks = [] } = $props();

	const KINDS = { publish: 'Опубликовано статей', translation: 'Новые переводы', edit: 'Правки текста', tool: 'Блок инструмента', slug: 'Смена адреса', seo: 'Правки title и описаний' };
	/** the marks of a point in a few lines: how many of each kind (their names are in the list
	 * under the chart), and people's own notes in full */
	function summary(list) {
		const out = [];
		for (const [kind, text] of Object.entries(KINDS)) {
			const n = list.filter((m) => m.kind === kind).length;
			if (n) out.push({ key: kind, kind, text, n });
		}
		const notes = list.filter((m) => m.kind === 'note');
		for (const [j, m] of notes.slice(0, 2).entries()) out.push({ key: `note${j}`, kind: 'note', text: m.text, n: 0 });
		if (notes.length > 2) out.push({ key: 'notes', kind: 'note', text: 'Ещё заметки', n: notes.length - 2 });
		return out;
	}

	/** the marks under each bucket (a mark belongs to the last bucket that began before it) */
	const marked = $derived.by(() => {
		/** @type {Map<number, { t: number, kind: string, text: string }[]>} */
		const at = new Map();
		if (!series.length) return at;
		for (const m of marks) {
			if (m.t < series[0].t) continue;
			let i = series.length - 1;
			while (i > 0 && series[i].t > m.t) i--;
			if (!at.has(i)) at.set(i, []);
			at.get(i)?.push(m);
		}
		return at;
	});
	const KIND_ORDER = ['note', 'publish', 'seo', 'translation', 'tool', 'slug', 'edit'];
	/** the colour of a bucket's dot: its most telling mark */
	const lead = (/** @type {{ kind: string }[]} */ list) => [...list].sort((a, b) => KIND_ORDER.indexOf(a.kind) - KIND_ORDER.indexOf(b.kind))[0].kind;

	let width = $state(600);
	const height = 220;
	const pad = { top: 12, right: 8, bottom: 26, left: 40 };
	let hover = $state(-1);

	const raw = $derived(series.map((p) => p[metric]));
	const values = $derived(raw.map((v) => v ?? 0));
	const fmt = (k, v) => (v == null ? '—' : formats[k] ? formats[k](v) : num(v));
	const nice = $derived.by(() => {
		const max = Math.max(Number.MIN_VALUE, ...values);
		const p = Math.pow(10, Math.floor(Math.log10(max)));
		const m = max / p;
		const top = (m <= 1 ? 1 : m <= 2 ? 2 : m <= 2.5 ? 2.5 : m <= 5 ? 5 : 10) * p;
		return Math.max(top, minTop);
	});
	const w = $derived(Math.max(100, width - pad.left - pad.right));
	const h = height - pad.top - pad.bottom;
	const x = (i) => pad.left + (series.length <= 1 ? w / 2 : (i / (series.length - 1)) * w);
	const y = (v) => (invert ? pad.top + (v / nice) * h : pad.top + h - (v / nice) * h);
	const line = $derived(
		raw
			.map((v, i) => (v == null ? '' : `${i && raw[i - 1] != null ? 'L' : 'M'}${x(i).toFixed(1)},${y(v).toFixed(1)}`))
			.join('')
	);
	const area = $derived(values.length && !invert && !raw.includes(null) ? `${line}L${x(values.length - 1).toFixed(1)},${pad.top + h}L${x(0).toFixed(1)},${pad.top + h}Z` : '');
	const ticks = $derived([0, 0.25, 0.5, 0.75, 1].map((f) => (formats[metric] ? nice * f : Math.round(nice * f))));
	const xLabels = $derived.by(() => {
		const n = series.length;
		if (!n) return [];
		const want = Math.max(2, Math.floor(w / 80));
		const every = Math.max(1, Math.ceil(n / want));
		return series.map((p, i) => ({ i, t: p.t })).filter(({ i }) => i % every === 0);
	});

	function move(e) {
		const r = e.currentTarget.getBoundingClientRect();
		const px = e.clientX - r.left - pad.left;
		hover = series.length <= 1 ? 0 : Math.max(0, Math.min(series.length - 1, Math.round((px / w) * (series.length - 1))));
	}
</script>

<div class="chart" bind:clientWidth={width}>
	<svg {width} {height} role="img" aria-label="График" onpointermove={move} onpointerleave={() => (hover = -1)}>
		<defs>
			<linearGradient id="fill" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0" stop-color="var(--accent)" stop-opacity="0.28" />
				<stop offset="1" stop-color="var(--accent)" stop-opacity="0" />
			</linearGradient>
		</defs>
		{#each ticks as t (t)}
			<line x1={pad.left} x2={pad.left + w} y1={y(t)} y2={y(t)} class="grid" />
			<text x={pad.left - 8} y={y(t) + 4} class="axis" text-anchor="end">{formats[metric] ? formats[metric](t) : compact(t)}</text>
		{/each}
		{#each xLabels as l (l.i)}
			<text x={x(l.i)} y={height - 6} class="axis" text-anchor="middle">{bucketLabel(l.t, step)}</text>
		{/each}
		{#key `${metric}|${step}|${series.length}|${series[0]?.t}`}
			<path d={area} fill="url(#fill)" class="area" />
			<path d={line} class="line" pathLength="1" />
		{/key}
		{#if series.length <= 31}
			{#each raw as v, i (i)}
				{#if v != null}<circle cx={x(i)} cy={y(v)} r="2.4" class="pt" />{/if}
			{/each}
		{/if}
		{#each [...marked] as [i, list] (i)}
			<line x1={x(i)} x2={x(i)} y1={pad.top} y2={pad.top + h} class="mark-line" />
			<circle cx={x(i)} cy={pad.top + h} r={list.length > 1 ? 5 : 4} class="mark {lead(list)}" />
		{/each}
		{#if hover >= 0 && series[hover]}
			<line x1={x(hover)} x2={x(hover)} y1={pad.top} y2={pad.top + h} class="cursor" />
			{#if raw[hover] != null}<circle cx={x(hover)} cy={y(values[hover])} r="4.5" class="hot" />{/if}
		{/if}
	</svg>
	{#if hover >= 0 && series[hover]}
		{@const p = series[hover]}
		{@const half = marked.get(hover)?.some((m) => m.kind === 'note') ? 145 : 100}
		<div class="tip" style:left="{Math.min(Math.max(x(hover), half), width - half)}px">
			<div class="when">{bucketLabel(p.t, step, true)}</div>
			{#each Object.entries(labels) as [k, label] (k)}
				<div class="row" class:on={k === metric}><span>{label}</span><b class="num">{fmt(k, p[k])}</b></div>
			{/each}
			{#if marked.get(hover)}
				<div class="marks">
					{#each summary(marked.get(hover) ?? []) as m (m.key)}
						<div class="m"><span class="dot {m.kind}"></span><span>{m.text}</span>{#if m.n}<b class="num">{m.n}</b>{/if}</div>
					{/each}
				</div>
			{/if}
		</div>
	{/if}
</div>

<style>
	.chart {
		position: relative;
		width: 100%;
		user-select: none;
	}
	svg {
		overflow: visible;
		touch-action: pan-y;
	}
	.grid {
		stroke: var(--hairline);
	}
	.axis {
		fill: var(--faint);
		font-size: 11px;
		font-variant-numeric: tabular-nums;
	}
	.line {
		fill: none;
		stroke: var(--accent);
		stroke-width: 2.2;
		stroke-linejoin: round;
		stroke-linecap: round;
		stroke-dasharray: 1;
		stroke-dashoffset: 0;
		filter: drop-shadow(0 4px 10px var(--accent-glow));
		animation: draw 1s cubic-bezier(0.2, 0.8, 0.2, 1);
	}
	.area {
		animation: rise 1s ease;
	}
	@keyframes draw {
		from {
			stroke-dashoffset: 1;
		}
	}
	@keyframes rise {
		from {
			opacity: 0;
		}
	}
	.pt {
		fill: var(--card);
		stroke: var(--accent);
		stroke-width: 1.5;
	}
	.hot {
		fill: var(--accent);
		stroke: var(--card);
		stroke-width: 2;
	}
	.cursor {
		stroke: var(--line);
		stroke-dasharray: 3 3;
	}
	.tip {
		position: absolute;
		top: 0;
		transform: translateX(-50%);
		min-width: 170px;
		padding: 8px 10px;
		border-radius: 10px;
		background: var(--card-2);
		border: 1px solid var(--line);
		box-shadow: var(--shadow);
		font-size: 12.5px;
		pointer-events: none;
		z-index: 5;
		transition: left 0.09s linear;
	}
	.when {
		font-weight: 650;
		margin-bottom: 4px;
	}
	.row {
		display: flex;
		justify-content: space-between;
		gap: 12px;
		color: var(--muted);
	}
	.row.on {
		color: var(--text);
	}
	/* marks: a thin line up the chart and a dot on its floor, coloured by what happened */
	.mark-line {
		stroke: var(--line);
		stroke-dasharray: 2 4;
		opacity: 0.7;
	}
	.mark,
	.dot {
		--c: var(--accent);
	}
	.mark {
		fill: var(--c);
		stroke: var(--card);
		stroke-width: 2;
	}
	.publish {
		--c: var(--ok);
	}
	.seo {
		--c: var(--warn);
	}
	.translation {
		--c: #60a5fa;
	}
	.note {
		--c: var(--accent);
	}
	.edit,
	.tool,
	.slug {
		--c: var(--muted);
	}
	.marks {
		display: grid;
		gap: 3px;
		margin-top: 6px;
		padding-top: 6px;
		border-top: 1px solid var(--hairline);
		max-width: 280px;
	}
	.m {
		display: flex;
		gap: 6px;
		align-items: baseline;
		line-height: 1.3;
	}
	.m b {
		margin-left: auto;
		padding-left: 10px;
	}
	.dot {
		flex: none;
		width: 7px;
		height: 7px;
		border-radius: 50%;
		background: var(--c);
		transform: translateY(-1px);
	}
</style>
