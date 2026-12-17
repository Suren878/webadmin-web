<script>
	import { onDestroy, untrack } from 'svelte';
	import { langName, num } from '../../lib/format.js';
	import { shortDate } from '../../lib/seo.js';
	import { query, setQuery, to } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let { site, tasks, pageLink, day, strategy } = $props();

	const actions = {
		inspect: 'Индексация',
		link: 'Перелинковка',
		refresh: 'Обновление',
		translate: 'Перевод',
		write: 'Новая статья',
		architect: 'Структура разделов',
		overlap: 'Пересечение запросов',
		strategist: 'Стратегия',
		review: 'Проверка',
		watch: 'Наблюдение'
	};
	const priorities = ['Высокий', 'Средний', 'Низкий'];
	const limit = 12;
	const q = $derived(query());
	const action = $derived(kinds.includes(q.get('action')) ? q.get('action') : '');
	const lang = $derived(langs.includes(q.get('lang')) ? q.get('lang') : '');
	const priority = $derived(priorities.some((_, i) => String(i) === q.get('priority')) ? q.get('priority') : '');
	const text = $derived(q.get('q') || '');
	const when = $derived(tasks.some((t) => t.date === q.get('date')) ? q.get('date') : '');
	const kinds = $derived([...new Set(tasks.map((t) => t.action))]);
	const langs = $derived([...new Set(tasks.map((t) => t.lang).filter(Boolean))].sort());
	const year = String(new Date().getFullYear());
	const editor = (task) => to(`/articles/${site.key}/${task.article}` + (task.lang ? '?lang=' + encodeURIComponent(task.lang) : ''));

	let search = $state('');
	let timer;
	$effect(() => {
		if (untrack(() => search.trim()) !== text) search = text;
	});
	function typed(value) {
		search = value;
		clearTimeout(timer);
		timer = setTimeout(() => setQuery({ q: search.trim() }), 300);
	}
	onDestroy(() => clearTimeout(timer));
	function reset() {
		clearTimeout(timer);
		search = '';
		setQuery({ action: null, priority: null, lang: null, date: null, q: null });
	}

	// Calendar counts follow filters but ignore the selected date, so other days stay one click away.
	const matching = $derived.by(() => {
		const term = text.toLowerCase();
		return tasks.filter((t) =>
			(!action || action === t.action) &&
			(!lang || lang === t.lang) &&
			(!priority || priority === String(t.priority)) &&
			(!term || [t.title, t.detail, t.path, t.related, t.source].some((v) => v?.toLowerCase().includes(term)))
		).sort((a, b) => a.priority - b.priority || a.date.localeCompare(b.date));
	});
	const dates = $derived.by(() => {
		const counts = new Map();
		for (const { date } of matching) counts.set(date, (counts.get(date) || 0) + 1);
		counts.delete('');
		if (when && !counts.has(when)) counts.set(when, 0);
		return [...counts.entries()].sort(([a], [b]) => a.localeCompare(b));
	});
	const filtered = $derived(when ? matching.filter((t) => t.date === when) : matching);
	let shown = $derived(Math.min(limit, filtered.length));
</script>

<section class="panel">
	<div class="panel-head">
		<h2>{strategy ? 'Задачи по страницам' : 'Задачи'} <span class="muted num" aria-live="polite">{num(filtered.length)} из {num(tasks.length)}</span></h2>
		{#if when || action || priority || lang || text}
			<button class="btn small ghost" onclick={reset}><Icon d={I.x} size={14} />Сбросить фильтры</button>
		{/if}
	</div>
	<div class="panel-body">
		{#if tasks.length}
			<div class="filters">
				<input class="input" type="search" value={search} oninput={(e) => typed(e.currentTarget.value)} aria-label="Поиск по задачам" placeholder="Задача, адрес или источник" />
				<select class="select" aria-label="Вид работы" value={action} onchange={(e) => setQuery({ action: e.currentTarget.value })}>
					<option value="">Все виды работ</option>
					{#each kinds as k}<option value={k}>{actions[k] ?? k}</option>{/each}
				</select>
				<select class="select" aria-label="Приоритет" value={priority} onchange={(e) => setQuery({ priority: e.currentTarget.value })}>
					<option value="">Все приоритеты</option>
					{#each priorities as p, i}<option value={String(i)}>{p}</option>{/each}
				</select>
				<select class="select" aria-label="Язык" value={lang} onchange={(e) => setQuery({ lang: e.currentTarget.value })}>
					<option value="">Все языки</option>
					{#each langs as l}<option value={l}>{langName(l)} · {l}</option>{/each}
				</select>
			</div>
			{#if dates.length}
				<div class="line calendar" role="group" aria-label="Календарь задач">
					<Icon d={I.calendar} size={17} />
					<button class="btn" aria-pressed={!when} onclick={() => setQuery({ date: null })}>Все даты <b>{num(matching.length)}</b></button>
					{#each dates as [d, count]}
						<button class="btn" title={day(d)} aria-pressed={when === d} onclick={() => setQuery({ date: d })}>
							{d.startsWith(year + '-') && day(d) !== '—' ? shortDate(d + 'T12:00:00') : day(d)} <b>{num(count)}</b>
						</button>
					{/each}
				</div>
			{/if}
			{#each filtered.slice(0, shown) as task (task.id)}
				<article>
					<div class="line muted">
						<span class="pill" class:warn={task.priority === 0} class:accent={task.priority === 1}>{priorities[task.priority]} приоритет</span>
						<b>{actions[task.action] ?? task.action}</b>
						{#if task.lang}<span title={langName(task.lang)}>{task.lang.toUpperCase()}</span>{/if}
						{#if task.source}<span>{task.source}</span>{/if}
						<time datetime={task.date}>{day(task.date)}</time>
					</div>
					<h3>{task.title}</h3>
					{#if task.detail}<p>{task.detail}</p>{/if}
					{#if task.path || task.related}
						<div class="line paths">
							{#if task.path}{@render pageLink(task.path)}{/if}
							{#if task.related}<span class="muted">Связано с</span>{@render pageLink(task.related)}{/if}
						</div>
					{/if}
					<div class="line">
						{#if task.article}
							<a class="btn small" href={editor(task)}><Icon d={I.edit} size={14} />Редактор статьи</a>
						{/if}
						{#if task.path}
							<a class="btn small" href={to(`/seo/${site.key}?page=${encodeURIComponent(task.path)}`)}><Icon d={I.growth} size={14} />Отчёт Google</a>
						{/if}
					</div>
				</article>
			{:else}
				<div class="empty">По выбранным фильтрам задач нет.</div>
			{/each}
			{#if shown < filtered.length}
				<button class="btn" onclick={() => shown += limit}>Показать ещё {Math.min(limit, filtered.length - shown)}</button>
			{/if}
		{:else}
			<p class="muted">{strategy ? 'Для страниц пока нет задач.' : 'В плане пока нет задач.'} <a class="link" href={to(`/seo/${site.key}`)}>Что улучшить в Google →</a></p>
		{/if}
	</div>
</section>

<style>
	.filters {
		display: grid;
		grid-template-columns: minmax(210px, 2fr) 1.15fr 1.1fr 1fr;
		gap: 8px;
	}
	.filters > * {
		min-width: 0;
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 12px;
	}
	.calendar {
		gap: 6px;
		margin-top: 12px;
		max-height: 146px;
		overflow: auto;
		padding: 3px;
		color: var(--muted);
	}
	.calendar b {
		font-variant-numeric: tabular-nums;
		background: var(--fill);
		padding: 0 5px;
		border-radius: 5px;
		font-size: 12px;
	}
	[aria-pressed='true'] {
		background: var(--accent-soft);
		color: var(--accent-text);
		border-color: transparent;
	}
	article {
		border-top: 1px solid var(--hairline);
		margin-top: 14px;
		padding-top: 14px;
	}
	time {
		margin-left: auto;
	}
	h3 {
		margin: 8px 0 4px;
		font-size: 15px;
	}
	p {
		margin: 4px 0;
		white-space: pre-line;
	}
	.paths {
		margin: 8px 0 10px;
	}
	article + button {
		margin-top: 16px;
	}
	@container (max-width: 750px) {
		.filters {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		time {
			margin-left: 0;
		}
	}
	@container (max-width: 355px) {
		.filters {
			grid-template-columns: 1fr;
		}
	}
</style>
