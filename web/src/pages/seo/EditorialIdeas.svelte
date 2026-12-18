<script>
	import { untrack } from 'svelte';
	import { isAdmin } from '../../lib/state.svelte.js';
	import { langName, num, plural } from '../../lib/format.js';
	import { position } from '../../lib/seo.js';
	import { to } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';
	import EditorialEvidence from './EditorialEvidence.svelte';

	let { platform = false, site, ideas, calendar, day, save, loading, paused } = $props();

	const states = {
		pending: 'На рассмотрении',
		approved: 'Одобрено',
		drafted: 'Черновик сохранён',
		declined: 'Отклонено'
	};
	const priorities = ['Высокий', 'Средний', 'Низкий'];
	const status = (t) => t.status || 'pending';
	const count = (n) => num(n) + ' ' + plural(n, 'тема', 'темы', 'тем');

	// The range is set by the plan. UTC keeps Monday aligned even across DST.
	const start = $derived(Date.parse(calendar?.from));
	const days = $derived(Number.isFinite(start)
		? Array.from({ length: 30 }, (_, i) => new Date(start + i * 86400000).toISOString().slice(0, 10))
		: []);
	const monday = $derived((new Date(start).getUTCDay() + 6) % 7 + 1);

	let filter = $state('');
	let search = $state('');
	const matching = $derived.by(() => {
		const term = search.trim().toLowerCase();
		return ideas.filter((t) => (!filter || status(t) === filter) &&
			(!term || [t.title, t.keyword, t.detail, t.source].some((s) => s?.toLowerCase().includes(term))))
			.sort((a, b) => a.date.localeCompare(b.date) || a.priority - b.priority);
	});
	const outside = $derived(matching.filter((t) => !days.includes(t.date)));
	// Keep the same brief in view after an update, even if its position changes.
	let when = $state('');
	let selected = $state('');
	const visible = $derived(when === 'outside' ? outside : when ? matching.filter((t) => t.date === when) : matching);
	const idx = $derived(Math.max(0, visible.findIndex((t) => t.id === selected)));
	const task = $derived(visible[idx]);
	// what the admin typed stays while the same brief is shown: a reloaded plan (after «Обновить»
	// or a conflict) brings a new object of the same brief, not another brief
	const taskId = $derived(task?.id);
	let mode = $derived((void taskId, ''));
	let reason = $derived.by(() => (void taskId, untrack(() => task?.reason ?? '')));
	let date = $derived.by(() => (void taskId, untrack(() => (days.includes(task?.date) ? task.date : days[0]))));

	function selectDay(value = '') {
		when = value;
		selected = '';
	}

	async function decide(next, message, due = task.date) {
		const id = task.id;
		selected = id;
		if (await save({ id, status: next, date: due, reason: next === 'declined' ? reason.trim() : '' }, message)) {
			mode = '';
			if (filter && filter !== next) filter = '';
			if (when) when = days.includes(due) ? due : 'outside';
		}
	}
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Темы статей на 30 дней</h2>
		{#if days.length}<span class="muted">{day(days[0])} — {day(days.at(-1))}</span>{/if}
	</div>
	<div class="panel-body">
		<p class="muted">
			{#if paused}
				Подбор тем и подготовка текстов приостановлены в правилах бренда.
			{:else}
				ИИ готовит до одного текста в день по одобренным темам. Сохранение и публикация — в редакторе статей.
			{/if}
		</p>
		{#if days.length || ideas.length}
			<div class="layout">
				<div>
					<select class="select" aria-label="Статус темы" bind:value={filter} onchange={() => selectDay()} disabled={loading || !ideas.length}>
						<option value="">Все темы · {num(ideas.length)}</option>
						{#each Object.entries(states) as [key, title]}
							<option value={key}>{title} · {num(ideas.filter((t) => status(t) === key).length)}</option>
						{/each}
					</select>
					{#if days.length}
						<div class="month num" role="group" aria-label="Календарь тем">
							{#each ['Пн', 'Вт', 'Ср', 'Чт', 'Пт', 'Сб', 'Вс'] as weekday}
								<span class="muted">{weekday}</span>
							{/each}
							{#each days as d, i}
								{@const items = matching.filter((t) => t.date === d)}
								<button class="cell" style:grid-column={i === 0 ? monday : undefined}
									title={[day(d), ...items.map((t) => t.title)].join('\n')}
									aria-label="{day(d)} · {count(items.length)}" aria-pressed={when === d}
									disabled={!items.length || loading} onclick={() => selectDay(when === d ? '' : d)}>
									{Number(d.slice(-2))}
									{#if items.length > 1}<b>{items.length}</b>{:else if items.length}<span class="mark-day"></span>{/if}
								</button>
							{/each}
						</div>
						<div class="row">
							<button class="btn small" aria-pressed={!when} disabled={loading} onclick={() => selectDay()}>Все даты · {num(matching.length)}</button>
							{#if outside.length}
								<button class="btn small" aria-pressed={when === 'outside'} disabled={loading} onclick={() => selectDay('outside')}>Вне периода · {num(outside.length)}</button>
							{/if}
						</div>
					{/if}
				</div>
				<div class="agenda">
					<div class="row">
						<input type="search" class="input" placeholder="Тема или поисковый запрос" aria-label="Поиск по темам" bind:value={search} oninput={() => selectDay()} disabled={loading || !ideas.length} />
						{#if visible.length > 1}
							<div class="row">
								<button class="btn icon" disabled={loading || idx === 0} onclick={() => selected = visible[idx - 1].id} aria-label="Предыдущая тема"><Icon d={I.left} /></button>
								<span class="num muted">{idx + 1} из {num(visible.length)}</span>
								<button class="btn icon" disabled={loading || idx === visible.length - 1} onclick={() => selected = visible[idx + 1].id} aria-label="Следующая тема"><Icon d={I.right} /></button>
							</div>
						{/if}
					</div>
					{#if task}
						{@const state = status(task)}
						<article>
							<div class="row muted">
								<span class="pill" class:accent={state === 'pending'} class:ok={state === 'approved' || state === 'drafted'}>{states[state]}</span>
								{#if state === 'approved' && task.draftReady}<span class="pill accent">Текст готов</span>{/if}
								<time datetime={task.date}>{day(task.date)}</time>
								<span>{priorities[task.priority]} приоритет</span>
								{#if task.lang}<span title={langName(task.lang)}>{task.lang.toUpperCase()}</span>{/if}
							</div>
							<h3 aria-live="polite">{task.title}</h3>
							{#if task.keyword}<div><span class="muted">Запрос</span> · {task.keyword}</div>{/if}
							{#if task.impressions != null}
								<div class="row muted num">
									<span>Google за 28 дней</span>
									<span>Показы {num(task.impressions)}</span>
									<span>Клики {num(task.clicks)}</span>
									<span>Позиция {position(task.position)}</span>
								</div>
								<div class="muted">Данные Search Console по совпадению с запросом существующей страницы за 28 дней.</div>
							{:else}
								<div class="muted">По этому запросу нет сопоставимых данных Search Console. Спрос пока не подтверждён.</div>
							{/if}
							{#if task.detail}<div class="detail">{task.detail}</div>{/if}
							{#if task.source}<div class="muted">{task.source}</div>{/if}
							<EditorialEvidence evidence={task.evidence} />
							{#if platform}
								<a class="link" href={to(`/editorial/${site.key}/covers?idea=${encodeURIComponent(task.id)}`)}>Создать обложку →</a>
							{/if}
							{#if state === 'declined' && task.reason}<div>Причина отказа · {task.reason}</div>{/if}
							{#if state === 'approved' && task.draftError}
								<div class="error-box">Не удалось подготовить текст. {task.draftError}</div>
							{/if}
							{#if state === 'drafted' && task.article}
								<a class="btn" href={to(`/articles/${site.key}/${task.article}`)}>Открыть статью</a>
							{:else if isAdmin() && state !== 'drafted'}
								{#if mode === 'decline'}
									<label class="field">
										<span class="label">Причина отказа · необязательно</span>
										<textarea class="textarea" rows="2" maxlength="300" bind:value={reason} disabled={loading}></textarea>
									</label>
									<div class="row">
										<button class="btn danger" disabled={loading} onclick={() => decide('declined', 'Тема отклонена')}>Отклонить тему</button>
										<button class="btn" disabled={loading} onclick={() => mode = ''}>Отмена</button>
									</div>
								{:else if mode === 'move'}
									<div class="row">
										<input class="input" type="date" aria-label="Новая дата" min={calendar.from} max={calendar.to} bind:value={date} disabled={loading} />
										<button class="btn primary" disabled={loading || date === task.date || !days.includes(date)}
											onclick={() => decide(state, 'Дата изменена', date)}>Сохранить дату</button>
										<button class="btn" disabled={loading} onclick={() => mode = ''}>Отмена</button>
									</div>
								{:else}
									<div class="row">
										{#if state === 'declined'}
											<button class="btn" disabled={loading} onclick={() => decide('pending', 'Тема возвращена в план')}>Вернуть в план</button>
										{:else}
											{#if state === 'approved'}
												<a class="btn primary" href={to(`/articles/${site.key}/new?idea=${encodeURIComponent(task.id)}`)}>
													<Icon d={I.edit} size={15} />{task.draftReady ? 'Проверить текст' : 'Написать вручную'}
												</a>
											{:else}
												<button class="btn primary" disabled={loading} onclick={() => decide('approved', 'Тема одобрена')}>
													<Icon d={I.check} size={15} />Одобрить
												</button>
											{/if}
											{#if days.length}
												<button class="btn" disabled={loading} onclick={() => mode = 'move'}><Icon d={I.calendar} size={15} />Перенести</button>
											{/if}
											<button class="btn ghost danger" disabled={loading} onclick={() => mode = 'decline'}>Отклонить</button>
										{/if}
									</div>
								{/if}
							{/if}
						</article>
					{:else if !ideas.length}
						<div class="empty">Новых тем пока нет. Здесь появятся предложения с поисковыми запросами и ссылками на источники.</div>
					{:else}
						<div class="empty">Темы не найдены.</div>
						<button class="btn" onclick={() => { filter = ''; search = ''; selectDay(); }}>Показать все темы</button>
					{/if}
				</div>
			</div>
		{:else}
			<span class="muted">Новых тем пока нет.</span>
		{/if}
	</div>
</section>

<style>
	.panel { margin-bottom: 14px; }
	p { margin: 0 0 14px; }
	.layout {
		display: grid;
		grid-template-columns: minmax(280px, 30%) minmax(0, 1fr);
		gap: 18px;
	}
	.month {
		display: grid;
		grid-template-columns: repeat(7, minmax(0, 1fr));
		gap: 4px;
		margin: 12px 0;
		text-align: center;
		font-size: 12px;
	}
	.cell {
		position: relative;
		border: 1px solid transparent;
		border-radius: 8px;
		padding: 0;
		min-height: 36px;
		background: var(--accent-wash);
		color: var(--accent-text);
		font-size: 13px;
		cursor: pointer;
	}
	.cell:disabled {
		cursor: default;
		background: var(--card-2);
		color: var(--muted);
	}
	.cell:not(:disabled):hover { border-color: var(--accent); }
	.mark-day {
		position: absolute;
		left: 50%;
		bottom: 3px;
		width: 4px;
		height: 4px;
		border-radius: 50%;
		transform: translateX(-50%);
		background: currentColor;
	}
	.cell b {
		position: absolute;
		top: 0;
		right: 3px;
		font-size: 10px;
	}
	[aria-pressed='true'], .btn[aria-pressed='true']:hover {
		background: var(--accent);
		color: white;
	}
	.row {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 8px 10px;
	}
	.input { flex: 1 1 180px; min-width: 0; }
	.input[type='date'] { max-width: 185px; }
	.agenda { border-left: 1px solid var(--hairline); padding-left: 18px; }
	article {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 8px;
		margin-top: 16px;
	}
	article > .btn { justify-self: start; }
	article > .row:last-child { margin-top: 6px; }
	h3 { font-size: 17px; }
	.detail { white-space: pre-line; }
	@container (max-width: 705px) {
		.layout { grid-template-columns: minmax(0, 1fr); gap: 14px; }
		.agenda {
			border-left: none;
			padding-left: 0;
			border-top: 1px solid var(--hairline);
			padding-top: 14px;
		}
	}
</style>
