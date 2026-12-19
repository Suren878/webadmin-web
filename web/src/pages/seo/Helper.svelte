<script>
	// The AI helper's work on a site: every edit as an experiment — what it changed and why, who
	// wrote and who checked it, what followed, and whether it stayed or was taken back. Two kinds
	// of tasks: an edit of a page search shows but rarely opens, and a link to a new article from
	// an older one close to it.
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { toast, isAdmin } from '../../lib/state.svelte.js';
	import { to } from '../../lib/router.svelte.js';
	import { num, pct, date } from '../../lib/format.js';
	import { position } from '../../lib/seo.js';

	/** @type {{ site: any }} */
	let { site } = $props();

	let data = $state(/** @type {any} */ (null));
	let ai = $state(/** @type {any} */ (null));
	let error = $state('');
	let busy = $state(0);
	let open = $state(/** @type {Record<number, boolean>} */ ({}));
	let kind = $state('');

	const base = $derived(`/ai/jobs/${site.serverId}/${encodeURIComponent(site.id)}`);
	async function load() {
		try {
			[data, ai] = await Promise.all([api(base, { quiet: true }), api('/ai', { quiet: true })]);
			error = '';
		} catch (e) {
			error = e.message;
		}
	}
	$effect(() => {
		void site.key;
		data = null;
		load();
	});
	onMount(() => {
		const t = setInterval(load, 20000);
		return () => clearInterval(t);
	});

	const STATE = {
		write: ['Ждёт модель', ''],
		review: ['Ждёт второго читателя', ''],
		ready: ['Ждёт вашего решения', 'accent'],
		applying: ['Ставится на сайт', 'accent'],
		applied: ['На сайте, идёт замер', 'accent'],
		kept: ['Осталась', 'ok'],
		reverted: ['Откатана', 'danger'],
		rejected: ['Не прошла', ''],
		failed: ['Сбой', 'warn']
	};
	const KIND = { edit: 'Правка', link: 'Ссылка' };
	const KINDS = [
		['', 'Все'],
		['edit', 'Правки'],
		['link', 'Ссылки на новые статьи']
	];
	const FIELD = { title: 'Заголовок (title)', description: 'Описание (description)', h1: 'Заголовок H1', lead: 'Вводный абзац', faq: 'Вопросы и ответы', body: 'Текст статьи', link: 'Абзац со ссылкой' };
	const kindOf = (j) => j.kind ?? 'edit';
	const shown = $derived((data?.jobs ?? []).filter((j) => !kind || kindOf(j) === kind));
	const df = new Intl.DateTimeFormat('ru', { day: 'numeric', month: 'short' });
	const day = (s) => df.format(new Date(s * 1000)).replace('.', '');
	const faq = (list) => (list ?? []).map((x) => `— ${x.q}\n   ${x.a}`).join('\n');
	const show = (k, v) => (k === 'faq' ? faq(v) : String(v ?? ''));

	async function act(j, what, ask) {
		if (ask && !confirm(ask)) return;
		busy = j.id;
		try {
			await api(`/ai/job/${j.id}/${what}`, { method: 'POST' });
			await load();
		} catch (e) {
			toast(e.message, 'error');
			await load();
		} finally {
			busy = 0;
		}
	}
	async function plan() {
		busy = -1;
		try {
			const v = await api(`/ai/plan/${site.serverId}/${encodeURIComponent(site.id)}`, { method: 'POST' });
			toast(
				v.planned
					? v.kind === 'link'
						? 'Новой статье нужна ссылка: правка появится, когда ai-runner заберёт задание'
						: 'Статья взята в работу: правка появится, когда ai-runner заберёт задание'
					: `Сейчас нечего брать: ${v.why}`
			);
			await load();
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			busy = 0;
		}
	}
</script>

{#if error}
	<div class="error-box">{error}</div>
{:else if !data || !ai}
	<div class="panel skeleton" style="height: 260px"></div>
{:else}
	{@const t = data.totals}
	{@const r = data.rules}
	{#if !ai.enabled}
		<div class="panel note">ИИ-помощник выключен. {#if isAdmin()}Включается в настройках (значок шестерёнки → ИИ-помощник): там же ключ для программы, которая запускает модели (ai-runner).{:else}Его включает админ в настройках.{/if}</div>
	{:else if !ai.seen}
		<div class="panel note">Помощник включён, но программа, которая запускает модели (ai-runner), ещё ни разу не приходила за заданиями: они будут ждать. Ключ и адрес для неё — в настройках.</div>
	{/if}

	<div class="kpis">
		<div class="kpi"><span class="k-label">Правки помогли</span><span class="k-num num ok">{num(t.better)}</span><span class="faint small">больше кликов из поиска — остались на сайте</span></div>
		<div class="kpi"><span class="k-label">Без разницы</span><span class="k-num num">{num(t.same)}</span><span class="faint small">остались: хуже не стало</span></div>
		<div class="kpi"><span class="k-label">Мало данных</span><span class="k-num num">{num(t.unclear ?? 0)}</span><span class="faint small">остались, но оценить не удалось</span></div>
		<div class="kpi"><span class="k-label">Откатаны</span><span class="k-num num">{num(t.reverted)}</span><span class="faint small">стало хуже — вернули как было</span></div>
		<div class="kpi"><span class="k-label">Идёт замер</span><span class="k-num num">{num(t.watched)} <span class="faint of">из {r.watchMax}</span></span><span class="faint small">правок на сайте под наблюдением</span></div>
		<div class="kpi"><span class="k-label">Ссылки на новые</span><span class="k-num num">{num(t.linksWatched ?? 0)} <span class="faint of">из {r.linkWatchMax ?? 0}</span></span><span class="faint small">ссылок на сайте под наблюдением</span></div>
	</div>

	<section class="panel">
		<div class="panel-head">
			<h2>Правки помощника</h2>
			<div class="head-acts">
				{#if data.jobs.some((j) => kindOf(j) === 'link')}
					<div class="seg" role="group" aria-label="Какие задания показать">
						{#each KINDS as [k, label] (k)}<button class:on={kind === k} onclick={() => (kind = k)}>{label}</button>{/each}
					</div>
				{/if}
				{#if isAdmin() && ai.enabled}<button class="btn small" disabled={busy === -1} onclick={plan}>Взять задание в работу</button>{/if}
			</div>
		</div>
		{#if shown.length}
			<div class="jobs">
				{#each shown as j (j.id)}
					{@const st = STATE[j.state] ?? [j.state, '']}
					{@const keys = Object.keys(j.changes ?? {})}
					{@const link = kindOf(j) === 'link'}
					<div class="job">
						<button class="head" onclick={() => (open[j.id] = !open[j.id])} aria-expanded={!!open[j.id]}>
							<span class="when faint">{day(j.applied ?? j.created)}</span>
							<span class="kind" class:link title={link ? 'Ссылка на новую статью из близкой к ней' : 'Правка страницы, которую поиск показывает, но мало открывают'}>{KIND[kindOf(j)] ?? j.kind}</span>
							<span class="path ellipsis">{j.path}{#if link && j.target?.path}<span class="faint"> → {j.target.path}</span>{/if}</span>
							<span class="pill {st[1]}">{st[0]}</span>
							{#if j.state === 'applied' && j.effect?.days != null}<span class="faint small days">день {Math.max(0, j.effect.days + 3)} из 31</span>{/if}
						</button>
						<div class="what">
							{#if j.hypothesis}<span>{j.hypothesis}</span>{/if}
							{#if j.note && j.note !== j.hypothesis}<span class="muted">{j.hypothesis ? ' · ' : ''}{j.note}</span>{/if}
							{#if !j.hypothesis && !j.note}
								{#if link}<span class="faint">Ссылка на новую статью «{j.target?.title ?? ''}»</span>
								{:else}<span class="faint">{j.why === 'snippet' ? 'Показывают, но мало кликают' : 'Близко к первым местам'}: {num(j.numbers.impressions)} показов, позиция {position(j.numbers.position)}</span>{/if}
							{/if}
						</div>
						{#if j.effect?.before && j.effect.days >= 7}
							{@const e = j.effect}
							<div class="effect">
								<span>Клики в день: <b>{String(e.before.clicks).replace('.', ',')}</b> → <b class:up={e.after.clicks > e.expected} class:down={e.after.clicks < e.expected}>{String(e.after.clicks).replace('.', ',')}</b></span>
								<span class="faint" title="Сколько страница получала бы, меняясь вместе с остальным сайтом">ждали {String(e.expected).replace('.', ',')}</span>
								<span>CTR: {pct(e.before.ctr, 1)} → {pct(e.after.ctr, 1)}</span>
								<span>Позиция: {position(e.before.position)} → {position(e.after.position)}</span>
								{#if e.through}<span class="faint">данные по {date(e.through)}</span>{/if}
							</div>
						{/if}
						{#if j.noDataSince}
							<div class="note">Search Console не присылает данных с {date(j.noDataSince)}: замер стоит, пока они не появятся (или сайт снова не подключат к Search Console). Правка остаётся на сайте.</div>
						{/if}
						{#if open[j.id]}
							<div class="more">
								{#each keys as k (k)}
									<div class="field">
										<div class="f-name faint">{FIELD[k] ?? k}</div>
										{#if k === 'body'}
											<div class="faint small">Текст изменён: {j.changes[k].before.length} → {j.changes[k].after.length} символов. <a class="link" href={to(`/articles/${site.key}/${j.article}`)}>Открыть статью</a></div>
										{:else}
											<div class="was">{show(k, j.changes[k].before)}</div>
											<div class="now">{show(k, j.changes[k].after)}</div>
										{/if}
									</div>
								{/each}
								<div class="faint small">
									{#if link}
										Ссылка ведёт на новую статью
										{#if j.target?.id}<a class="link" href={to(`/articles/${site.key}/${j.target.id}`)}>«{j.target.title}»</a>{:else}«{j.target?.title ?? ''}»{/if}.
									{:else}
										Было {num(j.numbers.impressions)} показов и {num(j.numbers.clicks)} кликов за 28 дней, позиция {position(j.numbers.position)}.
									{/if}
									{#if j.engine}Написал {j.engine}{j.reviewer ? `, проверил ${j.reviewer}` : ''}.{/if}
								</div>
								{#if isAdmin()}
									<div class="acts">
										{#if j.state === 'ready'}<button class="btn small primary" disabled={busy === j.id} onclick={() => act(j, 'apply')}>Применить</button>{/if}
										{#if ['write', 'review', 'ready'].includes(j.state)}<button class="btn small" disabled={busy === j.id} onclick={() => act(j, 'reject')}>Отклонить</button>{/if}
										{#if ['applied', 'kept'].includes(j.state)}<button class="btn small" disabled={busy === j.id} onclick={() => act(j, 'undo', 'Вернуть текст, который был до правки?')}>Откатить</button>{/if}
									</div>
								{/if}
							</div>
						{/if}
					</div>
				{/each}
			</div>
		{:else if data.jobs.length}
			<div class="empty">Таких заданий пока нет.</div>
		{:else}
			<div class="empty">Правок пока нет. Помощник раз в час берёт одну статью, которую поиск показывает, но которая отстаёт от своего места в выдаче, или ставит ссылку на новую статью из близкой к ней.</div>
		{/if}
	</section>

	<section class="panel">
		<div class="panel-head"><h2>Почему правки не вредят</h2></div>
		<div class="panel-body rules">
			<p><b>Не трогает то, что работает.</b> Берёт только статьи, опубликованные не меньше четырёх недель назад, которые поиск показал не меньше {r.minImpressions} раз за четыре недели и которые открывают заметно реже, чем положено на их месте в выдаче. Страницу, которую открывают как положено, помощник не меняет, на каком бы месте она ни стояла.</p>
			<p><b>Понемногу.</b> Одна статья за раз и не больше {r.watchMax} правок сайта под наблюдением: остальной сайт остаётся как был и показывает, что было бы без правки.</p>
			<p><b>Жёсткие правила и второй читатель.</b> Правка не пройдёт, если из заголовка пропал запрос, по которому страницу находят, текст стал короче, исчез вопрос, блок инструмента или появилась ссылка на чужой сайт. Затем её сверяет с оригиналом другая модель: нет ли выдуманных фактов и обещаний, которых страница не выполняет.</p>
			<p><b>Замер и автооткат.</b> Четыре недели до правки сравниваются с днями после неё с поправкой на то, как за те же дни менялся остальной сайт. Стало хуже — текст возвращается сам (через неделю, если страница потеряла половину переходов, иначе через две). Не стало хуже за четыре недели — правка остаётся. Если переходов слишком мало, чтобы судить, итог так и называется — «мало данных», и в опыт помощника он не идёт.</p>
			<p><b>Ссылки на новые статьи.</b> Через {r.newFromDays} дня после публикации статьи (и до {r.newUntilDays} дней) помощник ставит на неё ссылки из {r.linksPerArticle} самых близких к ней старых статей: тот же инструмент, общие поисковые фразы, редкие общие слова в заголовках. Одна ссылка в одном предложении — уже написанном или добавленном ради неё; всё остальное в тексте остаётся как было, иначе правка не пройдёт. Статью, которая уже ссылается на новую, помощник не трогает и одну и ту же ссылку не ставит дважды; у страницы — не больше одной новой ссылки за раз, следующая ждёт конца замера. Дальше всё как у правок: второй читатель, ваше решение, если так задано в настройках, замер страницы со ссылкой и откат, если ей стало хуже. Под наблюдением — не больше {r.linkWatchMax} таких ссылок сайта.</p>
			<p><b>Пауза и память.</b> После правки статья отдыхает {r.coolDays} дней; страницу, которую кто-то менял за последние {r.quietDays} дней, помощник не берёт. Итоги прошлых правок сайта он получает в следующих заданиях: что сработало, а что пришлось откатить.</p>
		</div>
	</section>
{/if}

<style>
	.kpis {
		display: grid;
		grid-template-columns: repeat(6, minmax(0, 1fr));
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
	.k-num.ok {
		color: var(--ok);
	}
	.of {
		font-size: 14px;
		font-weight: 500;
	}
	.small {
		font-size: 12.5px;
	}
	.panel {
		margin-bottom: 16px;
	}
	.note {
		padding: 12px 16px;
		font-size: 13.5px;
		color: var(--muted);
	}
	.jobs {
		display: grid;
	}
	.job {
		padding: 12px 16px;
		border-top: 1px solid var(--hairline);
		display: grid;
		gap: 6px;
	}
	.head {
		display: flex;
		align-items: center;
		gap: 10px;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		padding: 0;
		cursor: pointer;
		text-align: left;
		min-width: 0;
	}
	.when {
		width: 54px;
		flex: none;
		font-size: 12.5px;
	}
	.path {
		font-weight: 600;
		min-width: 0;
	}
	.head-acts {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.kind {
		flex: none;
		font-size: 11.5px;
		font-weight: 600;
		color: var(--faint);
	}
	.kind.link {
		color: var(--accent-text);
	}
	.days {
		margin-left: auto;
		flex: none;
	}
	.what {
		font-size: 13.5px;
		line-height: 1.45;
		padding-left: 64px;
	}
	.effect {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 16px;
		font-size: 13px;
		padding-left: 64px;
	}
	.up {
		color: var(--ok);
	}
	.down {
		color: var(--danger);
	}
	.more {
		display: grid;
		gap: 10px;
		padding: 6px 0 2px 64px;
	}
	.field {
		display: grid;
		gap: 4px;
	}
	.f-name {
		font-size: 12px;
		font-weight: 600;
	}
	.was,
	.now {
		white-space: pre-wrap;
		font-size: 13px;
		line-height: 1.45;
		padding: 7px 10px;
		border-radius: 8px;
	}
	.was {
		background: color-mix(in srgb, var(--danger) 9%, transparent);
		text-decoration: line-through;
		text-decoration-color: color-mix(in srgb, var(--danger) 50%, transparent);
	}
	.now {
		background: color-mix(in srgb, var(--ok) 10%, transparent);
	}
	.acts {
		display: flex;
		gap: 8px;
	}
	.rules {
		display: grid;
		gap: 10px;
		font-size: 13.5px;
		line-height: 1.5;
		color: var(--muted);
	}
	.rules p {
		margin: 0;
	}
	.rules b {
		color: var(--text);
	}
	@media (max-width: 1200px) {
		.kpis {
			grid-template-columns: repeat(3, minmax(0, 1fr));
		}
	}
	@media (max-width: 900px) {
		.kpis {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.what,
		.effect,
		.more {
			padding-left: 0;
		}
	}
</style>
