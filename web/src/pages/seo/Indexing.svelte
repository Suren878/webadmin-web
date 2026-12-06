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
	import { num, langName, ago, plural } from '../../lib/format.js';
	import { coverage, shortDate } from '../../lib/seo.js';
	import { setQuery } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ site: any }} */
	let { site } = $props();

	let data = $state(/** @type {any} */ (null));
	let error = $state('');
	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	let timer = 0;
	/** false once the tab is gone: no request is started after that */
	let alive = true;
	const base = $derived(`/gsc/${site.serverId}/${encodeURIComponent(site.id)}/index`);

	async function load(quiet = false) {
		try {
			data = await api(base, { quiet });
			error = '';
		} catch (e) {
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
{:else}
	<section class="cards">
		<div class="card panel">
			<span class="big num ok">{num(t.indexed)}</span>
			<span class="muted">в индексе из {num(t.pages)} {plural(t.pages, 'страницы', 'страниц', 'страниц')}</span>
			<span class="meter"><span style:width="{pct(t.indexed, t.pages)}%"></span></span>
		</div>
		<div class="card panel">
			<span class="big num" class:warn={t.notIndexed}>{num(t.notIndexed)}</span>
			<span class="muted">не в индексе</span>
		</div>
		<div class="card panel">
			<span class="big num">{num(t.shown)}</span>
			<span class="muted">показывались в поиске за 28 дней</span>
		</div>
		<div class="card panel">
			<span class="big num faint-num">{num(t.unchecked)}</span>
			<span class="muted">ещё не проверены</span>
			<button class="btn small" disabled={!!progress} onclick={check}>
				{#if progress}<span class="spinner"></span>{num(progress.done)} из {num(progress.total)}{:else}<Icon d={I.refresh} size={14} />Спросить Google{/if}
			</button>
		</div>
	</section>
	<p class="faint small foot">
		Google проверяет каждую страницу сайта по запросу админки раз в неделю (до 2000 страниц в день).
		{#if data.lastChecked}Последняя проверка {ago(data.lastChecked)}.{/if}
	</p>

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
										{#if r.items.length > 60}<p class="faint small">И ещё {num(r.items.length - 60)}.</p>{/if}
									</div>
								{/if}
							</div>
						{/each}
					</div>
				</section>
			{/if}

			{#if data.canonicals?.length}
				<section class="panel">
					<div class="panel-head"><h2>Google выбрал другую главную</h2><span class="faint small">{num(data.canonicals.length)}</span></div>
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
