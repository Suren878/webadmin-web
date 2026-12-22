<script>
	// The funnel of a site, read for the person and not only counted: first what it says (how many
	// visits reach the goal and how that changed, where most people leave), then what to fix (the
	// entry pages, languages, sources and devices that reach the goal notably less often than the
	// rest, with the goals that costs) and what works, then the steps and the table by slice.
	// The site's own steps, named as it names them (`lib/actions.js`); the reading in
	// `lib/funnel.js`. A row narrows the whole page to it.
	import { num, pct, DEVICE } from '../../lib/format.js';
	import { funnelSteps } from '../../lib/actions.js';
	import { summary, standouts, advice, pass, z, SURE, MIN_VISITS } from '../../lib/funnel.js';

	/** @type {{ site: any, report: any, title: (page: string) => string, lname: (code: string) => string, filter: (k: string, v: string) => void, compare?: string }} */
	let { site, report, title, lname, filter, compare = 'прошлый период' } = $props();
	const funnel = $derived(report?.funnel);
	const SLICES = [
		{ id: 'page', label: 'Страницы входа', one: 'Страница входа' },
		{ id: 'lang', label: 'Языки', one: 'Язык' },
		{ id: 'source', label: 'Источники', one: 'Источник' },
		{ id: 'device', label: 'Устройства', one: 'Устройство' }
	];
	/** what a row of each slice is, over the table */
	const SLICES_SAY = {
		page: 'По странице, с которой человек начал визит',
		lang: 'По языку страницы',
		source: 'По месту, откуда пришли',
		device: 'По устройству'
	};
	let slice = $state('page');
	let all = $state(false);
	let moreFixes = $state(false);
	const LIMIT = 12;

	/** the steps this site has, named as it names them: a step never seen (a site without files to choose) is left out */
	const steps = $derived([{ i: 0, id: '', name: 'Пришли' }, ...funnelSteps(site, report)]);
	const total = $derived(funnel?.total ?? [0]);
	/** the period before, when the site server gives it in the same shape */
	const prev = $derived(Array.isArray(report?.previous?.funnel) && report.previous.funnel.length === total.length ? report.previous.funnel : null);
	const sum = $derived(steps.length > 1 ? summary(total, prev, steps) : null);
	const found = $derived(steps.length > 1 ? standouts(SLICES.map((s) => ({ kind: s.id, rows: funnel?.[s.id] })), total, steps) : { worse: [], better: [] });
	const goalName = $derived(steps[steps.length - 1].name);

	const rows = $derived(funnel?.[slice] ?? []);
	const shown = $derived(all ? rows : rows.slice(0, LIMIT));
	/** the goal's place in a row's counts, and the share of the site's visits that reach it */
	const goalAt = $derived(steps[steps.length - 1].i);
	const usual = $derived(share(total, goalAt));
	/** the rows of this slice that stand out, by key */
	const marked = $derived(new Map([...found.worse, ...found.better].filter((o) => o.kind === slice).map((o) => [o.key, o])));

	/** the share of visits that got to step `i` */
	const share = (n, i) => (n[0] ? (n[i] || 0) / n[0] : 0);
	/** a share in percent with a decimal when it is small */
	const p = (x) => pct(x, x < 0.1 ? 1 : 0);

	function name(kind, key) {
		if (kind === 'page') return title(key) || key || '—';
		if (kind === 'lang') return lname(key);
		if (kind === 'device') return DEVICE[key] ?? key;
		if (kind === 'source') return key === 'direct' ? 'Прямые заходы' : key;
		return key;
	}
	const kindOf = (id) => SLICES.find((s) => s.id === id);
	/** the step's share against the period before, when the difference is sure */
	function was(k) {
		if (!prev || !k) return null;
		const i = steps[k].i;
		const d = z(total[i] || 0, total[0], prev[i] || 0, prev[0]);
		return { share: share(prev, i), sure: Math.abs(d) >= SURE, up: d > 0 };
	}
	/**
	 * Steps the site does not always report: of the visits that went past a step, how many sent
	 * its event themselves (`funnel.raw`, from newer site servers). A later step counts the earlier
	 * ones as done, so a step whose event is sometimes missing (a file dropped rather than chosen)
	 * would never look broken otherwise.
	 */
	const gaps = $derived(
		Array.isArray(funnel?.raw)
			? steps
					.slice(1)
					.map((s) => ({ s, got: funnel.raw[s.i - 1] ?? 0, all: total[s.i] || 0 }))
					.filter((g) => g.all >= MIN_VISITS && g.got < g.all * 0.8)
			: []
	);
	/** the period before, as a sentence takes it: «вчера», «за прошлые 30 дней» */
	const when = $derived(compare.startsWith('прошл') ? 'за ' + compare : compare);
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Воронка</h2>
		{#if steps.length > 1}<span class="faint small">цель — «{goalName}»</span>{/if}
	</div>
	<div class="panel-body">
		{#if !total[0]}
			<div class="empty">За этот период визитов нет</div>
		{:else if !sum}
			<div class="empty">Сайт пока не присылал действий воронки: посчитаны только визиты</div>
		{:else}
			<!-- what it says -->
			<div class="verdict">
				<p class="lead-line">
					<b class="big num">{pct(sum.conv, 1)}</b>
					<span>визитов доходят до «{goalName}» — {num(sum.goals)} из {num(sum.came)}</span>
				</p>
				<ul class="facts">
					{#if sum.before}
						{@const diff = sum.conv - sum.before.conv}
						<li>
							{#if Math.abs(sum.before.z) >= SURE}
								<span class={diff > 0 ? 'good' : 'bad'}>{diff > 0 ? 'Лучше' : 'Хуже'}, чем {when}:</span>
								было {pct(sum.before.conv, 1)}, стало {pct(sum.conv, 1)}.
							{:else}
								Примерно как {when} ({pct(sum.before.conv, 1)}): разница в пределах случайных колебаний.
							{/if}
						</li>
					{/if}
					{#if sum.leak}
						<li>
							{#if sum.leak.k === 1}
								Больше всего людей уходит сразу: {p(sum.leak.share)} визитов кончаются, не дойдя до «{steps[1].name.toLowerCase()}».
							{:else}
								Больше всего людей теряется перед шагом «{steps[sum.leak.k].name.toLowerCase()}»: уходят {num(sum.leak.lost)} из {num(sum.leak.from)} ({p(sum.leak.share)}).
							{/if}
						</li>
					{/if}
					{#if sum.hard}
						<li>Из начавших труднее всего даётся шаг «{steps[sum.hard.k].name.toLowerCase()}»: его проходят {p(sum.hard.pass)}.</li>
					{/if}
					{#each sum.changed.slice(0, 2) as c (c.k)}
						<li>
							<span class={c.z > 0 ? 'good' : 'bad'}>Шаг «{steps[c.k].name.toLowerCase()}» стал проходить {c.z > 0 ? 'лучше' : 'хуже'}:</span>
							{p(c.now)} против {p(c.was)} {when}.
						</li>
					{/each}
					{#each gaps as g (g.s.i)}
						<li>
							<span class="warn">Шаг «{g.s.name.toLowerCase()}» сайт прислал только у {num(g.got)} из {num(g.all)} визитов, прошедших его:</span>
							у остальных сразу пришли следующие шаги. Похоже, событие отправляется не всегда (например, когда файл перетащили, а не выбрали) — проверьте его на сайте.
						</li>
					{/each}
					{#if sum.came < 100}
						<li class="faint">Визитов пока мало: отличия ниже названы, только когда они надёжны.</li>
					{/if}
				</ul>
			</div>

			<!-- the steps -->
			<div class="steps" style:--n={steps.length}>
				{#each steps as s, k (s.i)}
					{@const w = was(k)}
					<div class="step">
						<div class="s-head">
							<span class="s-name">{s.name}</span>
							{#if k}<span class="s-pass" title="Из дошедших до прошлого шага">{p(pass(total, steps, k))}</span>{/if}
						</div>
						<div class="s-num num">{num(total[s.i])}</div>
						<div class="s-bar"><span style:width="{share(total, s.i) * 100}%"></span></div>
						<div class="faint small">
							{#if k}
								{p(share(total, s.i))} визитов
								{#if w}· <span class:good={w.sure && w.up} class:bad={w.sure && !w.up} title="{when}: {p(w.share)} визитов{w.sure ? '' : ' (разница может быть случайной)'}">было {p(w.share)}</span>{/if}
							{:else}
								визитов
							{/if}
						</div>
						{#if k}
							<div class="s-lost small" title="Дошли до прошлого шага, но не до этого">−{num((total[steps[k - 1].i] || 0) - (total[s.i] || 0))} ушли</div>
						{/if}
					</div>
				{/each}
			</div>

			<!-- what to fix, what works -->
			<div class="found">
				<div class="col">
					<h3>Что исправить</h3>
					{#each moreFixes ? found.worse : found.worse.slice(0, 4) as o (o.kind + o.key)}
						{@const tip = advice(o, steps)}
						<button class="item" onclick={() => filter(o.kind, o.key)} title="Показать всю статистику только по этой строке">
							<span class="i-head">
								<span class="i-kind">{kindOf(o.kind).one}</span>
								<span class="i-name ellipsis">{name(o.kind, o.key)}</span>
								<span class="pill danger" title="Настолько больше было бы «{goalName.toLowerCase()}», если бы здесь доходили до цели так же часто, как на остальном сайте">упущено ≈{num(o.effect)}</span>
							</span>
							<span class="i-text">
								{num(o.visits)} визитов, до цели доходят {pct(o.rate, 1)} против {pct(o.restRate, 1)} у остального сайта{#if o.step > 0}; отстаёт на шаге «{steps[o.step].name.toLowerCase()}» ({p(o.stepPass)} против {p(o.restPass)}){/if}.
							</span>
							{#if tip}<span class="i-tip">{tip}</span>{/if}
						</button>
					{:else}
						<p class="none">Ни одна страница, язык, источник или устройство не отстают заметно от остального сайта{sum.came < MIN_VISITS * 10 ? ' — или данных пока мало, чтобы сказать уверенно' : ''}.</p>
					{/each}
					{#if found.worse.length > 4}
						<button class="more" onclick={() => (moreFixes = !moreFixes)}>{moreFixes ? 'Свернуть' : `Ещё ${found.worse.length - 4}`}</button>
					{/if}
				</div>
				<div class="col">
					<h3>Что работает</h3>
					{#each found.better.slice(0, 4) as o (o.kind + o.key)}
						{@const tip = advice(o, steps)}
						<button class="item" onclick={() => filter(o.kind, o.key)} title="Показать всю статистику только по этой строке">
							<span class="i-head">
								<span class="i-kind">{kindOf(o.kind).one}</span>
								<span class="i-name ellipsis">{name(o.kind, o.key)}</span>
								<span class="pill ok" title="Настолько больше «{goalName.toLowerCase()}», чем было бы при доле остального сайта">+{num(-o.effect)}</span>
							</span>
							<span class="i-text">{num(o.visits)} визитов, до цели доходят {pct(o.rate, 1)} против {pct(o.restRate, 1)} у остального сайта.</span>
							{#if tip}<span class="i-tip">{tip}</span>{/if}
						</button>
					{:else}
						<p class="none">Заметно лучших, чем остальной сайт, пока нет.</p>
					{/each}
				</div>
			</div>

			<!-- in detail -->
			<div class="detail-head">
				<div>
					<h3>Кто доходит до цели</h3>
					<p class="faint small sub">{SLICES_SAY[slice]}: сколько визитов дошло до «{goalName}»</p>
				</div>
				<div class="tabs">
					{#each SLICES as s (s.id)}
						<button class:on={slice === s.id} onclick={() => ((slice = s.id), (all = false))}>{s.label}</button>
					{/each}
				</div>
			</div>
			<!-- not the rows of the other tables (a bar of how many people): here a bar is the share that reached the goal -->
			<div class="rates">
				{#each shown as r (r.key)}
					{@const o = marked.get(r.key)}
					{@const few = r.n[0] < MIN_VISITS}
					<button
						class="rate"
						class:few
						disabled={!r.key}
						onclick={() => filter(slice, r.key)}
						title={steps.map((s, k) => `${s.name}: ${num(r.n[s.i] || 0)}${k ? ` (${p(share(r.n, s.i))} визитов)` : ''}`).join('\n')}
					>
						<span class="r-name">
							<span class="ellipsis">{name(slice, r.key)}</span>
							{#if slice === 'page' && title(r.key)}<span class="path ellipsis">{r.key}</span>{/if}
							{#if o && o.z < 0}
								<span class="pill danger" title="Доходят до цели заметно реже остального сайта">хуже{#if o.step > 0}<span class="r-step">: «{steps[o.step].name.toLowerCase()}»</span>{/if}</span>
							{:else if o}
								<span class="pill ok" title="Доходят до цели заметно чаще остального сайта">лучше</span>
							{/if}
						</span>
						<span class="r-track" class:worse={o && o.z < 0} class:better={o && o.z > 0}>
							<span class="r-fill" style:width="{share(r.n, goalAt) * 100}%"></span>
							<span class="r-usual" style:left="{usual * 100}%"></span>
						</span>
						<b class="r-pct num">{pct(share(r.n, goalAt))}</b>
						<span class="r-of num">{num(r.n[goalAt] || 0)} из {num(r.n[0])}</span>
					</button>
				{/each}
			</div>
			{#if rows.length > LIMIT}
				<button class="more" onclick={() => (all = !all)}>{all ? 'Свернуть' : `Показать все ${rows.length}`}</button>
			{/if}
			<p class="hint">
				Черта на полосе — среднее по сайту ({pct(usual)}). Бледные строки — меньше {MIN_VISITS} визитов: по ним судить рано. Остальные шаги видны при наведении, а нажатие показывает всю статистику только по этой строке.
			</p>
		{/if}
	</div>
</section>

<style>
	.small {
		font-size: 12px;
	}
	.verdict {
		margin: 4px 0 16px;
	}
	.lead-line {
		display: flex;
		align-items: baseline;
		flex-wrap: wrap;
		gap: 4px 10px;
		margin: 0 0 8px;
		font-size: 14px;
	}
	.big {
		font-size: 26px;
		font-weight: 750;
	}
	.facts {
		margin: 0;
		padding-left: 18px;
		display: grid;
		gap: 4px;
		font-size: 13.5px;
		line-height: 1.45;
	}
	.good {
		color: var(--ok);
		font-weight: 650;
	}
	.bad {
		color: var(--danger);
		font-weight: 650;
	}
	.warn {
		color: var(--warn);
		font-weight: 650;
	}
	.steps {
		display: grid;
		grid-template-columns: repeat(var(--n), minmax(0, 1fr));
		gap: 10px;
		margin-bottom: 18px;
	}
	.step {
		display: grid;
		gap: 4px;
		align-content: start;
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
	.s-lost {
		color: var(--danger);
		font-weight: 600;
	}
	.found {
		display: grid;
		grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
		gap: 14px;
		margin-bottom: 18px;
	}
	h3 {
		margin: 0 0 8px;
		font-size: 13px;
		font-weight: 650;
		color: var(--muted);
	}
	.col {
		display: grid;
		gap: 8px;
		align-content: start;
	}
	.item {
		display: grid;
		gap: 4px;
		width: 100%;
		text-align: left;
		padding: 10px 12px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--card);
		color: inherit;
		font: inherit;
		cursor: pointer;
	}
	.item:hover {
		border-color: var(--accent);
	}
	.i-head {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
	}
	.i-kind {
		flex: none;
		font-size: 11.5px;
		color: var(--faint);
	}
	.i-name {
		flex: 1;
		min-width: 0;
		font-weight: 650;
	}
	.i-head .pill {
		flex: none;
	}
	.i-text {
		font-size: 13px;
		line-height: 1.4;
	}
	.i-tip {
		font-size: 12.5px;
		color: var(--muted);
	}
	.none {
		margin: 0;
		font-size: 13px;
		color: var(--faint);
	}
	.detail-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		flex-wrap: wrap;
		gap: 8px;
		margin-bottom: 4px;
	}
	.detail-head h3 {
		margin: 0;
	}
	.sub {
		margin: 2px 0 0;
	}
	.rates {
		display: grid;
		margin-top: 6px;
	}
	.rate {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(80px, 200px) 48px 96px;
		align-items: center;
		gap: 12px;
		min-height: 38px;
		padding: 0 8px;
		border: 0;
		border-bottom: 1px solid var(--hairline);
		background: none;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.rate:last-child {
		border-bottom: 0;
	}
	.rate:disabled {
		cursor: default;
	}
	.rate:not(:disabled):hover {
		background: var(--hover);
	}
	.rate.few > :not(.r-name),
	.rate.few .r-name > :first-child {
		opacity: 0.5;
	}
	.r-name {
		display: flex;
		align-items: center;
		gap: 8px;
		min-width: 0;
	}
	.r-track {
		position: relative;
		height: 8px;
		border-radius: 4px;
		background: var(--fill);
	}
	.r-fill {
		display: block;
		height: 100%;
		border-radius: 4px;
		background: var(--accent);
	}
	.worse .r-fill {
		background: var(--danger);
	}
	.better .r-fill {
		background: var(--ok);
	}
	.r-usual {
		position: absolute;
		top: -3px;
		bottom: -3px;
		width: 2px;
		margin-left: -1px;
		border-radius: 1px;
		background: var(--muted);
	}
	.r-pct {
		text-align: right;
	}
	.r-of {
		text-align: right;
		white-space: nowrap;
		font-size: 12.5px;
		color: var(--muted);
	}
	.pill {
		flex: none;
		font-size: 11px;
	}
	@media (max-width: 760px) {
		.steps {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.found {
			grid-template-columns: minmax(0, 1fr);
		}
		.rate {
			grid-template-columns: minmax(0, 1fr) 44px 84px;
			gap: 4px 8px;
			padding: 8px 4px;
		}
		/* the name before all: the address and the step are in the row's hint and above */
		.r-name .path,
		.r-step {
			display: none;
		}
		.r-track {
			grid-row: 2;
			grid-column: 1 / -1;
		}
	}
</style>
