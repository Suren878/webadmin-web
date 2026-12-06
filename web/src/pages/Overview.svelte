<script>
	// Every project in one short table: who is on it now, the last 24 hours and the last 30 days
	// (visitors and target actions, against the period before), and Google's clicks of the last
	// 28 days where Search Console is connected. A row opens the project.
	import { goalOf, withGoal, actionName } from '../lib/actions.js';
	import { to } from '../lib/router.svelte.js';
	import { onMount } from 'svelte';
	import { app, allSites, loadSites, loadGsc, loadSeo, isAdmin } from '../lib/state.svelte.js';
	import { api, serverApi } from '../lib/api.js';
	import { tz } from '../lib/period.js';
	import { num, pct, plural, country, flag } from '../lib/format.js';
	import { position, share } from '../lib/seo.js';
	import Spark from '../components/Spark.svelte';
	import Delta from '../components/Delta.svelte';
	import Num from '../components/Num.svelte';
	import Icon, { I } from '../components/Icon.svelte';

	const sites = $derived(allSites());
	let day = $state(/** @type {Record<string, any>} */ ({}));
	let month = $state(/** @type {Record<string, any>} */ ({}));
	/** Google's last 28 days of each connected site */
	let google = $state(/** @type {Record<string, any>} */ ({}));

	async function loadGoogle() {
		await loadGsc();
		await Promise.all(
			(app.gsc?.sites ?? [])
				.filter((g) => g.last)
				.map(async (g) => {
					const [server, id] = [g.site.slice(0, g.site.indexOf('/')), g.site.slice(g.site.indexOf('/') + 1)];
					try {
						google[g.site] = await api(`/gsc/${server}/${encodeURIComponent(id)}?days=28&parts=summary`, { quiet: true });
					} catch {
						/* no data: no cell */
					}
				})
		);
	}


	let quietRefresh = false;
	/** when the 30 days were last asked for: they hardly change in a minute */
	let monthAt = 0;
	async function report(s, from, to, step, parts = 'totals,series') {
		const p = withGoal(new URLSearchParams({ site: s.id, from: String(from), to: String(to), tz: String(tz()), step, parts, limit: '5' }), s);
		return serverApi(s.serverId, `stats?${p}`, { quiet: quietRefresh });
	}

	async function loadStats(quiet = false) {
		quietRefresh = quiet;
		const now = Math.floor(Date.now() / 1000);
		const start = new Date();
		start.setHours(0, 0, 0, 0);
		start.setDate(start.getDate() - 29);
		const withMonth = !quiet || Date.now() - monthAt > 10 * 60_000;
		if (withMonth) monthAt = Date.now();
		await Promise.all(
			sites.flatMap((s) => [
				report(s, now - 86400, now + 60, 'hour').then(
					(v) => (day[s.key] = v),
					(e) => (day[s.key] = { error: e.message })
				),
				...(withMonth
					? [
							report(s, Math.floor(start.getTime() / 1000), now + 60, 'day', 'totals,series,places').then(
								(v) => (month[s.key] = v),
								(e) => (month[s.key] = { error: e.message })
							)
						]
					: [])
			])
		);
	}

	onMount(() => {
		// the sites are known already when the admin opened here
		(app.servers ? Promise.resolve() : loadSites()).then(() => loadStats());
		loadGoogle();
		loadSeo();
		const t = setInterval(() => document.visibilityState === 'visible' && loadStats(true), 60_000);
		return () => clearInterval(t);
	});

	const seoOf = (s) => (app.seo ?? []).find((r) => String(r.server) === String(s.serverId) && r.site === s.id);
	const sum = (which, field) => sites.reduce((n, s) => n + ((which === 'day' ? day : month)[s.key]?.totals?.[field] ?? 0), 0);
	/** the goal of a site's numbers, in words */
	const goalWord = (s) => actionName(s, goalOf(s, month[s.key] ?? day[s.key]), month[s.key] ?? day[s.key]).toLowerCase();
</script>

<div class="page">
	<header class="page-head">
		<h1>Обзор</h1>
		{#if sites.length > 1}
			<div class="all muted">
				Все проекты за 24 часа: <b class="num">{num(sum('day', 'visitors'))}</b>
				{plural(sum('day', 'visitors'), 'посетитель', 'посетителя', 'посетителей')},
				<b class="num">{num(sum('day', 'goals'))}</b>
				{plural(sum('day', 'goals'), 'целевое действие', 'целевых действия', 'целевых действий')}
			</div>
		{/if}
	</header>

	{#each (app.servers ?? []).filter((s) => s.error) as s (s.id)}
		<div class="error-box" style="margin-bottom: 12px">Сервер «{s.name}»: {s.error}.{#if isAdmin()} <a class="link" href={to('/settings')}>Настройки</a>{/if}</div>
	{/each}

	{#if !sites.length}
		<div class="panel onboarding">
			<Icon d={I.server} size={28} />
			{#if isAdmin()}
				<h2>Подключите первый сервер сайтов</h2>
				<p class="muted">Укажите адрес сервера и его ключ API (ADMIN_API_KEY) — админка найдёт на нём сайты, статьи и посещаемость.</p>
				<a class="btn primary" href={to('/settings')}>Подключить сервер</a>
			{:else}
				<h2>Сайтов пока нет</h2>
				<p class="muted">Серверы сайтов подключает админ — здесь появятся сайты, их статьи и посещаемость.</p>
			{/if}
		</div>
	{:else}
		<div class="panel list stagger">
			<div class="row head">
				<span>Проект</span>
				<span class="r">Сейчас</span>
				<span class="r">24 часа</span>
				<span class="r">30 дней</span>
				<span class="r" title="Google Search Console">Google, 28 дней</span>
				<span></span>
			</div>
			{#each sites as s (s.key)}
				{@const d = day[s.key]}
				{@const m = month[s.key]}
				{@const check = seoOf(s)}
				<a class="row site" href={to(`/traffic/${s.key}?period=30d`)}>
					<span class="name">
						<b class="ellipsis">{s.name}</b>
						<span class="faint ellipsis small">
							{s.host}{#if check?.counts?.error}<span class="seo-bad" title="Ошибок в последней SEO-проверке">&nbsp;· SEO: {check.counts.error}</span>{/if}
						</span>
					</span>
					<span class="r now" title="Посетители за последние 5 минут{(m?.live?.countries ?? []).filter((c) => c.country).map((c) => `\n${country(c.country)}: ${c.visitors}`).join('')}">
						{#if (app.live[s.key] ?? m?.live?.visitors)}<span class="dot live"></span><b class="num">{app.live[s.key] ?? m.live.visitors}</b>{:else}<span class="faint nobody">—</span>{/if}
					</span>
					<span class="r cell" data-label="24 часа">
						{#if !d}<span class="skeleton bar"></span>
						{:else if d.error}<span class="faint small" title={d.error}>нет связи</span>
						{:else}
							<span class="main"><b class="num"><Num value={d.totals.visitors} format={(v) => num(Math.round(v))} /></b> <Delta cur={d.totals.visitors} prev={d.previous.visitors} title="к предыдущим 24 часам" /></span>
							<span class="sub" title={goalWord(s)}>
								<b class="num">{num(d.totals.goals)}</b> {plural(d.totals.goals, 'действие', 'действия', 'действий')}
								<Delta cur={d.totals.goals} prev={d.previous.goals} />
							</span>
						{/if}
					</span>
					<span class="r cell" data-label="30 дней">
						{#if !m}<span class="skeleton bar"></span>
						{:else if m.error}<span class="faint small" title={m.error}>нет связи</span>
						{:else}
							<span class="main"><b class="num"><Num value={m.totals.visitors} format={(v) => num(Math.round(v))} /></b> <Delta cur={m.totals.visitors} prev={m.previous.visitors} title="к предыдущим 30 дням" /></span>
							<span class="sub" title={goalWord(s)}>
								<b class="num">{num(m.totals.goals)}</b> {plural(m.totals.goals, 'действие', 'действия', 'действий')} · {pct(m.totals.conversion, 1)}
							</span>
							{#if m.countries?.some((c) => c.country)}
								<span class="flags" title={m.countries.filter((c) => c.country).map((c) => `${country(c.country)}: ${num(c.visitors)}`).join('\n')}>
									{#each m.countries.filter((c) => c.country).slice(0, 5) as c (c.country)}<span>{flag(c.country)}</span>{/each}
								</span>
							{/if}
						{/if}
					</span>
					<span class="r cell" class:none={!google[s.key]?.totals} data-label="Google, 28 дней">
						{#if google[s.key]?.totals}
							{@const g = google[s.key]}
							<span class="main" title="Клики из поиска Google"><b class="num"><Num value={g.totals.clicks} format={(v) => num(Math.round(v))} /></b> <Delta cur={g.totals.clicks} prev={g.previous?.clicks} title="к предыдущим 28 дням" /></span>
							<span class="sub">{plural(g.totals.clicks, 'клик', 'клика', 'кликов')} · поз. {position(g.totals.position)} · CTR {share(g.totals.ctr)}</span>
						{:else}
							<span class="faint small nobody" title="Search Console не подключён">—</span>
						{/if}
					</span>
					<span class="spark">{#if m?.series}<Spark values={m.series.map((p) => p.visitors)} width={110} height={30} />{/if}</span>
				</a>
			{/each}
		</div>
		<p class="foot faint">
			Посетители и целевые действия — по счётчику сайтов; целевое действие по умолчанию — «скачали файл», у каждого проекта оно меняется на его странице
			посещаемости. Google — клики из поиска по данным Search Console (они приходят с задержкой в 2–3 дня). Изменение — к такому же периоду перед ним.
		</p>
	{/if}
</div>

<style>
	.all {
		font-size: 13px;
	}
	.list {
		padding: 4px 0;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1.5fr) 64px minmax(0, 1fr) minmax(0, 1.2fr) minmax(0, 1.1fr) 110px;
		align-items: center;
		gap: 12px;
		padding: 10px 16px;
	}
	.row.head {
		padding-top: 8px;
		padding-bottom: 6px;
		font-size: 11.5px;
		font-weight: 550;
		color: var(--faint);
		border-bottom: 1px solid var(--hairline);
	}
	.row.site {
		border-bottom: 1px solid var(--hairline);
		transition: background 0.12s;
	}
	.row.site:last-child {
		border-bottom: 0;
	}
	.row.site:hover {
		background: var(--hover);
	}
	.r {
		text-align: right;
	}
	.name {
		display: grid;
		min-width: 0;
	}
	.small {
		font-size: 12px;
	}
	.seo-bad {
		color: var(--danger);
	}
	.now {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: 7px;
	}
	.cell {
		display: grid;
		justify-items: end;
		gap: 1px;
	}
	.main b {
		font-size: 17px;
	}
	.sub {
		font-size: 12px;
		color: var(--muted);
	}
	.flags {
		display: inline-flex;
		gap: 3px;
		font-size: 13px;
		line-height: 1.3;
	}
	.bar {
		display: block;
		width: 80px;
		height: 28px;
	}
	.spark {
		display: flex;
		justify-content: flex-end;
	}
	.foot {
		font-size: 12.5px;
		margin: 10px 2px 0;
	}
	.onboarding {
		display: grid;
		justify-items: center;
		gap: 10px;
		padding: 40px 24px;
		text-align: center;
	}
	.onboarding p {
		max-width: 460px;
		margin: 0;
	}
	@media (max-width: 760px) {
		.row.head,
		.spark {
			display: none;
		}
		.row {
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			align-items: start;
			gap: 6px 12px;
		}
		.name {
			grid-column: 1;
		}
		.now {
			grid-column: 2;
			justify-self: end;
		}
		.nobody {
			display: none;
		}
		.cell.none {
			display: none;
		}
		.cell {
			justify-items: start;
			text-align: left;
		}
		.cell::before {
			content: attr(data-label);
			font-size: 11px;
			color: var(--faint);
		}
	}
</style>
