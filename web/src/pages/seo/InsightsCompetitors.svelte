<script>
	import { shortDate } from '../../lib/seo.js';
	import { num } from '../../lib/format.js';
	import { to } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';
	import EditorialEvidence from './EditorialEvidence.svelte';

	let { site, report, tracked, edit } = $props();

	let term = $state('');
	let domain = $state('');
	let when = $state('');
	let kind = $state('all');
	const runs = $derived(report.runs);
	const items = $derived(report.items);
	const dates = $derived(new Set(items.map((r) => r.date)));
	const domains = $derived([...new Set([...tracked, ...items.map((r) => r.host)])]);
	const pages = $derived(new Set(items.map((r) => r.evidence[0])));
	const current = $derived(runs.find((r) => r.date === when));
	const latest = $derived(runs.find((r) => !r.error));
	const search = $derived(term.trim().toLowerCase());
	const matches = (host, name) => !name || host === name || host.endsWith('.' + name);
	const watching = (host) => tracked.some((name) => matches(host, name));
	const filtered = $derived(items.filter((r) => (!when || when === r.date) && matches(r.host, domain) &&
		(kind === 'all' || kind === 'new' && !r.previous || kind === 'repeat' && r.previous ||
		 kind === 'similar' && r.similar || kind === 'other' && !r.similar || kind === 'tracked' && watching(r.host)) &&
		[r.host, r.keyword, r.title, r.signal, r.angle, r.detail, r.similar?.title, ...r.evidence]
			.join(' ').toLowerCase().includes(search)));
	let limit = $derived((void filtered, 8));

	function reset() {
		term = domain = when = '';
		kind = 'all';
	}
</script>

<section class="panel">
	<div class="panel-head">
		<h2>История исследований за {report.days} дней</h2>
		<a class="link" href={to('/editorial/' + site.key + '/agents')}>Запуски агентов →</a>
	</div>
	<div class="panel-body">
		{#if runs.length}
			<div class="summary">
				<span>Проверок <b>{num(runs.length)}</b></span>
				<span>Разных страниц в списке <b>{num(pages.size)}</b></span>
				{#if latest}
					<span>Новых источников за {shortDate(latest.date)} <b>{latest.fresh}</b></span>
					<span>Повторных <b>{latest.count - latest.fresh}</b></span>
				{/if}
			</div>
			<div class="timeline" role="group" aria-label="Последние проверки">
				{#each runs.slice(0, 12) as run}
					<button class:failed={run.error} aria-pressed={run.date === when} onclick={() => when = run.date === when ? '' : run.date}>
						<span>{shortDate(run.date)}</span>
						{#if run.error}
							<b>Ошибка</b>
						{:else}
							<b>{run.count} <span>найдено</span></b>
							<span class="bar" style:--new={run.fresh * 100 / 3 + '%'} style:--total={run.count * 100 / 3 + '%'}></span>
						{/if}
					</button>
				{/each}
			</div>
			<p class="muted">
				<span class="key"></span> Впервые в истории
				<span class="key repeat"></span> Повторно
				· Сравнение по адресу страницы. Дата относится к проверке. Изменения текста и дату публикации конкурента нужно сверить с источником.
			</p>
		{:else}
			<div class="muted">Здесь появятся страницы конкурентов, темы и предложения для собственных материалов, когда агент завершит первую проверку.</div>
		{/if}
		{#if report.partial}<p class="note">В списке доступны последние находки. Итоги проверок учитывают все сохранённые результаты за период.</p>{/if}
	</div>
</section>

{#if runs.length}
	<section class="panel">
		<div class="panel-head">
			<h2>Темы и источники · {num(filtered.length)}</h2>
			{#if term || domain || when || kind !== 'all'}<button class="btn small" onclick={reset}>Сбросить фильтры</button>{/if}
		</div>
		<div class="panel-body">
			<div class="tools">
				<input class="input" type="search" aria-label="Найти тему или страницу" bind:value={term} placeholder="Найти тему или страницу" />
				<select class="select" aria-label="Домен" bind:value={domain}>
					<option value="">Все домены</option>
					{#each domains as host}<option value={host}>{host}</option>{/each}
				</select>
				<select class="select" aria-label="Тип находки" bind:value={kind}>
					<option value="all">Все находки</option>
					<option value="tracked">Домены из списка</option>
					<option value="new">Новые источники</option>
					<option value="repeat">Повторные источники</option>
					<option value="similar">Есть похожая статья</option>
					<option value="other">Без совпадений</option>
				</select>
				<select class="select" aria-label="Дата проверки" bind:value={when}>
					<option value="">Все даты</option>
					{#each runs as run}<option value={run.date}>{run.date}</option>{/each}
				</select>
			</div>
			{#each filtered.slice(0, limit) as row}
				<article>
					<div class="heading">
						<button class="host" onclick={() => domain = row.host}>{row.host}</button>
						{#if !row.previous}
							<span class="pill ok">Новый источник</span>
						{:else}
							<span class="pill">Повторно</span>
							<span class="muted">Впервые {shortDate(row.first)}{row.previous !== row.first ? ', ранее ' + shortDate(row.previous) : ''}</span>
						{/if}
						{#if watching(row.host)}
							<span class="marker">В списке</span>
						{:else if edit}
							<button class="btn small" onclick={() => edit(row.host)}><Icon d={I.plus} size={13} />Отслеживать</button>
						{/if}
						<time class="muted" datetime={row.date}>{row.date}</time>
					</div>
					<h3>{row.title}</h3>
					<div class="muted">Предложенный запрос · {row.keyword}</div>
					{#if row.detail}
						<p>{row.detail}</p>
					{:else}
						<div class="compare">
							<div><b>Что есть у конкурента</b><p>{row.signal}</p></div>
							<div><b>Чем дополнить тему</b><p>{row.angle}</p></div>
						</div>
					{/if}
					<div class="ours">
						{#if row.similar}
							<span class="muted">Похожий заголовок на сайте</span>
							<a class="link" href={to('/editorial/' + site.key + '/map?path=' + encodeURIComponent(row.similar.path))}>{row.similar.title} →</a>
							{#if row.similar.locked}<span class="pill warn">Зарезервировано</span>{/if}
						{:else}
							<span class="muted">Среди заголовков оригиналов нет близкого совпадения. Сверьте тему с содержанием статей.</span>
						{/if}
					</div>
					<EditorialEvidence evidence={row.evidence} />
				</article>
			{:else}
				<div class="empty">
					{#if current?.error}Не удалось завершить проверку. Подробности доступны в журнале запусков.
					{:else if current?.count === 0}За эту проверку нет подходящих источников.
					{:else if current && !dates.has(when)}Подробности проверки не вошли в последний отчёт.
					{:else}Нет источников по заданным условиям.{/if}
				</div>
			{/each}
			{#if filtered.length > limit}<button class="btn small" onclick={() => limit += 8}>Показать ещё {Math.min(8, filtered.length - limit)}</button>{/if}
		</div>
	</section>
{/if}

<style>
	.summary, .heading, .ours { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 12px; }
	.summary { gap: 6px 22px; color: var(--muted); }
	.summary b { font-size: 16px; margin-left: 3px; color: var(--text); }
	.timeline { display: flex; gap: 6px; overflow-x: auto; margin: 12px 0; padding: 3px; }
	.timeline button {
		cursor: pointer;
		padding: 8px 10px;
		min-width: 90px;
		border: 1px solid var(--hairline);
		background: transparent;
		border-radius: 9px;
		text-align: left;
	}
	.timeline button:hover { background: var(--hover); }
	.timeline button[aria-pressed='true'] { background: var(--accent-wash); border-color: var(--accent); }
	.timeline span { font-size: 12px; color: var(--muted); font-weight: 400; }
	.timeline b { display: block; margin-top: 3px; }
	.timeline .failed b { color: var(--danger); }
	.bar {
		display: block;
		border-radius: 4px;
		margin-top: 8px;
		height: 5px;
		background: linear-gradient(90deg, var(--accent) var(--new), var(--muted) var(--new) var(--total), var(--fill) var(--total));
	}
	.key { display: inline-block; height: 8px; width: 8px; border-radius: 50%; background: var(--accent); }
	.key.repeat { background: var(--muted); margin-left: 10px; }
	p { margin: 5px 0; }
	.tools { display: grid; grid-template-columns: minmax(0, 1fr) 22% 195px 145px; gap: 8px; margin-bottom: 12px; }
	article { border-top: 1px solid var(--hairline); padding: 16px 0; }
	time { margin-left: auto; }
	.host { padding: 0; background: none; border: 0; color: var(--accent-text); cursor: pointer; font-weight: 600; }
	.host:hover { text-decoration: underline; }
	.marker { color: var(--accent-text); font-size: 12px; }
	h3 { font-size: 16px; margin: 10px 0 2px; }
	.compare { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 16px; margin-top: 12px; }
	.ours { margin: 6px 0 10px; }
	@container (max-width: 740px) { .tools { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
	@container (max-width: 560px) { .compare { grid-template-columns: minmax(0, 1fr); gap: 6px; } }
	@container (max-width: 410px) { .tools { grid-template-columns: minmax(0, 1fr); } }
</style>
