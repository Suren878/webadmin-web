<script>
	import { onMount } from 'svelte';
	import { api } from '../lib/api.js';
	import { planPath } from '../lib/editorial.js';
	import { isAdmin, toast } from '../lib/state.svelte.js';
	import { actionName } from '../lib/actions.js';
	import { to } from '../lib/router.svelte.js';
	import { sectionName } from '../lib/sections.js';
	import { num, pct, date, dateTime, ago } from '../lib/format.js';
	import Icon, { I } from '../components/Icon.svelte';
	import EditorialStrategy from './seo/EditorialStrategy.svelte';
	import EditorialTasks from './seo/EditorialTasks.svelte';
	import EditorialProfile from './seo/EditorialProfile.svelte';

	let { site, view = '' } = $props();

	const platform = $derived(!!plan?.automation && strategy);
	const nav = $derived([
		['', 'План работ', I.calendar],
		['agents', 'Агенты', I.sliders],
		['queries', 'Запросы', I.search],
		['competitors', 'Конкуренты', I.growth],
		['map', 'Карта статей', I.grid],
		['mentions', 'Ответы ИИ', I.spark],
		['covers', 'Обложки', I.doc],
		...(isAdmin() ? [['releases', 'Публикации', I.upload]] : [])
	]);
	const section = $derived(nav.some(n => n[0] === view) ? view : '');
	const path = (key) => to('/editorial/' + site.key + (key ? '/' + key : ''));

	let plan = $state.raw(null);
	let error = $state('');
	let loading = $state(false);
	const ctl = new AbortController();
	const seo = $derived(to(`/seo/${site.key}`));
	const m = $derived(plan?.metrics);
	const pilot = $derived(plan?.pilot);
	const strategy = $derived(plan?.strategyEnabled === true);
	const profile = $derived(strategy ? null : plan?.profile);
	const tasks = $derived(plan?.tasks ?? []);
	const ideas = $derived(tasks.filter((t) => t.action === 'write'));
	const pages = $derived(strategy ? tasks.filter((t) => t.action !== 'write') : tasks);
	const agents = $derived(plan?.agents ?? []);
	const statuses = { ok: 'Готово', pending: 'Ожидается', error: 'Ошибка' };
	// Calendar dates belong to the plan, regardless of the reader's time zone.
	function day(value) {
		const stamp = Date.parse(value + 'T12:00:00');
		return Number.isFinite(stamp) ? date(stamp) : '—';
	}

	async function request(body) {
		const data = await api(planPath(site), { method: body ? 'POST' : 'GET', body, signal: ctl.signal });
		if (typeof data?.available !== 'boolean' || (data.available && (!data.metrics || !Array.isArray(data.tasks)))
			|| (data.site != null && data.site !== site.id) || (data.server != null && data.server !== site.serverId)) {
			throw new Error('Не удалось прочитать план работ.');
		}
		if (!ctl.signal.aborted) plan = data;
	}

	async function load() {
		if (loading) return;
		loading = true;
		error = '';
		try {
			await request();
		} catch (e) {
			if (!ctl.signal.aborted) error = e.message;
		} finally {
			loading = false;
		}
	}

	async function save(changes, message) {
		if (!isAdmin() || !strategy || loading || ctl.signal.aborted) return false;
		loading = true;
		error = '';
		try {
			await request({ ...changes, revision: plan.revision });
			if (ctl.signal.aborted) return false;
			toast(message);
			return true;
		} catch (e) {
			if (ctl.signal.aborted) return false;
			if (e.status === 409) {
				try {
					await request();
					error = 'План изменился. Проверьте обновлённые данные и повторите действие.';
				} catch (refreshError) {
					error = refreshError.message;
				}
			} else error = e.message;
			if (!ctl.signal.aborted) toast(error, 'error');
			return false;
		} finally {
			loading = false;
		}
	}

	onMount(() => {
		load();
		return () => ctl.abort();
	});

	// A recommendation can only point to the selected site's public origin.
	function pageUrl(path) {
		if (!path?.startsWith('/')) return '';
		try {
			const base = new URL(site.origin);
			const url = new URL(path, base.origin);
			if (['http:', 'https:'].includes(url.protocol) && url.origin === base.origin && !url.username && !url.password) return url.href;
		} catch {
			// A site can be missing its public address.
		}
		return '';
	}
</script>

{#snippet pageLink(path)}
	{@const href = pageUrl(path)}
	{#if href}
		<a class="link public" {href} target="_blank" rel="noopener noreferrer">{path} <Icon d={I.external} size={12} /></a>
	{:else}
		<span>{path}</span>
	{/if}
{/snippet}

{#snippet ratio(label, count, total)}
	<div class="ratio num">
		<strong>{num(count)}</strong> из {num(total)}
		{#if count != null && total > 0}
			<progress aria-label={label} value={count} max={total}></progress>
			<b>{pct(count / total, 1)}</b>
		{/if}
	</div>
{/snippet}

<div class="page">
	<header class="page-head">
		<h1>{sectionName('editorial')}</h1>
		<div class="line muted">
			{#if plan?.generatedAt}
				{@const stamp = plan.generatedAt * 1000}
				<span>План составлен {new Date(stamp).toLocaleString('ru-RU', { dateStyle: 'medium', timeStyle: 'short' })}
					{#if Date.now() - stamp < 7 * 86400000} · {ago(stamp)}{/if}
				</span>
			{/if}
			<button class="btn" onclick={load} disabled={loading}><Icon d={I.refresh} size={15} />Обновить</button>
		</div>
	</header>

	{#if platform}
		<nav class="studio-nav" aria-label="SEO-студия">
			{#each nav as [key,title,icon]}
				<a href={path(key)} aria-current={section===key ? 'page' : undefined}>
					<Icon d={icon} size={16}/>{title}
					{#if key==='agents' && plan.requested?.length}<span class="pill">{plan.requested.length}</span>{/if}
				</a>
			{/each}
		</nav>
	{/if}
	{#if error}<div class="error-box" role="alert">{error}</div>{/if}
	{#if !plan}
		{#if loading}<div class="empty" role="status">Загружаем план…</div>{/if}
	{:else if !plan.available}
		<section class="panel">
			<div class="panel-head"><h2>Для проекта «{site.name}» ещё нет плана</h2></div>
			<div class="panel-body">
				<p class="muted">Когда появится первое исследование, здесь будут рекомендации по страницам, сроки и результаты проверок. Пока можно посмотреть, где сайт теряет клики и какие страницы Google ещё не проиндексировал.</p>
				<div class="line">
					<a class="btn primary" href={seo}>Что улучшить в Google</a>
					<a class="btn" href={seo + '?tab=index'}>Индексация</a>
					<a class="btn" href={to(`/audit/${site.key}`)}>Аудит сайта</a>
				</div>
			</div>
		</section>
	{:else if platform && section}
		{#key section}
			{#await (section === 'agents' ? import('./seo/AgentControl.svelte') :
				section === 'releases' ? import('./seo/PublicationQueue.svelte') :
				section === 'mentions' ? import('./seo/AnswerMonitor.svelte') :
				section === 'covers' ? import('./seo/ArticleCovers.svelte') : import('./seo/Insights.svelte'))}
				<div class="empty" role="status">Загружаем раздел…</div>
			{:then {default: Panel}}
				<Panel {plan} {site} {save} {loading} {section} reload={load} />
			{:catch}
				<div class="error-box">Не удалось загрузить раздел. Обновите страницу.</div>
			{/await}
		{/key}
	{:else}
		{#if platform}
			<div class="studio-summary">
				<a href={path('agents')}>
					<span class="muted">Расписание</span>
					<b><span class="dot" class:ok={plan.automation.enabled} class:warn={!plan.automation.enabled}></span>
						{plan.automation.enabled ? 'Включено' : 'Пауза'}</b>
					<span class="muted">По расписанию · {Object.values(plan.automation.roles).filter(r=>r.enabled).length}</span>
				</a>
				<a href={path('queries')}><span class="muted">Запросы Google</span><strong>{num(plan.insights?.queries?.rows?.filter(r=>r.current?.impressions).length)}</strong><span class="muted">Фраз с показами в отчёте за 28 дней</span></a>
				<a href={path('map')}><span class="muted">Карта статей</span><strong>{num(m.originals)}</strong><span class="muted">Связей · {num(m.edges)}</span></a>
				<a href={path('mentions')}><span class="muted">Ответы ИИ</span><strong>{(plan.mentions?.answers?.length ?? 0)+(plan.observations?.length ?? 0)}</strong><span class="muted">Сохранено для анализа</span></a>
			</div>
		{/if}
		{#if strategy}
			<EditorialProfile profile={plan.profile ?? {}} {save} {loading} />
			{#await import('./seo/EditorialIdeas.svelte')}
				<div class="empty" role="status">Загружаем календарь…</div>
			{:then { default: EditorialIdeas }}
				<EditorialIdeas {platform} {site} {ideas} calendar={plan.calendar} {day} {save} {loading} paused={plan.profile?.paused} />
			{:catch}
				<div class="error-box" role="alert">Не удалось загрузить календарь. Обновите страницу.</div>
			{/await}
		{/if}
		<div class="grid-2">
			<section class="panel">
				<div class="panel-head">
					<h2>Руководства в индексе Google</h2>
					<a class="link" href={seo + '?tab=index'}>Индексация →</a>
				</div>
				<div class="panel-body">
					{@render ratio('В индексе', m.indexed, m.total)}
					<p class="muted">Адреса на всех языках</p>
					<div class="line muted">
						<span>Неизвестны Google <b>{num(m.unknown)}</b></span>
						<span>Найдены, но не просканированы <b>{num(m.discovered)}</b></span>
						{#if m.crawled != null}<span>Просканированы, но вне индекса <b>{num(m.crawled)}</b></span>{/if}
						{#if m.other != null}<span>Другие вне индекса <b>{num(m.other)}</b></span>{/if}
						<span>Ошибки проверки <b>{num(m.errors)}</b></span>
						<span>Без проверки <b>{num(m.unchecked)}</b></span>
					</div>
				</div>
			</section>
			<section class="panel">
				<div class="panel-head">
					<h2>Перелинковка руководств</h2>
					<a class="link" href={to(`/articles/${site.key}`)}>Статьи →</a>
				</div>
				<div class="panel-body">
					{@render ratio('Ссылки на другие статьи', m.linked, m.originals)}
					<p class="muted">Статьи на основном языке со ссылками на другие статьи в тексте</p>
					<div class="line muted">
						<span>Уникальные ссылки между статьями <b>{num(m.edges)}</b></span>
						<span>Устаревшие переводы <b>{num(m.stale)}</b></span>
					</div>
				</div>
			</section>
		</div>
		<div class="search muted num">
			<div class="line">
				{#if plan.period?.from && plan.period?.to}
					<span>{day(plan.period.from)} — {day(plan.period.to)} · UTC</span>
				{:else if strategy}
					<span>Ожидаем первую выгрузку Search Console. Сравнение показателей пока недоступно.</span>
				{/if}
				<a class="link" href={seo}>Поиск Google →</a>
				<span>Показы <b>{num(m.impressions)}</b></span>
				<span>Клики <b>{num(m.clicks)}</b></span>
			</div>
			<div class="line">
				<span>Визиты с входом через руководство из всех каналов <b>{num(m.sessions)}</b></span>
				<span title={m.goalEvent}>Из них с целью{#if m.goalEvent} «{actionName(site, m.goalEvent)}»{/if} <b>{num(m.goals)}</b></span>
				{#if m.sessions > 0 && m.goals != null}<span>Конверсия <b>{pct(m.goals / m.sessions, 1)}</b></span>{/if}
			</div>
		</div>

		{#if strategy && plan.strategy}
			<EditorialStrategy hasPeriod={!!plan.period?.to} strategy={plan.strategy} {pageLink} {day} />
		{/if}

		{#if agents.length || profile}
			<details class="panel">
				<summary>
					<b>Исследование</b>
					{#if agents.length}
						<span class="muted">Готово {agents.filter((a) => a.status === 'ok').length} из {agents.length}</span>
						{#if agents.some((a) => a.status === 'error')}<span class="pill danger">Есть ошибки</span>{/if}
					{/if}
				</summary>
				<div class="panel-body">
					{#if profile?.audience}<p><b>Аудитория</b> · {profile.audience}</p>{/if}
					{#if profile?.goal}<p><b>Цель</b> · {profile.goal}</p>{/if}
					{#if profile?.facts?.length}
						<ul>{#each profile.facts as fact}<li>{fact}</li>{/each}</ul>
					{/if}
					{#each agents as a}
						<div class="item">
							<div class="line">
								<b>{a.name}</b>
								<span class="pill" class:ok={a.status === 'ok'} class:danger={a.status === 'error'}>{statuses[a.status]}</span>
								<span class="muted">{[a.model, a.effort, a.at ? dateTime(a.at * 1000) : ''].filter(Boolean).join(' · ')}</span>
							</div>
							{#if a.summary}<p class="summary">{a.summary}</p>{/if}
						</div>
					{/each}
				</div>
			</details>
		{/if}

		{#if pilot}
			<details class="panel">
				<summary>
					<b>Пилот по перелинковке</b>
					<span class="pill" class:accent={!!pilot.start}>{pilot.start ? 'С ' + day(pilot.start) : 'Ещё не запущен'}</span>
					<span class="muted">Ссылок на сайте {pilot.pairs.filter((p) => p.live).length} из {pilot.pairs.length}</span>
					{#if pilot.checks.length}<span class="muted">Проверок {pilot.checks.filter((c) => c.done).length} из {pilot.checks.length}</span>{/if}
				</summary>
				<div class="panel-body">
					<p class="muted">Для каждой новой ссылки сравниваем индексацию целевой и контрольной страниц до и после запуска.</p>
					<div class="line">
						{#each pilot.checks as check}
							<span>День {check.day}{check.date ? ' · ' + day(check.date) : ''} <span class="pill" class:ok={check.done}>{check.done ? 'Проверено' : 'В плане'}</span></span>
						{/each}
					</div>
					{#each pilot.pairs as pair}
						<div class="item">
							<div class="line">
								<span class="pill" class:ok={pair.live}>{pair.live ? 'Ссылка на сайте' : 'Нет ссылки'}</span>
								<span>Откуда · {@render pageLink(pair.src)}</span>
							</div>
							<div class="pair"><span>Цель</span>{@render pageLink(pair.target)}<span>{pair.targetBefore || '—'} → {pair.targetNow || '—'}</span></div>
							<div class="pair"><span>Контроль</span>{@render pageLink(pair.control)}<span>{pair.controlBefore || '—'} → {pair.controlNow || '—'}</span></div>
						</div>
					{/each}
				</div>
			</details>
		{/if}

		<EditorialTasks {site} {pageLink} {day} tasks={pages} {strategy} />
	{/if}
</div>

<style>
	.studio-nav { display:flex; flex-wrap:wrap; align-items:center; gap:5px; margin:-2px 0 18px; padding-bottom:12px; border-bottom:1px solid var(--hairline) }
	.studio-nav a { display:inline-flex; align-items:center; gap:6px; color:var(--muted); font-weight:550; border-radius:9px; padding:8px 10px; white-space:nowrap; }
	.studio-nav a:hover,.studio-summary a:hover { background:var(--fill); color:var(--text); }
	.studio-nav [aria-current] { color:var(--accent-text); background:var(--accent-soft); }
	.studio-summary { display:grid; grid-template-columns:repeat(4,minmax(0,1fr)); margin:0 0 14px; gap:10px; }
	.studio-summary a { display:grid; gap:5px; padding:14px 16px; background:var(--card); border:1px solid var(--hairline); border-radius:14px; }
	.studio-summary strong,.studio-summary b { font-size:22px; line-height:1.35; letter-spacing:-.03em; }
	.studio-summary b { display:flex;align-items:center;gap:7px; font-size:16px; }
	.studio-summary .muted { font-size:12px; }
	@media(max-width:1020px){ .studio-summary { grid-template-columns:repeat(2,minmax(0,1fr)); } }
	@media(max-width:620px){ .studio-nav { display:grid; grid-template-columns:1fr 1fr; gap:3px; } .studio-nav a { font-size:12px; padding:8px 5px; white-space:normal; } .studio-summary a { padding:10px; } .studio-summary b { font-size:14px; }}

	.page {
		overflow-wrap: anywhere;
		font-size: 13px;
	}
	.line, .ratio {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 14px;
	}
	.line b, .ratio {
		color: var(--text);
	}
	.ratio {
		gap: 8px;
	}
	.ratio strong {
		font-size: 24px;
	}
	progress {
		appearance: none;
		height: 7px;
		border: 0;
		border-radius: 6px;
		background: var(--fill);
		overflow: hidden;
		flex: 1;
		min-width: 48px;
	}
	progress::-webkit-progress-bar {
		background: transparent;
	}
	progress::-webkit-progress-value {
		background: var(--accent);
	}
	progress::-moz-progress-bar {
		background: var(--accent);
	}
	p {
		margin: 4px 0 10px;
	}
	ul {
		padding-left: 18px;
	}
	.search {
		margin: 12px 0 18px;
		display: grid;
		gap: 6px;
	}
	.error-box, details {
		margin-bottom: 12px;
	}
	summary {
		padding: 13px 16px;
		cursor: pointer;
	}
	summary > * {
		display: inline-block;
		margin-right: 10px;
	}
	summary b {
		font-size: 14px;
	}
	.item {
		margin-top: 12px;
		border-top: 1px solid var(--hairline);
		padding-top: 12px;
	}
	.summary {
		white-space: pre-line;
		margin-bottom: 0;
	}
	.public :global(svg) {
		display: inline;
	}
	.pair {
		display: grid;
		grid-template-columns: 72px 1fr 1fr;
		gap: 4px 8px;
		margin-top: 8px;
	}
	@container (max-width: 570px) {
		.pair {
			grid-template-columns: 68px 1fr;
		}
		.pair span:last-child {
			grid-column: 2;
		}
	}
</style>
