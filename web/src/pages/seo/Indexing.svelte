<script>
	// Which pages Google has in its index, by language, and why the others are not: Google's own
	// word on each page (URL Inspection, asked again every week), with what to do; the pages it
	// chose another main address for; the sitemaps as Google read them.
	import Chevron from '../../components/Chevron.svelte';
	import { slide } from 'svelte/transition';
	import { opening } from '../../lib/motion.js';
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { toast } from '../../lib/state.svelte.js';
	import { num, langName, plural } from '../../lib/format.js';
	import { coverage, shortDate } from '../../lib/seo.js';
	import { setQuery } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ site: any }} */
	let { site } = $props();

	let data = $state(/** @type {any} */ (null));
	let error = $state('');
	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	let timer = 0;
	let sequence = 0;
	let status = $state('');
	let lang = $state('');
	let q = $state('');
	let offset = $state(0);
	// a date without a time (`2026-12-14`) is that day wherever the admin is, not UTC midnight
	const date = (iso) => iso ? new Date(/^\d{4}-\d{2}-\d{2}$/.test(iso) ? `${iso}T12:00:00` : iso).toLocaleDateString('ru-RU') : '—';
	const labels = {
		indexed: 'В индексе', notIndexed: 'Не в индексе', unchecked: 'Ещё не проверены',
		error: 'Ошибка проверки', unknown: 'Статус неизвестен', stale: 'Проверка старше недели',
		translation: 'Устаревший перевод', canonical: 'Другой канонический URL', shown: 'С показами'
	};
	function filter(delay = 0) {
		clearTimeout(timer);
		sequence++;
		offset = 0;
		timer = setTimeout(() => load(true), delay);
	}
	/** false once the tab is gone: no request is started after that */
	let alive = true;
	const base = $derived(`/gsc/${site.serverId}/${encodeURIComponent(site.id)}/index`);

	async function load(quiet = false) {
		const id = ++sequence;
		try {
			const params = new URLSearchParams({ status, lang, q, offset: String(offset) });
			const next = await api(base + '?' + params, { quiet });
			if (id !== sequence || !alive) return;
			data = next;
			error = '';
		} catch (e) {
			if (id !== sequence || !alive) return;
			error = e.message;
		}
		clearTimeout(timer);
		if (alive && data?.site?.inspecting) timer = setTimeout(() => load(true), 2000);
	}
	async function check() {
		try {
			await api(base, { method: 'POST', body: {} });
			clearTimeout(timer);
			timer = setTimeout(() => load(true), 600);
		} catch (e) {
			toast(e.message, 'error');
		}
	}
	onMount(() => {
		load();
		return () => {
			alive = false;
			clearTimeout(timer);
		};
	});

	const t = $derived(data?.totals);
	const progress = $derived(data?.site?.inspecting);
	const pct = (a, b) => (b ? Math.round((a / b) * 100) : 0);
	const detail = (path) => setQuery({ page: path, tab: null }, { replace: false });
</script>

{#if error}
	<div class="error-box">{error}</div>
{:else if !data}
	<div class="panel skeleton" style="height: 220px"></div>
{:else if !data.connected}
	<div class="panel empty">Подключите сайт к Search Console.</div>
{:else}
	{#if data.inventoryError}<p class="error-box">Список URL не обновился. {data.inventoryError}</p>{/if}
	{#if data.inspectionError}<p class="error-box">Проверка URL прервана. {data.inspectionError}</p>{/if}
	<section class="cards">
		<div class="card panel">
			<span class="big num ok">{num(t.indexed)}</span>
			<span class="muted">в индексе из {num(t.pages)} {plural(t.pages, 'страницы', 'страниц', 'страниц')}</span>
			<span class="meter"><span style:width="{pct(t.indexed, t.pages)}%"></span></span>
		</div>
		<div class="card panel">
			<span class="big num" class:warn={t.notIndexed}>{num(t.notIndexed)}</span>
			<span class="muted">не в индексе</span>
			<span class="muted">Ошибки проверки · {num(t.errors)} · Статус неизвестен · {num(t.unknown)}</span>
		</div>
		<div class="card panel">
			<span class="big num">{num(t.shown)}</span>
			<span class="muted">показывались за 28 дней{data.shownThrough ? ` по ${date(data.shownThrough)}` : ''}</span>
		</div>
		<div class="card panel">
			<span class="big num faint-num">{num(t.unchecked)}</span>
			<span class="muted">ещё не проверены</span>
			<button class="btn small" disabled={!!progress || !(t.unchecked + t.stale)} onclick={check}>
				{#if progress}<span class="spinner"></span>{num(progress.done)} из {num(progress.total)}{:else}<Icon d={I.refresh} size={14} />Проверить очередь{/if}
			</button>
		</div>
	</section>
	<p class="faint small foot">
		Список URL обновлён {date(data.inventoryAt)}. Последний запрос к Google · {date(data.lastChecked)}.
		Итоги учитывают последние ответы. Проверок старше недели · {num(t.stale)}.
		В очереди новые адреса и те, которые проверяли больше недели назад. За один запуск проверяем до 600 URL.
	</p>

	<section class="panel inventory">
		<div class="panel-head"><h2>Проверка URL</h2><span class="muted small">Найдено · {num(data.matched)}</span></div>
		<div class="filters">
			<input class="input" type="search" aria-label="Поиск по пути" placeholder="Часть пути, например /de/" bind:value={q} oninput={() => filter(300)} />
			<select class="select" aria-label="Статус" bind:value={status} onchange={() => filter()}>
				<option value="">Все статусы</option>
				{#each Object.entries(labels) as [key, label]}<option value={key}>{label}</option>{/each}
			</select>
			<select class="select" aria-label="Язык" bind:value={lang} onchange={() => filter()}>
				<option value="">Все языки</option>
				{#each data.langs as l (l.lang)}<option value={l.lang}>{langName(l.lang)} ({l.lang})</option>{/each}
			</select>
		</div>
		<div class="records">
			{#each data.items as it (it.path)}
				<button class="record" onclick={() => detail(it.path)}>
					<span class="path">{it.path}
						{#if it.translation}<span class="flag">устаревший перевод</span>{/if}
						{#if it.shown}<span class="flag">есть показы</span>{/if}
					</span>
					<span>
						<strong>{labels[it.status]}</strong>
						{#if it.error}<small>{it.error}</small>
						{:else if it.coverage && coverage(it.coverage).title !== labels[it.status]}<small>{coverage(it.coverage).title}</small>{/if}
						{#if it.googleCanonical && it.userCanonical && it.googleCanonical !== it.userCanonical}<small>Google выбрал {it.googleCanonical}</small>{/if}
					</span>
					<span class="muted" class:overdue={it.stale}>Запрос · {date(it.checked)}{it.stale ? ' · устарел' : ''}</span>
					<span class="muted">Обход · {date(it.crawled)}</span>
				</button>
			{:else}
				<div class="empty">Нет подходящих URL</div>
			{/each}
		</div>
		{#if offset || data.matched > data.limit}
			<div class="pagination">
				<button class="btn small" disabled={!offset} onclick={() => { offset = Math.max(0, offset - data.limit); load(true); }}>Назад</button>
				<span class="muted small">{num(offset + 1)}–{num(offset + data.items.length)} из {num(data.matched)}</span>
				<button class="btn small" disabled={offset + data.limit >= data.matched} onclick={() => { offset += data.limit; load(true); }}>Далее</button>
			</div>
		{/if}
	</section>

	<div class="grid">
		<section class="panel">
			<div class="panel-head"><h2>По языкам</h2></div>
			<div class="langs">
				<div class="lrow head"><span>Язык</span><span>В индексе</span><span></span><span>Нет</span><span>С показами</span></div>
				{#each data.langs.toSorted((a, b) => a.indexed / (a.pages || 1) - b.indexed / (b.pages || 1) || b.pages - a.pages) as l (l.lang)}
					<button class="lrow" onclick={() => setQuery({ tab: 'pages', lang: l.lang }, { replace: false })} title="Страницы на этом языке в поиске">
						<span class="lname"><span class="code">{l.lang}</span><span class="ellipsis">{langName(l.lang)}</span></span>
						<span class="num">{num(l.indexed)}<span class="faint">/{num(l.pages)}</span></span>
						<span class="meter"><span style:width="{pct(l.indexed, l.pages)}%" class:low={l.indexed < l.pages * 0.8}></span></span>
						<span class="num" class:warn={l.notIndexed}>{num(l.notIndexed)}</span>
						<span class="num faint">{num(l.shown)}</span>
					</button>
				{/each}
			</div>
		</section>

		<div class="col">
			{#if data.reasons?.length}
				<section class="panel">
					<div class="panel-head"><h2>Почему не в индексе</h2></div>
					<div class="reasons">
						{#each data.reasons as r (r.coverage)}
							{@const c = coverage(r.coverage)}
							<div class="reason">
								<button class="r-head" onclick={() => (open[r.coverage] = !open[r.coverage])} aria-expanded={!!open[r.coverage]}>
									<Chevron open={!!open[r.coverage]} size={13} />
									<span class="dot {c.kind === 'ok' ? 'ok' : c.kind}"></span>
									<span class="r-title">{c.title}</span>
									<span class="pill">{num(r.count)}</span>
								</button>
								{#if open[r.coverage]}
									<div class="r-body" transition:slide={opening()}>
										{#if c.help}<p class="muted help">{c.help}</p>{/if}
										{#each r.items.slice(0, 60) as it (it.path)}
											<button class="item" onclick={() => detail(it.path)}>
												<span class="ellipsis">{it.path}</span>
												{#if it.shown}<span class="flag">есть показы</span>{/if}
												{#if it.crawled}<span class="faint">скан. {shortDate(it.crawled)}</span>{/if}
											</button>
										{/each}
										{#if r.count > 60}<p class="faint small">И ещё {num(r.count - 60)}.</p>{/if}
									</div>
								{/if}
							</div>
						{/each}
					</div>
				</section>
			{/if}

			{#if data.canonicals?.length}
				<section class="panel">
					<div class="panel-head"><h2>Google выбрал другую главную</h2><span class="faint small">{num(data.canonicalCount)}</span></div>
					<p class="help muted pad">Страница указывает своим каноническим один адрес, а Google считает главным другой — и показывает тот. У переводов это значит, что Google считает их копиями.</p>
					<div class="canon">
						{#each data.canonicals.slice(0, 30) as c (c.path)}
							<button class="item" onclick={() => detail(c.path)}>
								<span class="ellipsis">{c.path}</span>
								<span class="faint ellipsis">→ {c.google.replace(site.origin, '')}</span>
							</button>
						{/each}
					</div>
				</section>
			{/if}

			<section class="panel">
				<div class="panel-head"><h2>Карты сайта в Google</h2></div>
				<div class="maps">
					{#each data.sitemaps ?? [] as m (m.path)}
						<div class="map">
							<span class="ellipsis">{String(m.path).replace(site.origin, '')}</span>
							<span class="faint num">{num(m.submitted)} адр.</span>
							<span class="faint">{m.lastDownloaded ? `прочитана ${shortDate(m.lastDownloaded)}` : 'ещё не прочитана'}</span>
							{#if Number(m.errors)}<span class="flag danger">ошибок: {m.errors}</span>{:else if Number(m.warnings)}<span class="flag warn">предупр.: {m.warnings}</span>{/if}
						</div>
					{:else}
						<div class="empty">Карта сайта не отправлена в Search Console. Добавьте её там: «Файлы Sitemap» → {site.origin}/sitemap.xml</div>
					{/each}
				</div>
			</section>
		</div>
	</div>
{/if}

<style>
	.inventory { margin-bottom: 14px; padding-bottom: 10px; }
	.filters, .pagination { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; padding: 6px 14px; }
	.filters .input { flex: 1 1 180px; }
	.filters .select { width: auto; max-width: 100%; }
	.pagination { justify-content: center; }
	.records { max-height: 340px; overflow: auto; padding: 0 10px; }
	.record {
		display: grid;
		grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr) 175px 135px;
		gap: 10px;
		width: 100%;
		text-align: left;
		color: var(--text);
		background: none;
		border: 0;
		border-bottom: 1px solid var(--hairline);
		padding: 9px 5px;
		font: inherit;
		font-size: 12.5px;
		overflow-wrap: anywhere;
		cursor: pointer;
	}
	.record:hover { background: var(--hover); }
	.record small { display: block; font-size: 12px; color: var(--muted); }
	.overdue { color: var(--warn); }
	@media (max-width: 850px) {
		.record { grid-template-columns: 1fr 1fr; gap: 5px; }
		.record .path { grid-column: 1 / -1; }
		.record > :nth-child(2) { grid-column: 1 / -1; }
	}

	.small {
		font-size: 12.5px;
	}
	.cards {
		display: grid;
		grid-template-columns: repeat(4, minmax(0, 1fr));
		gap: 10px;
	}
	.card {
		display: grid;
		align-content: start;
		gap: 4px;
		padding: 12px 14px;
		font-size: 12.5px;
	}
	.card .btn {
		justify-self: start;
		margin-top: 4px;
	}
	.big {
		font-size: 26px;
		font-weight: 700;
	}
	.big.ok {
		color: var(--ok);
	}
	.big.warn,
	.num.warn {
		color: var(--warn);
	}
	.faint-num {
		color: var(--muted);
	}
	.foot {
		margin: 8px 2px 14px;
	}
	.meter {
		display: block;
		height: 6px;
		border-radius: 3px;
		background: var(--fill);
		overflow: hidden;
	}
	.meter span {
		display: block;
		height: 100%;
		background: var(--ok);
		transition: width 0.6s var(--ease);
	}
	.meter span.low {
		background: var(--warn);
	}
	.grid {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1.2fr);
		gap: 14px;
		align-items: start;
	}
	.col {
		display: grid;
		gap: 14px;
		min-width: 0;
	}
	.langs {
		padding: 0 8px 8px;
	}
	.lrow {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 70px 90px 44px 74px;
		gap: 10px;
		align-items: center;
		width: 100%;
		padding: 6px 8px;
		border: 0;
		border-radius: 8px;
		background: none;
		color: var(--text);
		font: inherit;
		font-size: 13px;
		text-align: left;
		cursor: pointer;
	}
	.lrow:not(.head):hover {
		background: var(--hover);
	}
	.lrow.head {
		font-size: 11.5px;
		color: var(--faint);
		font-weight: 550;
		cursor: default;
	}
	.lrow > .num {
		text-align: right;
	}
	.lname {
		display: flex;
		gap: 8px;
		align-items: center;
		min-width: 0;
	}
	.code {
		min-width: 30px;
		font-size: 10.5px;
		font-weight: 700;
		text-transform: uppercase;
		color: var(--muted);
	}
	.reasons {
		padding: 0 6px 6px;
	}
	.reason + .reason {
		border-top: 1px solid var(--hairline);
	}
	.r-head {
		display: flex;
		align-items: center;
		gap: 9px;
		width: 100%;
		padding: 9px 8px;
		border: 0;
		border-radius: 8px;
		background: none;
		color: var(--faint);
		text-align: left;
		cursor: pointer;
	}
	.r-head:hover {
		background: var(--hover);
	}
	.r-title {
		flex: 1;
		min-width: 0;
		color: var(--text);
		font-weight: 600;
		font-size: 13.5px;
	}
	.r-body {
		display: grid;
		gap: 2px;
		padding: 0 8px 10px 38px;
	}
	.help {
		margin: 0 0 6px;
		font-size: 13px;
		line-height: 1.5;
	}
	.pad {
		margin: -4px 16px 8px;
	}
	.item {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
		padding: 3px 6px;
		margin-left: -6px;
		border: 0;
		border-radius: 6px;
		background: none;
		color: var(--text);
		font-size: 13px;
		text-align: left;
		cursor: pointer;
	}
	.item:hover {
		background: var(--hover);
	}
	.item > .ellipsis:first-child {
		flex: 0 1 auto;
	}
	.canon,
	.maps {
		display: grid;
		gap: 2px;
		padding: 0 16px 12px;
	}
	.map {
		display: flex;
		gap: 12px;
		align-items: center;
		font-size: 13px;
		padding: 4px 0;
		flex-wrap: wrap;
	}
	.flag {
		display: inline-flex;
		align-items: center;
		height: 20px;
		padding: 0 7px;
		border-radius: 6px;
		background: var(--fill);
		color: var(--muted);
		font-size: 11.5px;
		white-space: nowrap;
	}
	.flag.danger {
		color: var(--danger);
	}
	.flag.warn {
		color: var(--warn);
	}
	@media (max-width: 1100px) {
		.grid {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	@media (max-width: 700px) {
		.cards {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.lrow {
			grid-template-columns: minmax(0, 1fr) 62px 44px 40px;
		}
		.lrow > :nth-child(3) {
			display: none;
		}
		.r-body {
			padding-left: 10px;
		}
	}
</style>
