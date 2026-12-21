<script>
	// Whether people come back: the visitors whose first visit was in the period, grouped by its
	// day, week or month and followed until now (who came back, who did the target action, who did
	// it again), and the period's visitors by how many visits and target actions they made. Only
	// visitors whose browser keeps their random number count (see the site server's README).
	import { serverApi } from '../lib/api.js';
	import { route, setQuery, query } from '../lib/router.svelte.js';
	import { timeZone } from '../lib/period.js';
	import { withGoal, goalOf, actionName } from '../lib/actions.js';
	import { num, pct, plural, CHANNEL } from '../lib/format.js';

	/** @type {{ site: any }} */
	let { site } = $props();

	const PERIODS = [
		{ id: '30d', label: '30 дней', days: 30, by: 'day' },
		{ id: '90d', label: '3 месяца', days: 90, by: 'week' },
		{ id: '12m', label: 'Год', days: 365, by: 'month' }
	];
	const UNITS = [
		{ id: 'day', label: 'По дням', one: 'День', max: 31, this: 'в этот день', many: 'дней', now: 'день, который ещё идёт', first: 'в первый день' },
		{ id: 'week', label: 'По неделям', one: 'Неделя', max: 12, this: 'в эту неделю', many: 'недель', now: 'неделя, которая ещё идёт', first: 'в первую неделю' },
		{ id: 'month', label: 'По месяцам', one: 'Месяц', max: 12, this: 'в этот месяц', many: 'месяцев', now: 'месяц, который ещё идёт', first: 'в первый месяц' }
	];
	const MODES = [
		{ id: 'active', label: 'Возвращаются', tip: 'Доля людей когорты, которые заходили на сайт в этот день, неделю или месяц' },
		{ id: 'goal', label: 'Делают цель', tip: 'Доля людей когорты, которые сделали целевое действие в этот день, неделю или месяц' },
		{ id: 'again', label: 'Повторяют цель', tip: 'Из тех, кто сделал целевое действие в первый день, неделю или месяц, — доля сделавших его снова' }
	];

	const q = $derived((void route.search, query()));
	const period = $derived(PERIODS.find((p) => p.id === q.get('period')) ?? PERIODS[1]);
	const by = $derived(UNITS.find((u) => u.id === q.get('by')) ?? UNITS.find((u) => u.id === period.by));
	const mode = $derived(MODES.find((m) => m.id === q.get('mode')) ?? MODES[0]);
	const channel = $derived(q.get('channel') || '');

	let data = $state(/** @type {any} */ (null));
	let error = $state('');
	let ctl;

	async function load() {
		ctl?.abort();
		ctl = new AbortController();
		const now = new Date();
		const start = new Date(now);
		start.setHours(0, 0, 0, 0);
		start.setDate(start.getDate() - (period.days - 1));
		const p = withGoal(
			new URLSearchParams({ site: site.id, from: String(Math.floor(start.getTime() / 1000)), to: String(Math.floor(now.getTime() / 1000) + 60), ...timeZone(), parts: 'retention', cohort: by.id }),
			site
		);
		if (channel) p.set('channel', channel);
		try {
			const r = await serverApi(site.serverId, `stats?${p}`, { signal: ctl.signal, quiet: true });
			data = r.retention ? r : { ...r, old: true };
			error = '';
		} catch (e) {
			if (e?.name !== 'AbortError') error = e.message;
		}
	}
	$effect(() => {
		void site.key;
		void period;
		void by;
		void channel;
		data = null;
		load();
		return () => ctl?.abort();
	});

	const ret = $derived(data?.retention);
	const people = $derived(ret?.people);
	const goalName = $derived(data ? actionName(site, goalOf(site, data), data).toLowerCase() : '');

	const dayF = new Intl.DateTimeFormat('ru-RU', { day: 'numeric', month: 'short' });
	const monthF = new Intl.DateTimeFormat('ru-RU', { month: 'long', year: 'numeric' });
	const clean = (s) => s.replace('.', '');
	function cohortLabel(t) {
		const d = new Date(t * 1000);
		if (by.id === 'month') return monthF.format(d).replace(' г.', '');
		if (by.id === 'week') {
			const end = new Date(d);
			end.setDate(end.getDate() + 6);
			return `${clean(dayF.format(d))} – ${clean(dayF.format(end))}`;
		}
		return clean(dayF.format(d));
	}

	/** the share a cell shows, and what it is of; null where there is nothing to show */
	function cell(c, k) {
		if (k >= c.active.length) return null;
		const of = mode.id === 'again' ? c.goal[0] : c.size;
		const n = c[mode.id][k];
		return of ? { n, of, share: n / of, open: k === c.active.length - 1 } : null;
	}
	const cohorts = $derived((ret?.cohorts ?? []).slice().reverse());
	const columns = $derived(Math.min(by.max + 1, Math.max(0, ...cohorts.map((c) => c.active.length))));
	/** each column over the cohorts that have it complete, weighted by their size */
	const average = $derived(
		Array.from({ length: columns }, (_, k) => {
			let n = 0;
			let of = 0;
			for (const c of cohorts) {
				const x = cell(c, k);
				if (x && !x.open) {
					n += x.n;
					of += x.of;
				}
			}
			return of ? n / of : null;
		})
	);
	const shade = (share) => `color-mix(in srgb, var(--accent) ${Math.round(8 + share * 72)}%, transparent)`;

	const BINS = ['1', '2', '3–5', '6–10', '11+'];
	const most = (list) => Math.max(1, ...(list ?? []));
	const set = (k, v, def) => setQuery({ [k]: v === def ? null : v }, { replace: false });
</script>

<div class="page">
	<header class="page-head">
		<h1>Удержание</h1>
		<div class="tools">
			<select class="select" value={channel} onchange={(e) => set('channel', e.currentTarget.value, '')} title="Откуда люди пришли в первый раз">
				<option value="">Все источники</option>
				{#each Object.entries(CHANNEL) as [id, name] (id)}<option value={id}>{name}</option>{/each}
			</select>
			<div class="seg" role="tablist" aria-label="Когорты">
				{#each UNITS as u (u.id)}
					<button class:on={by.id === u.id} onclick={() => set('by', u.id, period.by)}>{u.label}</button>
				{/each}
			</div>
			<div class="seg" role="tablist" aria-label="Период">
				{#each PERIODS as p (p.id)}
					<button class:on={period.id === p.id} onclick={() => setQuery({ period: p.id === '90d' ? null : p.id, by: null }, { replace: false })}>{p.label}</button>
				{/each}
			</div>
		</div>
	</header>

	{#if error}
		<div class="error-box">{error}</div>
	{:else if !data}
		<div class="kpis">{#each Array(4) as _, i (i)}<div class="kpi skeleton" style="height: 92px"></div>{/each}</div>
		<div class="panel skeleton" style="height: 320px"></div>
	{:else if data.old}
		<div class="panel"><div class="empty">Сервер этого сайта ещё не считает удержание. Обновите его, и здесь появятся когорты и повторные действия.</div></div>
	{:else}
		<div class="kpis">
			<div class="kpi" title="Люди, у которых за период было два визита и больше">
				<span class="k-label">Вернулись</span>
				<span class="k-num num">{people.visitors ? pct(people.returned / people.visitors, 1) : '—'}</span>
				<span class="faint small">{num(people.returned)} из {num(people.visitors)} {plural(people.visitors, 'человека', 'человек', 'человек')}</span>
			</div>
			<div class="kpi" title="Цель: {goalName}">
				<span class="k-label">Дошли до цели</span>
				<span class="k-num num">{people.visitors ? pct(people.doers / people.visitors, 1) : '—'}</span>
				<span class="faint small">{num(people.doers)} {plural(people.doers, 'человек', 'человека', 'человек')}</span>
			</div>
			<div class="kpi" title="Сколько раз в среднем сделал целевое действие тот, кто его делал">
				<span class="k-label">Действий на человека</span>
				<span class="k-num num">{people.doers ? (people.goals / people.doers).toFixed(1).replace('.', ',') : '—'}</span>
				<span class="faint small">всего {num(people.goals)}</span>
			</div>
			<div class="kpi" title="Из тех, кто дошёл до цели, — сделавшие это в двух визитах и больше">
				<span class="k-label">Повторили в другой визит</span>
				<span class="k-num num">{people.doers ? pct(people.repeat / people.doers, 1) : '—'}</span>
				<span class="faint small">{num(people.repeat)} {plural(people.repeat, 'человек', 'человека', 'человек')}</span>
			</div>
		</div>

		<section class="panel">
			<div class="panel-head">
				<h2>Когорты</h2>
				<div class="tabs">
					{#each MODES as m (m.id)}
						<button class:on={mode.id === m.id} title={m.tip} onclick={() => set('mode', m.id, 'active')}>{m.label}</button>
					{/each}
				</div>
			</div>
			{#if cohorts.length}
				<div class="scroll">
					<table class="table cohorts">
						<thead>
							<tr>
								<th>Первый визит</th>
								<th class="r">Людей</th>
								{#each Array(columns) as _, k (k)}<th class="r">{k === 0 ? by.one + ' 0' : k}</th>{/each}
							</tr>
						</thead>
						<tbody>
							<tr class="avg">
								<td>В среднем</td>
								<td class="r num" title="Людей во всех когортах вместе">всего {num(cohorts.reduce((n, c) => n + c.size, 0))}</td>
								{#each average as a, k (k)}<td class="r num">{a == null ? '' : pct(a, a < 0.1 && a > 0 ? 1 : 0)}</td>{/each}
							</tr>
							{#each cohorts as c (c.t)}
								<tr>
									<td class="when">{cohortLabel(c.t)}</td>
									<td class="r num">{num(c.size)}</td>
									{#each Array(columns) as _, k (k)}
										{@const x = cell(c, k)}
										{#if x}
											<td class="r num heat" class:open={x.open} style:background={x.n && !(mode.id !== 'goal' && k === 0) ? shade(x.share) : ''} title="{num(x.n)} из {num(x.of)}{x.open ? ' — период ещё идёт' : ''}">{pct(x.share, x.share < 0.1 && x.share > 0 ? 1 : 0)}</td>
										{:else}
											<td></td>
										{/if}
									{/each}
								</tr>
							{/each}
						</tbody>
					</table>
				</div>
			{:else}
				<div class="empty">За этот период новых людей с номером не было</div>
			{/if}
		</section>
		<p class="hint">
			Строка — люди, впервые зашедшие {by.this}; столбец — сколько {by.many} прошло с тех пор. Последняя клетка строки — {by.now}: в среднее она не входит.
			«Повторяют цель» — из тех, кто сделал целевое действие ({goalName}) {by.first}, доля сделавших его снова.
		</p>

		<div class="grid-2">
			<section class="panel">
				<div class="panel-head"><h2>Визитов у человека</h2><span class="faint small">за период</span></div>
				<div class="bars">
					{#each BINS as b, i (b)}
						<div class="bar-row"><span class="bin">{b}</span><span class="track"><span class="fill" style:width="{(people.byVisits[i] / most(people.byVisits)) * 100}%"></span></span><span class="num">{num(people.byVisits[i])}</span></div>
					{/each}
				</div>
			</section>
			<section class="panel">
				<div class="panel-head"><h2>Целевых действий у человека</h2><span class="faint small">у дошедших до цели</span></div>
				{#if people.doers}
					<div class="bars">
						{#each BINS as b, i (b)}
							<div class="bar-row"><span class="bin">{b}</span><span class="track"><span class="fill" style:width="{(people.byGoals[i] / most(people.byGoals)) * 100}%"></span></span><span class="num">{num(people.byGoals[i])}</span></div>
						{/each}
					</div>
				{:else}
					<div class="empty">За период до цели никто не дошёл</div>
				{/if}
			</section>
		</div>
		<p class="hint">
			Человек узнаётся по случайному номеру, который браузер хранит у себя (не cookie, сменяется через 13 месяцев). В другом браузере или после очистки данных это новый человек.
			{#if people.unnumbered}Визиты, где браузер не хранит номер, сюда не входят: за период их {num(people.unnumbered)}.{/if}
		</p>
	{/if}
</div>

<style>
	.tools {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.kpis {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 12px;
		margin-bottom: 16px;
	}
	.kpi {
		display: grid;
		gap: 4px;
		padding: 14px 16px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--card);
		min-width: 0;
	}
	.k-label {
		font-size: 13px;
		font-weight: 600;
		color: var(--muted);
	}
	.k-num {
		font-size: 24px;
		font-weight: 700;
	}
	.small {
		font-size: 12px;
	}
	.panel {
		margin-bottom: 16px;
	}
	.scroll {
		overflow-x: auto;
	}
	.cohorts td,
	.cohorts th {
		white-space: nowrap;
		padding-left: 8px;
		padding-right: 8px;
	}
	.cohorts .heat {
		font-size: 12.5px;
		min-width: 46px;
	}
	.cohorts .heat.open {
		font-style: italic;
		color: var(--muted);
	}
	.cohorts .avg td {
		font-weight: 600;
		border-bottom: 1px solid var(--line);
	}
	.when {
		color: var(--muted);
	}
	.hint {
		margin: -6px 2px 16px;
		font-size: 12.5px;
		color: var(--faint);
		line-height: 1.5;
	}
	.bars {
		display: grid;
		gap: 8px;
		padding: 6px 16px 16px;
	}
	.bar-row {
		display: grid;
		grid-template-columns: 44px 1fr 56px;
		align-items: center;
		gap: 10px;
		font-size: 13px;
	}
	.bar-row .num {
		text-align: right;
	}
	.bin {
		color: var(--muted);
	}
	.track {
		height: 10px;
		border-radius: 5px;
		background: var(--fill);
		overflow: hidden;
	}
	.fill {
		display: block;
		height: 100%;
		border-radius: 5px;
		background: var(--accent);
		transition: width 0.3s ease;
	}
	@media (max-width: 900px) {
		.kpis {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
	@media (max-width: 760px) {
		.tools {
			width: 100%;
		}
		.tools .seg {
			display: flex;
			width: 100%;
			overflow-x: auto;
			scrollbar-width: none;
		}
		.tools .seg button {
			flex: 1 0 auto;
			padding: 0 6px;
			font-size: 12px;
		}
	}
</style>
