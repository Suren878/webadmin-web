<script>
	import { untrack } from 'svelte';
	import { api, serverApi } from '../../lib/api.js';
	import { planPath } from '../../lib/editorial.js';
	import { langName } from '../../lib/format.js';
	import { to } from '../../lib/router.svelte.js';
	import { isAdmin, toast } from '../../lib/state.svelte.js';
	import { checkArticle, describe } from '../../../../kit/src/seo-lint.js';

	let { site, plan } = $props();

	const active = $derived(isAdmin() && plan?.available && plan.strategyEnabled && plan.server === site.serverId
		&& plan.site === site.id && Object.keys(plan.automation ?? {}).length > 0);
	const path = $derived(planPath(site) + '/publications');
	const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
	const format = new Intl.DateTimeFormat('ru-RU', {
		day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit', timeZoneName: 'shortOffset'
	});
	const status = {
		scheduled: 'Запланирована', due: 'Ждёт публикации', published: 'Опубликовано', unscheduled: 'Снята на сайте',
		changed: 'Текст изменился', different: 'На сайте другая версия', missing: 'Статья не найдена', unavailable: 'Нет ответа с сайта'
	};
	const hint = {
		due: 'Время вышло, а сайт её ещё не опубликовал. Проверьте, что сервер сайта работает.',
		changed: 'Текст изменился после проверки, поэтому сайт её не опубликует. Отмените дату и проверьте новую версию.',
		unscheduled: 'На сайте статья снова черновик и сама не выйдет. Отмените дату и поставьте новую.'
	};

	let queue = $state.raw(null);
	let drafts = $state.raw(null);
	let review = $state.raw(null);
	let lang = $state('');
	let when = $state('');
	let approved = $state(false);
	let removing = $state(null);
	let busy = $state(false);
	let error = $state('');
	let now = $state(Date.now());
	let controller;

	function unix(local) {
		const date = new Date(local);
		if (!Number.isFinite(date.getTime())) return null;
		// Native dates silently roll a non-existent wall time forward at a DST change.
		const wall = new Date(date.getTime() - date.getTimezoneOffset() * 60000);
		return wall.toISOString().slice(0, 16) === local ? date.getTime() / 1000 : null;
	}
	const at = $derived(unix(when));
	const text = $derived(review?.texts[lang]);
	const issues = $derived(review ? Object.entries(review.texts).flatMap(([code, t]) =>
		checkArticle({ ...t, faq: t.faq_items }, {
			slug: review.slug, source: code === review.source, origin: site.manifest?.origin,
			tool: review.tool, tools: site.manifest ? Object.keys(site.manifest.tools ?? {}) : undefined
		}).map((i) => ({ ...i, codeLang: code }))) : []);
	const errors = $derived(issues.filter((i) => i.level === 'error'));
	const ready = $derived(approved && at && at * 1000 > now && !errors.length);

	async function run(work) {
		controller?.abort();
		controller = new AbortController();
		const { signal } = controller;
		busy = true;
		error = '';
		removing = null;
		try {
			await work(signal);
		} catch (e) {
			if (!signal.aborted) error = e.message;
		} finally {
			if (!signal.aborted) busy = false;
		}
	}

	function clearReview() {
		review = drafts = null;
		when = error = '';
		approved = false;
	}

	async function readQueue(signal, page = 1) {
		const result = await api(`${path}?page=${page}`, { signal });
		if (!signal.aborted) queue = result;
	}

	$effect(() => {
		void path;
		if (!active) return;
		untrack(() => {
			queue = null;
			clearReview();
			run(readQueue);
		});
		const timer = setInterval(() => now = Date.now(), 15000);
		return () => {
			controller?.abort();
			clearInterval(timer);
		};
	});

	function choose(page = 1) {
		run(async (signal) => {
			const params = new URLSearchParams({ site: site.id, status: 'draft', per: '25', page: String(page) });
			const data = await serverApi(site.serverId, `articles?${params}`, { signal });
			if (signal.aborted) return;
			drafts = { ...data, items: data.items.filter((a) => a.site === site.id && a.status === 'draft') };
		});
	}

	function inspect(id) {
		run(async (signal) => {
			const data = await api(`${path}?article=${id}`, { signal });
			if (signal.aborted) return;
			if (data.article !== id || data.source !== site.manifest?.defaultLang) throw new Error('Проект изменился. Обновите страницу.');
			if (data.revision !== queue.revision) throw new Error('Очередь изменилась. Обновите список.');
			clearReview();
			lang = data.source;
			review = data;
		});
	}

	function change(body) {
		run(async (signal) => {
			await api(path, { method: 'POST', body: { ...body, revision: queue.revision }, signal });
			if (signal.aborted) return;
			const adding = body.action === 'schedule';
			toast(adding ? 'Запланировано: сайт опубликует статью сам' : 'Статья убрана из очереди');
			clearReview();
			const page = adding ? 1 : queue.page;
			queue = null;
			await readQueue(signal, page);
		});
	}

	function schedule() {
		if (!ready || busy || review.at) return;
		change({ action: 'schedule', article: review.article, at, version: review.version, reviewed: approved });
	}
</script>

{#if active}
	<section class="panel" aria-busy={busy}>
		<header class="panel-head">
			<h2>Очередь публикаций{#if queue} <span class="muted num">· {queue.total}</span>{/if}</h2>
			<div class="line">
				{#if review || drafts}
					<button class="btn small" disabled={busy} onclick={clearReview}>К очереди</button>
				{:else}
					<button class="btn small ghost" disabled={busy} onclick={() => run((s) => readQueue(s, queue?.page))}>Обновить</button>
					<button class="btn small" disabled={busy || !queue} onclick={() => choose()}>Выбрать черновик</button>
				{/if}
			</div>
		</header>
		<div class="panel-body">
			<p class="muted">В указанное время сервер сайта сам опубликует статью и сообщит о ней поисковикам через IndexNow. Выйдет именно проверенная версия: если до даты сохранить правку текста или адреса, публикация отменится. Время указано для {zone}.</p>
			{#if busy}<span class="spinner" role="status" aria-label="Загрузка"></span>{/if}
			{#if error}<div class="error-box" role="alert">{error}</div>{/if}
			{#if review}
				<div class="line">
					<b>№{review.article} · {review.title}</b>
					<span class="muted">{review.type} / {review.slug}{review.tool ? ' · ' + review.tool : ''}</span>
				</div>
				<div class="line languages">
					{#each Object.keys(review.texts) as code}
						<button class="btn small" aria-pressed={lang === code} onclick={() => lang = code}>
							{langName(code)}{code === review.source ? ' · оригинал' : ''}
						</button>
					{/each}
				</div>
				<div class="preview" role="region" aria-label="Сохранённый текст">
					<div class="muted">Версия {text.version} · {text.title}</div>
					<p>{text.description}</p>
					{#if text.keywords}<p class="muted">{text.keywords}</p>{/if}
					<h3>{text.h1}</h3>
					<p>{text.lead}</p>
					<div class="body">{text.body}</div>
					{#each text.faq_items as faq}<p><b>{faq.q}</b><br />{faq.a}</p>{/each}
				</div>
				{#if issues.length}
					<details open={errors.length > 0}>
						<summary>SEO-проверка · ошибок {errors.length} · предупреждений {issues.length - errors.length}</summary>
						<ul>
							{#each [...errors, ...issues.filter((i) => i.level === 'warning')] as issue}
								<li class:failure={issue.level === 'error'}>{issue.codeLang.toUpperCase()} · {describe(issue, 'ru')}</li>
							{/each}
						</ul>
					</details>
				{:else}
					<p class="muted">SEO-проверка пройдена для всех сохранённых языков.</p>
				{/if}
				{#if errors.length}
					<p>Исправьте ошибки перед выпуском. <a class="link" href={to(`/articles/${site.key}/${review.article}`)}>Исправить в редакторе</a></p>
				{:else if review.at}
					<div class="line">
						<b>{format.format(review.at * 1000)}</b>
						<span class="muted">Сайт опубликует её сам.</span>
						<a class="link" href={to(`/articles/${site.key}/${review.article}`)}>Открыть в редакторе</a>
					</div>
				{:else}
					<div class="line">
						<label class="field">
							<span class="label">Дата и время выпуска</span>
							<input class="input" type="datetime-local" bind:value={when} oninput={() => approved = false} disabled={busy} />
						</label>
						{#if when && (!at || at * 1000 <= now)}
							<span class="failure">Выберите время в будущем.</span>
						{:else if at}
							<span>{format.format(at * 1000)}</span>
						{/if}
					</div>
					<label class="confirm">
						<input type="checkbox" bind:checked={approved} disabled={busy || !at || at * 1000 <= now} />
						Текст проверен. Одобряю эту версию для выпуска.
					</label>
					<button class="btn primary" disabled={busy || !ready} onclick={schedule}>Запланировать публикацию</button>
				{/if}
			{:else if drafts}
				{#each drafts.items as draft (draft.id)}
					<div class="row">
						<div><b>{draft.title || draft.slug}</b><div class="muted">№{draft.id} · {draft.slug}</div></div>
						<button class="btn small" disabled={busy} onclick={() => inspect(draft.id)}>Проверить текст</button>
					</div>
				{:else}
					<p>Здесь появятся сохранённые черновики. <a class="link" href={to(`/articles/${site.key}/new`)}>Создать статью</a></p>
				{/each}
				{@render pages(drafts.page, Math.ceil(drafts.total / drafts.per), choose)}
			{:else if queue}
				{#each queue.items as row (row.article)}
					{@const state = row.status === 'scheduled' && row.at * 1000 <= now ? 'due' : row.status}
					<div class="row">
						<div>
							<b>{row.title || 'Статья №' + row.article}</b>
							<div class="line meta">
								<time class="num" datetime={new Date(row.at * 1000).toISOString()}>{format.format(row.at * 1000)}</time>
								<span class="pill" class:ok={state === 'published'} class:accent={state === 'due'} class:warn={['missing', 'changed', 'different', 'unavailable', 'unscheduled'].includes(state)}>{status[state]}</span>
							</div>
							{#if hint[state]}<p class="muted">{hint[state]}</p>{/if}
						</div>
						<div class="line">
							{#if removing === row.article}
								<button class="btn small danger" disabled={busy} onclick={() => change({ action: 'cancel', article: row.article })}>{state === 'published' ? 'Убрать из очереди' : 'Отменить публикацию'}</button>
								<button class="btn small" onclick={() => removing = null}>Оставить</button>
							{:else}
								{#if state === 'scheduled' || state === 'due'}
									<button class="btn small" class:primary={state === 'due'} disabled={busy} onclick={() => inspect(row.article)}>Проверить текст</button>
								{/if}
								<button class="btn small ghost" disabled={busy} onclick={() => removing = row.article}>{state === 'published' ? 'Готово' : 'Отменить дату'}</button>
							{/if}
						</div>
					</div>
				{:else}
					<p>В очереди пока нет статей.</p>
				{/each}
				{@render pages(queue.page, queue.pages, (p) => run((s) => readQueue(s, p)))}
			{/if}
		</div>
	</section>
{/if}

{#snippet pages(page, total, load)}
	{#if total > 1}
		<div class="line pager">
			<button class="btn small" disabled={busy || page <= 1} onclick={() => load(page - 1)}>Назад</button>
			<span class="muted num">{page} из {total}</span>
			<button class="btn small" disabled={busy || page >= total} onclick={() => load(page + 1)}>Дальше</button>
		</div>
	{/if}
{/snippet}

<style>
	.panel { margin-bottom: 12px; overflow-wrap: anywhere; }
	p, details { margin: 6px 0 12px; }
	.line, .row { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }
	.row { border-top: 1px solid var(--hairline); padding: 12px 0; justify-content: space-between; }
	.row > div:first-child { flex: 1 1 250px; min-width: 0; }
	.meta { margin-top: 5px; font-size: 13px; }
	.languages { margin: 12px 0; }
	[aria-pressed='true'] { background: var(--accent-soft); color: var(--accent-text); border-color: transparent; }
	.preview { max-height: 42vh; overflow: auto; padding: 14px; background: var(--card-2); border-radius: 9px; }
	.body { white-space: pre-wrap; line-height: 1.6; }
	summary { font-weight: 550; cursor: pointer; }
	ul { padding-left: 20px; }
	.failure { color: var(--danger); }
	.field { min-width: 0; }
	.confirm { display: flex; align-items: flex-start; gap: 8px; margin: 12px 0; cursor: pointer; }
	.confirm input { flex: none; margin-top: 3px; }
	@container (max-width: 490px) {
		.row { align-items: flex-start; flex-direction: column; }
		.row > div:first-child { flex: auto; }
	}
</style>
