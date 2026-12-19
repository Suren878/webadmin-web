<script>
	// The site walked the way a search engine walks it: problems by kind, worst first, with how
	// many there were at the check before. A problem on (almost) every page is the template's:
	// one fix in one place.
	import Chevron from '../../components/Chevron.svelte';
	import { slide } from 'svelte/transition';
	import { opening } from '../../lib/motion.js';
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { toast, loadSeo } from '../../lib/state.svelte.js';
	import { num, ago, dateTime, plural } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ site: any }} */
	let { site } = $props();

	let report = $state(/** @type {any} */ (null));
	let running = $state(/** @type {any} */ (null));
	let error = $state('');
	let loaded = $state(false);
	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	let more = $state(/** @type {Record<string, boolean>} */ ({}));
	let only = $state('');
	let timer = 0;
	/** false once the tab is gone: no request is started after that */
	let alive = true;

	const path = $derived(`/seo/${site.serverId}/${encodeURIComponent(site.id)}`);

	async function load() {
		try {
			const v = await api(path, { quiet: !!running });
			if (running && !v.running) loadSeo();
			report = v.report;
			running = v.running;
			error = '';
		} catch (e) {
			error = e.message;
		}
		loaded = true;
		clearTimeout(timer);
		if (alive && running) timer = setTimeout(load, 1000);
	}

	async function start() {
		try {
			await api(`${path}/run`, { method: 'POST', body: {} });
			running = { done: 0, found: 0, stage: 'начало' };
			clearTimeout(timer);
			timer = setTimeout(load, 500);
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

	const SEV = { error: ['danger', 'Ошибки'], warning: ['warn', 'Предупреждения'], notice: ['', 'Замечания'] };
	const issues = $derived((report?.issues ?? []).filter((i) => !only || i.severity === only));
	const short = (u) => (report?.origin && u.startsWith(report.origin) ? u.slice(report.origin.length) || '/' : u);
	const href = (u) => (report?.origin && report?.base && u.startsWith(report.origin) ? report.base + u.slice(report.origin.length) : u);
	/** a problem of (almost) every page comes from the template */
	const everywhere = (g) => report?.pages >= 10 && g.count >= report.pages * 0.9;
	/** against the check before: +3, −2, new */
	function change(g) {
		const was = report?.before?.issues;
		if (!was) return null;
		const b = was[g.code] ?? 0;
		if (!b) return { text: 'новое', kind: 'danger' };
		const d = g.count - b;
		return d === 0 ? null : { text: `${d > 0 ? '+' : '−'}${num(Math.abs(d))}`, kind: d > 0 ? 'danger' : 'ok' };
	}
	const fixed = $derived.by(() => {
		const was = report?.before?.issues;
		if (!was) return [];
		const now = new Set((report?.issues ?? []).map((i) => i.code));
		return Object.entries(was).filter(([code, n]) => n && !now.has(code));
	});
</script>

<div class="bar">
	<div class="faint small">
		{#if report}Проверено {ago(report.finished)} · {dateTime(report.finished)} · {num(report.pages)} {plural(report.pages, 'страница', 'страницы', 'страниц')} за {report.seconds} с. Админка проверяет сайт сама раз в день.{/if}
	</div>
	<button class="btn small" disabled={!!running} onclick={start}>
		{#if running}<span class="spinner"></span>Проверяю…{:else}<Icon d={I.refresh} size={14} />{report ? 'Проверить сейчас' : 'Проверить сайт'}{/if}
	</button>
</div>

{#if running}
	<div class="panel progress">
		<div class="row"><span>Обхожу сайт как поисковик: {running.stage}</span><span class="num muted">{num(running.done)} из {num(running.found)}</span></div>
		<div class="track"><span style:width="{running.found ? Math.min(100, (running.done / running.found) * 100) : 4}%"></span></div>
	</div>
{/if}

{#if error}
	<div class="error-box">{error}</div>
{:else if !loaded}
	<div class="panel skeleton" style="height: 200px"></div>
{:else if !report && !running}
	<div class="panel intro">
		<Icon d={I.search} size={28} />
		<h2>Проверка сайта глазами поисковика</h2>
		<p class="muted">
			Админка откроет robots.txt и карту сайта, пройдёт по всем страницам и ссылкам и покажет, что мешает в поиске: битые ссылки, ошибки страниц, пустые и одинаковые заголовки
			и описания, H1, канонические адреса, языковые версии (hreflang) и переводы.
		</p>
		<button class="btn primary" onclick={start}>Проверить сайт</button>
	</div>
{/if}

{#if report}
	<section class="sum">
		{#each ['error', 'warning', 'notice'] as s (s)}
			<button class="card panel {report.counts?.[s] ? SEV[s][0] : 'zero'}" class:on={only === s} onclick={() => (only = only === s ? '' : s)}>
				<span class="big num">{num(report.counts?.[s] ?? 0)}</span>
				<span class="muted">{SEV[s][1]}</span>
			</button>
		{/each}
	</section>
	{#if report.capped}<div class="note">Проверены первые {num(report.urls)} адресов — у сайта их больше.</div>{/if}
	{#if report.timedOut}<div class="note">Проверка не уложилась во время (страницы — 40 минут, внешние ссылки — 10): часть из них не проверена.</div>{/if}

	<section class="panel list">
		{#each issues as g (g.code)}
			{@const ch = change(g)}
			<div class="group">
				<button class="g-head" onclick={() => (open[g.code] = !open[g.code])} aria-expanded={!!open[g.code]}>
					<Chevron open={!!open[g.code]} size={14} />
					<span class="dot {SEV[g.severity][0]}"></span>
					<span class="g-title">{g.title}</span>
					{#if everywhere(g)}<span class="pill tpl" title="Проблема почти на каждой странице: она в общем шаблоне, и исправляется один раз">в шаблоне</span>{/if}
					{#if ch}<span class="chg {ch.kind}" title="С прошлой проверки">{ch.text}</span>{/if}
					<span class="pill {SEV[g.severity][0]}">{num(g.count)}</span>
				</button>
				{#if open[g.code]}
					<div class="g-body" transition:slide={opening()}>
						{#if g.help}<p class="muted help">{g.help}</p>{/if}
						{#if everywhere(g)}<p class="help tpl-help">Это почти все страницы сайта — значит, дело в общем шаблоне страниц. Исправьте его один раз, а не каждую страницу.</p>{/if}
						{#each more[g.code] ? g.items : g.items.slice(0, 15) as it, i (i)}
							<div class="item">
								<a class="link ellipsis" href={href(it.url)} target="_blank" rel="noopener">{short(it.url)}</a>
								{#if it.detail}<span class="muted detail">{it.detail}</span>{/if}
							</div>
						{/each}
						{#if g.items.length > 15}
							<button class="btn ghost small" onclick={() => (more[g.code] = !more[g.code])}>{more[g.code] ? 'Свернуть' : `Ещё ${g.items.length - 15}`}</button>
						{/if}
						{#if g.count > g.items.length}<p class="faint small">Показаны первые {g.items.length} из {num(g.count)}.</p>{/if}
					</div>
				{/if}
			</div>
		{:else}
			<div class="empty ok-msg"><Icon d={I.check} size={20} /> Проблем не найдено</div>
		{/each}
	</section>
	{#if fixed.length}
		<p class="faint small fixed"><Icon d={I.check} size={14} /> С прошлой проверки исчезли совсем: {fixed.length} {plural(fixed.length, 'вид проблем', 'вида проблем', 'видов проблем')}.</p>
	{/if}
{/if}

<style>
	.small {
		font-size: 12.5px;
	}
	.bar {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		margin-bottom: 12px;
	}
	.progress {
		padding: 14px 16px;
		margin-bottom: 14px;
		display: grid;
		gap: 10px;
	}
	.progress .row {
		display: flex;
		justify-content: space-between;
		gap: 12px;
	}
	.track {
		height: 6px;
		border-radius: 3px;
		background: var(--fill);
		overflow: hidden;
	}
	.track span {
		display: block;
		height: 100%;
		background: var(--accent);
		transition: width 0.4s;
	}
	.intro {
		display: grid;
		justify-items: center;
		gap: 10px;
		padding: 36px 24px;
		text-align: center;
	}
	.intro p {
		max-width: 620px;
		margin: 0;
	}
	.sum {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 10px;
		margin-bottom: 14px;
	}
	.card {
		display: grid;
		gap: 2px;
		padding: 12px 14px;
		text-align: left;
		font-size: 12.5px;
		cursor: pointer;
	}
	.card.on {
		border-color: var(--accent);
	}
	.big {
		font-size: 26px;
		font-weight: 700;
	}
	.card.zero .big {
		color: var(--ok);
	}
	.card.danger .big {
		color: var(--danger);
	}
	.card.warn .big {
		color: var(--warn);
	}
	.list {
		margin-bottom: 10px;
		padding: 6px;
	}
	.group + .group {
		border-top: 1px solid var(--hairline);
	}
	.g-head {
		display: flex;
		align-items: center;
		gap: 10px;
		width: 100%;
		padding: 10px;
		border: 0;
		border-radius: 9px;
		background: none;
		text-align: left;
		cursor: pointer;
		color: var(--faint);
	}
	.g-head:hover {
		background: var(--hover);
	}
	.g-title {
		flex: 1;
		min-width: 0;
		color: var(--text);
		font-weight: 600;
	}
	.tpl {
		color: var(--accent-text, var(--accent));
		background: var(--accent-soft);
	}
	.chg {
		font-size: 11.5px;
		font-weight: 650;
		font-variant-numeric: tabular-nums;
		color: var(--faint);
	}
	.chg.danger {
		color: var(--danger);
	}
	.chg.ok {
		color: var(--ok);
	}
	.g-body {
		padding: 0 10px 12px 44px;
		display: grid;
		gap: 4px;
	}
	.help {
		margin: 0 0 6px;
		font-size: 13px;
	}
	.tpl-help {
		color: var(--text);
	}
	.item {
		display: flex;
		gap: 10px;
		align-items: baseline;
		min-width: 0;
		font-size: 13px;
	}
	.item .link {
		flex: 0 1 auto;
		max-width: 55%;
	}
	.detail {
		font-size: 12.5px;
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.ok-msg {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 8px;
		color: var(--ok);
	}
	.fixed {
		display: flex;
		align-items: center;
		gap: 6px;
		color: var(--ok);
	}
	@media (max-width: 700px) {
		.bar {
			flex-direction: column;
			align-items: stretch;
		}
		.g-body {
			padding-left: 12px;
		}
		.item {
			flex-direction: column;
			gap: 0;
		}
		.item .link {
			max-width: 100%;
		}
	}
</style>
