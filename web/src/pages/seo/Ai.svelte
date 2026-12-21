<script>
	// The site in the AI assistants: the visits they send (ChatGPT, Claude, Perplexity, Gemini…),
	// where those land and whether they reach the goal; and the robots that read the site — the
	// search engines', the AI services' indexes, and the fetches at the moment a person asked an
	// assistant about a page. All from the site's own counter.
	import { serverApi } from '../../lib/api.js';
	import { withGoal, goalOf, actionName } from '../../lib/actions.js';
	import { num, pct, plural } from '../../lib/format.js';
	import { shortDate } from '../../lib/seo.js';
	import { timeZone } from '../../lib/period.js';
	import Chart from '../../components/Chart.svelte';
	import Delta from '../../components/Delta.svelte';

	/** @type {{ site: any, days: number }} */
	let { site, days } = $props();

	let ai = $state(/** @type {any} */ (null));
	let all = $state(/** @type {any} */ (null));
	let bots = $state(/** @type {any} */ (null));
	let titles = $state(/** @type {Record<string, string>} */ ({}));
	let error = $state('');
	let metric = $state('ai');
	let ctl;

	const KIND = {
		ai_user: { label: 'По вопросу человека', tip: 'Страницу открыли в тот момент, когда человек спросил ассистента: скорее всего, ответ опирался на неё', cls: 'ok' },
		ai_search: { label: 'Поиск ИИ', tip: 'Робот собирает страницы, из которых ассистент потом находит ответы', cls: 'accent' },
		ai_train: { label: 'Обучение', tip: 'Робот собирает тексты для обучения моделей: в ответы со ссылкой это не ведёт', cls: '' },
		search: { label: 'Поисковик', tip: 'Робот обычного поиска', cls: '' }
	};

	async function load() {
		ctl?.abort();
		ctl = new AbortController();
		const signal = ctl.signal;
		// up to this moment, never past it: a report's period does not reach into the future
		const to = Math.floor(Date.now() / 1000);
		// the visits by the reader's own days, as on the visits page: today and the days before it
		const start = new Date();
		start.setHours(0, 0, 0, 0);
		start.setDate(start.getDate() - (days - 1));
		const from = Math.floor(start.getTime() / 1000);
		// the robots are counted by UTC days on the site's server: whole ones of those
		const utcFrom = (Math.floor(to / 86400) + 1 - days) * 86400;
		const p = (extra, f = from) => withGoal(new URLSearchParams({ site: site.id, from: String(f), to: String(to), ...timeZone(), step: 'day', ...extra }), site);
		error = '';
		try {
			const [a, t, b] = await Promise.all([
				serverApi(site.serverId, `stats?${p({ channel: 'ai', parts: 'totals,sources,entries', limit: '15' })}`, { signal, quiet: true }),
				serverApi(site.serverId, `stats?${p({ parts: 'totals' })}`, { signal, quiet: true }),
				serverApi(site.serverId, `stats?${p({ parts: 'bots', limit: '30' }, utcFrom)}`, { signal, quiet: true })
			]);
			ai = a;
			all = t;
			bots = b.bots ?? { old: true, list: [], pages: [], series: [] };
			titles = { ...(a.titles ?? {}), ...(b.titles ?? {}) };
		} catch (e) {
			if (e?.name !== 'AbortError') error = e.message;
		}
	}
	$effect(() => {
		void site.key;
		void days;
		ai = bots = null;
		load();
		return () => ctl?.abort();
	});

	const name = (page) => titles[page] || page;
	const share = $derived(all?.totals?.visits ? (ai?.totals?.visits ?? 0) / all.totals.visits : 0);
	const asked = $derived((bots?.list ?? []).filter((b) => b.kind === 'ai_user').reduce((n, b) => n + b.hits, 0));
	const readers = $derived((bots?.list ?? []).filter((b) => b.kind !== 'search'));
	/** the pages the AI robots fetched, each fetch counted */
	const fetched = $derived(readers.reduce((n, b) => n + b.hits, 0));
	const anyBots = $derived((bots?.list ?? []).length > 0);
</script>

{#if error}
	<div class="error-box">{error}</div>
{:else if !ai || !bots}
	<div class="panel skeleton" style="height: 320px"></div>
{:else}
	<div class="kpis">
		<div class="kpi">
			<span class="k-label">Визиты из ИИ-ассистентов</span>
			<span class="k-num num">{num(ai.totals.visits)} <Delta cur={ai.totals.visits} prev={ai.previous?.visits} /></span>
			<span class="faint small">{pct(share, 1)} всех визитов</span>
		</div>
		<div class="kpi">
			<span class="k-label" title="Цель: {actionName(site, goalOf(site, ai), ai).toLowerCase()}">Дошли до цели</span>
			<span class="k-num num">{ai.totals.visits ? pct(ai.totals.conversion, 1) : '—'}</span>
			<span class="faint small">по сайту в целом {pct(all.totals.conversion, 1)}</span>
		</div>
		<div class="kpi" title={KIND.ai_user.tip}>
			<span class="k-label">Страниц открыто по вопросам</span>
			<span class="k-num num">{bots.old ? '—' : num(asked)}</span>
			<span class="faint small">ассистент читал сайт, отвечая человеку</span>
		</div>
		<div class="kpi">
			<span class="k-label">Роботов ИИ на сайте</span>
			<span class="k-num num">{bots.old ? '—' : num(readers.length)}</span>
			<span class="faint small" title="Сколько раз роботы ИИ загрузили страницы сайта: одну страницу могут загрузить много раз">{bots.old ? '' : `${num(fetched)} ${plural(fetched, 'загрузка', 'загрузки', 'загрузок')} страниц`}</span>
		</div>
	</div>

	<div class="grid-2">
		<section class="panel">
			<div class="panel-head"><h2>Откуда приходят</h2></div>
			{#if ai.sources?.length}
				<table class="table">
					<thead><tr><th>Ассистент</th><th class="r">Визиты</th><th class="r">До цели</th></tr></thead>
					<tbody>
						{#each ai.sources as s (s.source)}
							<tr><td>{s.source}</td><td class="r num">{num(s.visits)}</td><td class="r num">{pct(s.conversion, 1)}</td></tr>
						{/each}
					</tbody>
				</table>
			{:else}
				<div class="empty">За этот период из ассистентов никто не приходил</div>
			{/if}
		</section>
		<section class="panel">
			<div class="panel-head"><h2>На какие страницы</h2></div>
			{#if ai.entries?.length}
				<table class="table">
					<thead><tr><th>Страница входа</th><th class="r">Визиты</th><th class="r">До цели</th></tr></thead>
					<tbody>
						{#each ai.entries as e (e.page)}
							<tr><td><span class="pname ellipsis" title={e.page}>{name(e.page)}</span></td><td class="r num">{num(e.visits)}</td><td class="r num">{pct(e.conversion, 1)}</td></tr>
						{/each}
					</tbody>
				</table>
			{:else}
				<div class="empty">Нет данных</div>
			{/if}
		</section>
	</div>
	<p class="hint">Часть переходов из ChatGPT приходит без указания источника и попадает в «Прямые заходы»: настоящих визитов из ассистентов больше, чем видно здесь.</p>

	{#if bots.old}
		<div class="panel"><div class="empty">Сервер этого сайта ещё не считает роботов. Обновите его, и здесь появится, какие роботы ИИ читают сайт и какие страницы.</div></div>
	{:else if !anyBots}
		<div class="panel"><div class="empty">За этот период роботы поиска и ИИ на сайт не заходили (счёт идёт с момента обновления сервера сайта)</div></div>
	{:else}
		<section class="panel">
			<div class="panel-head">
				<h2>Роботы читают сайт</h2>
				<div class="tabs">
					<button class:on={metric === 'ai'} onclick={() => (metric = 'ai')}>ИИ</button>
					<button class:on={metric === 'asked'} onclick={() => (metric = 'asked')}>По вопросам</button>
					<button class:on={metric === 'search'} onclick={() => (metric = 'search')}>Поисковики</button>
				</div>
			</div>
			<div class="panel-body">
				<Chart series={bots.series} {metric} step="day" labels={{ ai: 'Страниц прочли роботы ИИ', asked: 'Страниц открыто по вопросам', search: 'Страниц прочли поисковики' }} />
			</div>
			<table class="table">
				<thead><tr><th>Робот</th><th>Зачем приходит</th><th class="r">Прочёл страниц</th><th class="r">Разных</th><th class="r">Последний раз</th></tr></thead>
				<tbody>
					{#each bots.list as b (b.bot)}
						<tr>
							<td>{b.bot}</td>
							<td><span class="pill {KIND[b.kind]?.cls}" title={KIND[b.kind]?.tip}>{KIND[b.kind]?.label ?? b.kind}</span></td>
							<td class="r num">{num(b.hits)}</td>
							<td class="r num">{num(b.pages)}</td>
							<td class="r faint">{shortDate(new Date(b.last * 1000).toISOString().slice(0, 10))}</td>
						</tr>
					{/each}
				</tbody>
			</table>
		</section>

		{#if bots.pages.length}
			<section class="panel">
				<div class="panel-head"><h2>Что читают роботы ИИ</h2></div>
				<table class="table">
					<thead><tr><th>Страница</th><th class="r" title={KIND.ai_user.tip}>По вопросам</th><th class="r">Всего</th><th>Кто</th></tr></thead>
					<tbody>
						{#each bots.pages as p (p.page)}
							<tr>
								<td><span class="pname ellipsis" title={p.page}>{name(p.page)}</span></td>
								<td class="r num">{p.asked ? num(p.asked) : '—'}</td>
								<td class="r num">{num(p.hits)}</td>
								<td class="faint who">{Object.entries(p.by).sort((a, b) => b[1] - a[1]).map(([k, n]) => `${k} ${n}`).join(' · ')}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</section>
			<p class="hint">Все языки страницы считаются вместе. «По вопросам» — страницу открыл ассистент, когда человек о чём-то его спросил: это ближе всего к «сайт попал в ответ». Робота узнаём по имени, которым он представился.</p>
		{/if}
	{/if}
{/if}

<style>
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
	.pname {
		display: block;
		max-width: 420px;
	}
	.who {
		font-size: 12px;
	}
	.panel {
		margin-bottom: 16px;
	}
	.hint {
		margin: -6px 2px 16px;
		font-size: 12.5px;
		color: var(--faint);
		line-height: 1.5;
	}
	@media (max-width: 900px) {
		.kpis {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.who {
			display: none;
		}
	}
</style>
