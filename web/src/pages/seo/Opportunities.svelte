<script>
	// What to do, from the site's own search numbers: each kind with what it means and what to
	// change, the biggest gain first. A page opens its own report; an article opens the editor.
	import Chevron from '../../components/Chevron.svelte';
	import { slide } from 'svelte/transition';
	import { opening } from '../../lib/motion.js';
	import { num, pct, country, flag, langName, plural } from '../../lib/format.js';
	import { position, share, REASON } from '../../lib/seo.js';
	import { setQuery, to } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';
	import Num from '../../components/Num.svelte';
	import { actionName } from '../../lib/actions.js';

	/** @type {{ site: any, data: any }} */
	let { site, data } = $props();

	let more = $state(/** @type {Record<string, boolean>} */ ({}));
	let open = $state(/** @type {Record<string, boolean>} */ ({}));
	const SHOW = 8;
	const list = (k) => (more[k] ? data[k] : (data[k] ?? []).slice(0, SHOW));

	const SECTIONS = $derived(
		[
			{ id: 'striking', title: 'Почти в топе', n: data.striking?.length },
			{ id: 'lowCtr', title: 'Видят, но не кликают', n: data.lowCtr?.length },
			{ id: 'snippet', title: 'Доходят до цели, но мало кликают', n: data.snippet?.length },
			{ id: 'content', title: 'До инструмента не доходят', n: data.content?.length },
			{ id: 'drops', title: 'Потеряли клики', n: data.drops?.length },
			{ id: 'langs', title: 'Языковые версии', n: (data.wrongLang?.length ?? 0) + (data.missingLang?.length ?? 0) + (data.scripts?.length ?? 0) },
			{ id: 'conflicts', title: 'Две страницы на запрос', n: data.conflicts?.length },
			{ id: 'ideas', title: 'Идеи для страниц', n: data.ideas?.length }
		].filter((s) => s.n)
	);
	const nothing = $derived(!SECTIONS.length);

	const detail = (path) => setQuery({ page: path }, { replace: false });
	const pageName = (x) => x.title || x.route;
	const editor = (x) => (x.article ? `/articles/${site.key}/${x.article}` : '');
	/** a funnel step in words, as the site names it */
	const stepName = (id) => actionName(site, id).toLowerCase();
	/** the site's goal the snippet list measures, in words */
	const goalName = $derived(data.funnel?.goal ? stepName(data.funnel.goal) : 'цель');
	/** the page's own funnel on the visits page, its visits from search (as these sections count) */
	const funnelOf = (x) => to(`/traffic/${site.key}?period=30d&channel=search&page=${encodeURIComponent(x.route)}&lang=${encodeURIComponent(x.lang)}`);

	function jump(id) {
		document.getElementById('opp-' + id)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
	}
</script>

{#snippet where(x)}
	<button class="where" onclick={() => detail(x.path)} title={x.path}>
		<span class="lang">{x.lang || '—'}</span>
		<span class="ellipsis">{pageName(x)}</span>
		<span class="faint path ellipsis">{x.path}</span>
	</button>
{/snippet}

{#snippet moreButton(k)}
	{#if (data[k]?.length ?? 0) > SHOW}
		<button class="btn ghost small more" onclick={() => (more[k] = !more[k])}>{more[k] ? 'Свернуть' : `Ещё ${data[k].length - SHOW}`}</button>
	{/if}
{/snippet}

{#if data.funnelError}
	<div class="note">Сервер сайта не отдал воронку ({data.funnelError}), поэтому разделы о цели «{goalName}» сейчас пустые. Обновите страницу позже.</div>
{/if}

<section class="panel gain">
	<div class="gain-main">
		{#if data.gain > 0}
			<span class="gain-num num">до +<Num value={data.gain} format={(v) => num(Math.round(v))} /></span>
			<span>
				кликов в месяц, если запросы «почти в топе» поднимутся в первую тройку, а страницы, которые видят, но не открывают, станут кликать как обычно.
				<span class="faint">Сейчас ≈ {num(data.clicksMonth)} в месяц.</span>
			</span>
		{:else}
			<span class="gain-zero"><Icon d={I.check} size={18} /> Крупных возможностей сейчас не видно.</span>
		{/if}
	</div>
	<p class="faint small">
		Посчитано по позициям и кликабельности (CTR) самого сайта за {data.range.days}
		{plural(data.range.days, 'день', 'дня', 'дней')}. Учитываются запросы от {num(data.min)} показов.
		{#if data.range.prevComplete === false}
			Данные за {data.range.days} {plural(data.range.days, 'день', 'дня', 'дней')} до этого загружены не полностью, поэтому потерянные клики и новые запросы не показаны.
		{/if}
	</p>
	{#if SECTIONS.length}
		<div class="jump">
			{#each SECTIONS as s (s.id)}
				<button class="chip" onclick={() => jump(s.id)}>{s.title} <b class="num">{s.n}</b></button>
			{/each}
		</div>
	{/if}
</section>

{#if data.striking?.length}
	<section class="panel" id="opp-striking">
		<div class="panel-head"><h2>Почти в топе</h2><span class="faint small">позиции 4–20</span></div>
		<p class="hint">
			Запросы, по которым страница уже рядом с первой тройкой. Поднять их — самый короткий путь к кликам: добавьте запрос в title и H1, раскройте его в тексте, поставьте на страницу
			ссылки с других страниц сайта.
		</p>
		<div class="rows">
			<div class="row head"><span>Запрос и страница</span><span>Позиция</span><span>Показы</span><span>Клики</span><span>Если в топ-3</span></div>
			{#each list('striking') as x (x.query + x.path)}
				<div class="row">
					<span class="main">
						<b class="q">{x.query}</b>
						{@render where(x)}
						{#if x.inTitle === false}<span class="flag warn" title={'Сейчас: ' + x.pageTitle}>слов запроса нет в title</span>{/if}
					</span>
					<span class="num" data-l="Позиция"><span class="pos">{position(x.position)}</span></span>
					<span class="num" data-l="Показы">{num(x.impressions)}</span>
					<span class="num" data-l="Клики">{num(x.clicks)}</span>
					<span class="num up" data-l="В топ-3">+{num(x.gain)}/мес</span>
				</div>
			{/each}
		</div>
		{@render moreButton('striking')}
	</section>
{/if}

{#if data.lowCtr?.length}
	<section class="panel" id="opp-lowCtr">
		<div class="panel-head"><h2>Видят, но не кликают</h2><span class="faint small">CTR ниже обычного для позиции</span></div>
		<p class="hint">
			Страницы стоят высоко, но в выдаче их пропускают. Обычно дело в сниппете: заголовок не отвечает на запрос, описание не говорит, что тут бесплатно и сразу. Перепишите title и
			description под главные запросы страницы.
		</p>
		<div class="rows">
			<div class="row head"><span>Страница</span><span>Позиция</span><span>CTR</span><span>Показы</span><span>Если CTR обычный</span></div>
			{#each list('lowCtr') as x (x.path)}
				<div class="row clickable" class:opened={open['l' + x.path]}>
					<span class="main">
						<button class="toggle" onclick={() => (open['l' + x.path] = !open['l' + x.path])} aria-expanded={!!open['l' + x.path]} aria-label="Сниппет и запросы">
							<Chevron open={!!open['l' + x.path]} size={13} />
						</button>
						{@render where(x)}
					</span>
					<span class="num" data-l="Позиция"><span class="pos">{position(x.position)}</span></span>
					<span class="num" data-l="CTR" title="Обычный CTR для такой позиции — {share(x.expected)}"><span class="bad">{share(x.ctr)}</span> <span class="faint vs">обычно {share(x.expected)}</span></span>
					<span class="num" data-l="Показы">{num(x.impressions)}</span>
					<span class="num up" data-l="Прирост">+{num(x.gain)}/мес</span>
				</div>
				{#if open['l' + x.path]}
					<div class="more-box" transition:slide={opening()}>
						{#if x.pageTitle}
							<div class="snippet">
								<div class="s-title">{x.pageTitle}</div>
								<div class="s-url">{site.origin}{x.path}</div>
								{#if x.description}<div class="s-desc">{x.description}</div>{/if}
							</div>
						{:else}
							<p class="faint small">Текст сниппета появится после проверки сайта (вкладка «Аудит»).</p>
						{/if}
						{#if x.queries?.length}
							<div class="qs">
								<span class="faint small">Главные запросы страницы:</span>
								{#each x.queries as q (q.query)}<span class="qchip">{q.query} <span class="faint">· {num(q.impressions)} · {position(q.position)}</span></span>{/each}
							</div>
						{/if}
						<div class="acts">
							{#if editor(x)}<a class="btn small primary" href={to(editor(x))}><Icon d={I.edit} size={14} />Изменить статью</a>
							{:else}<span class="faint small">Title и description страницы инструмента — в файлах перевода сайта (messages/{x.lang}.json).</span>{/if}
							<a class="btn small ghost" href={site.base + x.path} target="_blank" rel="noopener"><Icon d={I.external} size={14} />Открыть</a>
						</div>
					</div>
				{/if}
			{/each}
		</div>
		{@render moreButton('lowCtr')}
	</section>
{/if}

{#if data.snippet?.length}
	<section class="panel" id="opp-snippet">
		<div class="panel-head"><h2>Доходят до цели, но мало кликают</h2><span class="faint small">страница работает, сниппет — нет</span></div>
		<p class="hint">
			Кто приходит на эти страницы из поиска, доходит до цели «{goalName}» не реже, чем в среднем по сайту ({pct(data.funnel?.conversion ?? 0, 1)} визитов из поиска), а в выдаче их открывают реже обычного
			для такой позиции. Лишний клик здесь почти наверняка дойдёт до цели: перепишите title и description под главные запросы — это первые кандидаты на правку сниппета.
		</p>
		<div class="rows">
			<div class="row head"><span>Страница</span><span>Позиция</span><span>CTR</span><span title="Цель: {goalName}">До цели</span><span>Если CTR обычный</span></div>
			{#each list('snippet') as x (x.path)}
				<div class="row">
					<span class="main">{@render where(x)}</span>
					<span class="num" data-l="Позиция"><span class="pos">{position(x.position)}</span></span>
					<span class="num" data-l="CTR" title="Обычный CTR для такой позиции — {share(x.expected)}"><span class="bad">{share(x.ctr)}</span> <span class="faint vs">обычно {share(x.expected)}</span></span>
					<span class="num" data-l="До цели" title="«{goalName}»: из {num(x.visits)} визитов за 28 дней">{pct(x.conversion, 1)}</span>
					<span class="num up" data-l="Прирост" title="≈ {num(x.goals)} в месяц дойдут до цели «{goalName}»">+{num(x.gain)}/мес</span>
				</div>
				<div class="acts inline">
					{#if editor(x)}<a class="btn small ghost" href={to(editor(x))}><Icon d={I.edit} size={14} />Изменить статью</a>{/if}
					<a class="btn small ghost" href={funnelOf(x)}><Icon d={I.chart} size={14} />Воронка страницы</a>
				</div>
			{/each}
		</div>
		{@render moreButton('snippet')}
	</section>
{/if}

{#if data.content?.length}
	<section class="panel" id="opp-content">
		<div class="panel-head"><h2>Из поиска приходят, до инструмента не доходят</h2><span class="faint small">текст и блок инструмента</span></div>
		<p class="hint">
			Клики из поиска на эти страницы есть, но до шага «{stepName(data.content[0].step)}» доходит заметно меньше людей, чем в среднем по сайту ({pct(data.content[0].siteRate, 1)}).
			Проверьте, что инструмент виден на первом экране, начало текста отвечает на запрос, а кнопка выбора файла не теряется в тексте.
		</p>
		<div class="rows">
			<div class="row head"><span>Страница</span><span title="Клики из поиска за {data.range.days} {plural(data.range.days, 'день', 'дня', 'дней')}">Клики</span><span title="Визиты, начавшиеся на странице, за последние 28 дней">Визиты за 28 дн.</span><span>Дошли</span><span>Недобор</span></div>
			{#each list('content') as x (x.path)}
				<div class="row">
					<span class="main">{@render where(x)}</span>
					<span class="num" data-l="Клики" title="Клики из поиска за {data.range.days} {plural(data.range.days, 'день', 'дня', 'дней')}">{num(x.clicks)}</span>
					<span class="num" data-l="Визиты за 28 дн." title="Визиты, начавшиеся на странице, за последние 28 дней">{num(x.visits)}</span>
					<span class="num" data-l="Дошли"><span class="bad">{pct(x.rate, 1)}</span> <span class="faint vs">по сайту {pct(x.siteRate, 1)}</span></span>
					<span class="num" data-l="Недобор" title="Столько человек дошли бы до шага, будь страница как сайт в среднем">−{num(x.lost)}</span>
				</div>
				<div class="acts inline">
					{#if editor(x)}<a class="btn small ghost" href={to(editor(x))}><Icon d={I.edit} size={14} />Изменить статью</a>{/if}
					<a class="btn small ghost" href={funnelOf(x)}><Icon d={I.chart} size={14} />Воронка страницы</a>
				</div>
			{/each}
		</div>
		{@render moreButton('content')}
	</section>
{/if}

{#if data.drops?.length}
	<section class="panel" id="opp-drops">
		<div class="panel-head"><h2>Потеряли клики</h2><span class="faint small">к прошлым {data.range.days} дням</span></div>
		<p class="hint">Что просело и почему: упали позиции (конкуренты или изменения на странице), меньше показов (реже ищут) или реже кликают (сниппет стал хуже соседей).</p>
		<div class="rows">
			<div class="row drop head"><span>Страница</span><span>Клики</span><span>Было</span><span>Причина</span></div>
			{#each list('drops') as x (x.path)}
				<div class="row drop">
					<span class="main">
						<button class="toggle" onclick={() => (open['d' + x.path] = !open['d' + x.path])} aria-expanded={!!open['d' + x.path]} aria-label="Запросы, которые потеряли">
							<Chevron open={!!open['d' + x.path]} size={13} />
						</button>
						{@render where(x)}
					</span>
					<span class="num" data-l="Клики"><b>{num(x.clicks)}</b> <span class="down">−{num(x.prevClicks - x.clicks)}</span></span>
					<span class="num faint" data-l="Было">{num(x.prevClicks)}</span>
					<span class="reason" data-l="Причина">
						<span class="flag {x.reason === 'position' ? 'danger' : 'warn'}">{REASON[x.reason]}</span>
						<span class="faint small">
							{#if x.reason === 'position'}{position(x.prevPosition)} → {position(x.position)}
							{:else if x.reason === 'demand'}показы {num(x.prevImpressions)} → {num(x.impressions)}
							{:else}CTR {share(x.prevCtr)} → {share(x.ctr)}{/if}
						</span>
					</span>
				</div>
				{#if open['d' + x.path] && x.queries?.length}
					<div class="more-box" transition:slide={opening()}>
						<span class="faint small">Запросы, которые потеряли больше всего:</span>
						{#each x.queries as q (q.query)}
							<div class="qline">
								<span class="ellipsis">{q.query}</span>
								<span class="num faint">{num(q.prevClicks)} → <b>{num(q.clicks)}</b></span>
								<span class="num faint">поз. {position(q.prevPosition)} → {position(q.position)}</span>
							</div>
						{/each}
					</div>
				{/if}
			{/each}
		</div>
		{@render moreButton('drops')}
	</section>
{/if}

{#if data.wrongLang?.length || data.missingLang?.length || data.scripts?.length}
	<section class="panel" id="opp-langs">
		<div class="panel-head"><h2>Языковые версии</h2></div>
		<p class="hint">
			Где Google показывает людям страницы не на их языке, и каких переводов не хватает. Если перевод есть, а показывают другой язык — проверьте во вкладке «Индексация», что
			перевод в индексе, и что страницы ссылаются друг на друга через hreflang.
		</p>
		<div class="rows plain">
			{#each data.wrongLang ?? [] as x (x.country)}
				<div class="lrow">
					<span class="fl">{flag(x.country)}</span>
					<span class="ltext">
						<b>{country(x.country)}</b>: {share((x.impressions - x.own) / x.impressions)} показов — на страницах не на языке «{langName(x.lang).toLowerCase()}»
						<span class="faint">
							({num(x.impressions - x.own)} из {num(x.impressions)}{#if x.other?.length}; чаще всего {x.other.map((o) => langName(o.lang).toLowerCase()).join(', ')}{/if})
						</span>
					</span>
				</div>
			{/each}
			{#each data.missingLang ?? [] as x (x.lang)}
				<div class="lrow">
					<span class="fl"><Icon d={I.globe} size={16} /></span>
					<span class="ltext">
						<b>Нет перевода на {langName(x.lang).toLowerCase()}</b> — {num(x.impressions)} показов людям, которые видят страницы на других языках:
						{#each x.countries as c, i (c.country)}{i ? ', ' : ''}{flag(c.country)} {country(c.country)}{/each}
					</span>
				</div>
			{/each}
			{#each data.scripts ?? [] as x (x.script)}
				<div class="lrow">
					<span class="fl"><Icon d={I.alert} size={16} /></span>
					<span class="ltext">
						<b>Запросы, написанные {x.script}, приводят на страницы другого языка</b> ({x.landed.map((l) => langName(l.lang).toLowerCase()).join(', ')}): {num(x.impressions)} показов.
						{#if !x.siteHas?.length}<span class="faint">На сайте нет языка с этим письмом.</span>{/if}
						<span class="examples">{#each x.queries as q (q.query)}<span class="qchip">{q.query}</span>{/each}</span>
					</span>
				</div>
			{/each}
		</div>
	</section>
{/if}

{#if data.conflicts?.length}
	<section class="panel" id="opp-conflicts">
		<div class="panel-head"><h2>Две страницы на один запрос</h2></div>
		<p class="hint">
			В одной стране Google показывает по запросу то одну страницу сайта, то другую, и обе стоят ниже, чем могла бы одна. Если это языковые версии одной страницы — дело в
			hreflang или переводе; если разные страницы — решите, какая главная, и сошлитесь на неё со второй.
		</p>
		<div class="rows plain">
			{#each list('conflicts') as x (x.query)}
				<div class="conflict">
					<div class="c-head">
						<b class="q">{x.query}</b>
						{#if x.country}<span class="faint small">{flag(x.country)} {country(x.country)}</span>{/if}
						<span class="flag {x.sameRoute ? 'warn' : ''}">{x.sameRoute ? 'языковые версии' : 'разные страницы'}</span>
						<span class="faint small num">{num(x.impressions)} показов</span>
					</div>
					{#each x.pages as pg (pg.path)}
						<div class="c-page">
							{@render where(pg)}
							<span class="num faint">{share(pg.impressions / x.impressions)}</span>
							<span class="num faint">поз. {position(pg.position)}</span>
						</div>
					{/each}
				</div>
			{/each}
		</div>
		{@render moreButton('conflicts')}
	</section>
{/if}

{#if data.ideas?.length}
	<section class="panel" id="opp-ideas">
		<div class="panel-head"><h2>Идеи для страниц и статей</h2></div>
		<p class="hint">
			Запросы, под которые у сайта нет своей страницы: вопросы, запросы далеко от топа, конкретные запросы, приведшие на главную, и новые. Хорошие темы для статей или отдельных
			страниц.
		</p>
		<div class="rows">
			<div class="row head"><span>Запрос</span><span>Позиция</span><span>Показы</span><span>Клики</span><span></span></div>
			{#each list('ideas') as x (x.query)}
				<div class="row">
					<span class="main">
						<b class="q">{x.query}</b>
						<span class="tags">
							{#if x.question}<span class="flag">вопрос</span>{/if}
							{#if x.new}<span class="flag ok">новый</span>{/if}
							{#if x.home}<span class="flag">ведёт на главную</span>{/if}
							{#if x.deep}<span class="flag">далеко от топа</span>{/if}
						</span>
						{@render where(x)}
					</span>
					<span class="num" data-l="Позиция"><span class="pos">{position(x.position)}</span></span>
					<span class="num" data-l="Показы">{num(x.impressions)}</span>
					<span class="num" data-l="Клики">{num(x.clicks)}</span>
					<span></span>
				</div>
			{/each}
		</div>
		{@render moreButton('ideas')}
	</section>
{/if}

{#if nothing}
	<div class="panel empty">
		{#if data.range.days < 28}Выберите период подлиннее: за {data.range.days} дней данных мало.{:else}По этим данным улучшать пока нечего: позиции и CTR в норме, падений нет.{/if}
	</div>
{/if}

<style>
	.small {
		font-size: 12.5px;
	}
	section.panel {
		margin-bottom: 14px;
		scroll-margin-top: 12px;
	}
	.gain {
		padding: 16px 18px;
		display: grid;
		gap: 8px;
	}
	.gain-main {
		display: flex;
		align-items: baseline;
		gap: 12px;
		font-size: 14.5px;
		line-height: 1.45;
	}
	.gain-num {
		font-size: 30px;
		font-weight: 750;
		letter-spacing: -0.02em;
		color: var(--ok);
		white-space: nowrap;
	}
	.gain-zero {
		display: flex;
		align-items: center;
		gap: 8px;
		color: var(--ok);
	}
	.gain p {
		margin: 0;
	}
	.jump {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		margin-top: 2px;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 28px;
		padding: 0 10px;
		border: 1px solid var(--line);
		border-radius: 8px;
		background: none;
		color: var(--muted);
		font-size: 12.5px;
		cursor: pointer;
	}
	.chip:hover {
		color: var(--text);
		border-color: var(--accent);
	}
	.chip b {
		color: var(--text);
	}
	.hint {
		margin: -4px 16px 10px;
		font-size: 13px;
		color: var(--muted);
		line-height: 1.5;
		max-width: 900px;
	}
	.rows {
		padding: 0 8px 8px;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 70px 112px 80px 124px;
		gap: 10px;
		align-items: center;
		padding: 8px;
		border-radius: 9px;
		font-size: 13.5px;
	}
	.row:not(.head):hover {
		background: var(--hover);
	}
	.row.drop {
		grid-template-columns: minmax(0, 1fr) 110px 70px 200px;
	}
	.row.head {
		padding-top: 2px;
		padding-bottom: 4px;
		font-size: 11.5px;
		font-weight: 550;
		color: var(--faint);
	}
	.row > :not(:first-child) {
		text-align: right;
		white-space: nowrap;
	}
	/* what a number is measured against, under it */
	.vs {
		display: block;
		font-size: 11.5px;
	}
	.main {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 4px 10px;
		min-width: 0;
	}
	.q {
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.where {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		min-width: 0;
		max-width: 100%;
		padding: 0;
		border: 0;
		background: none;
		color: var(--text);
		font-size: 13px;
		text-align: left;
		cursor: pointer;
	}
	.where:hover .ellipsis:not(.path) {
		color: var(--accent);
		text-decoration: underline;
	}
	.path {
		font-size: 12px;
	}
	.lang {
		flex: none;
		min-width: 26px;
		height: 18px;
		padding: 0 5px;
		border-radius: 5px;
		background: var(--fill);
		color: var(--muted);
		font-size: 10.5px;
		font-weight: 700;
		line-height: 18px;
		text-align: center;
		text-transform: uppercase;
	}
	.pos {
		display: inline-block;
		min-width: 36px;
		padding: 1px 6px;
		border-radius: 6px;
		background: var(--fill);
		font-weight: 650;
		text-align: center;
	}
	.up {
		color: var(--ok);
		font-weight: 650;
		white-space: nowrap;
	}
	.down {
		color: var(--danger);
		font-weight: 600;
		font-size: 12px;
	}
	.bad {
		color: var(--danger);
		font-weight: 600;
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
		font-weight: 550;
		white-space: nowrap;
	}
	.flag.warn {
		background: color-mix(in srgb, var(--warn) 16%, transparent);
		color: var(--warn);
	}
	.flag.danger {
		background: color-mix(in srgb, var(--danger) 14%, transparent);
		color: var(--danger);
	}
	.flag.ok {
		background: color-mix(in srgb, var(--ok) 15%, transparent);
		color: var(--ok);
	}
	.tags {
		display: inline-flex;
		gap: 4px;
		flex-wrap: wrap;
	}
	.reason {
		display: grid !important;
		justify-items: end;
		gap: 2px;
	}
	.toggle {
		display: grid;
		place-items: center;
		width: 22px;
		height: 22px;
		margin-left: -4px;
		border: 0;
		border-radius: 6px;
		background: none;
		color: var(--faint);
		cursor: pointer;
	}
	.toggle:hover {
		background: var(--fill);
		color: var(--text);
	}
	.more-box {
		display: grid;
		gap: 10px;
		margin: 0 8px 10px 34px;
		padding: 12px 14px;
		border-radius: 10px;
		background: var(--fill);
	}
	.snippet {
		display: grid;
		gap: 2px;
		max-width: 620px;
		font-family: Arial, sans-serif;
	}
	.s-title {
		font-size: 17px;
		color: #8ab4f8;
	}
	:global([data-theme='light']) .s-title {
		color: #1a0dab;
	}
	.s-url {
		font-size: 12.5px;
		color: var(--ok);
	}
	.s-desc {
		font-size: 13px;
		color: var(--muted);
		line-height: 1.45;
	}
	.qs,
	.examples {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		align-items: center;
	}
	.examples {
		margin-top: 4px;
	}
	.qchip {
		padding: 2px 8px;
		border-radius: 6px;
		background: var(--card);
		border: 1px solid var(--hairline);
		font-size: 12.5px;
	}
	.acts {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
	}
	/* a row's own actions, right under it */
	.acts.inline {
		gap: 6px;
		padding: 0 8px 8px;
		margin-top: -6px;
	}
	.acts.inline .btn {
		height: 26px;
		font-size: 12px;
	}
	.qline {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto auto;
		gap: 14px;
		font-size: 13px;
	}
	.more {
		margin: 0 0 12px 16px;
	}
	.plain {
		display: grid;
		gap: 2px;
		padding: 0 8px 10px;
	}
	.lrow {
		display: flex;
		gap: 10px;
		align-items: flex-start;
		padding: 8px;
		border-radius: 9px;
		font-size: 13.5px;
		line-height: 1.5;
	}
	.lrow:hover {
		background: var(--hover);
	}
	.fl {
		flex: none;
		width: 22px;
		display: grid;
		place-items: center;
		font-size: 16px;
		color: var(--faint);
		padding-top: 1px;
	}
	.ltext {
		min-width: 0;
	}
	.conflict {
		display: grid;
		gap: 4px;
		padding: 10px 8px;
		border-radius: 9px;
	}
	.conflict + .conflict {
		border-top: 1px solid var(--hairline);
	}
	.c-head {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
	}
	.c-page {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 50px 70px;
		gap: 10px;
		align-items: center;
		padding-left: 14px;
		font-size: 13px;
	}
	.c-page > .num {
		text-align: right;
	}
	@media (max-width: 760px) {
		.row.head {
			display: none;
		}
		.row,
		.row.drop {
			grid-template-columns: repeat(4, minmax(0, 1fr));
			gap: 4px 8px;
			padding: 10px 8px;
			font-size: 13px;
		}
		.row.drop > .reason {
			grid-column: span 2;
		}
		.row + .row,
		.more-box + .row {
			border-top: 1px solid var(--hairline);
			border-radius: 0;
		}
		.row > .main {
			grid-column: 1 / -1;
		}
		.row > :not(:first-child) {
			text-align: left;
			white-space: normal;
		}
		.row > [data-l]::before {
			content: attr(data-l);
			display: block;
			font-size: 10.5px;
			color: var(--faint);
			white-space: nowrap;
			overflow: hidden;
			text-overflow: ellipsis;
		}
		.row > span:empty {
			display: none;
		}
		.reason {
			justify-items: start;
		}
		.more-box {
			margin-left: 8px;
		}
		.gain-main {
			flex-direction: column;
			gap: 2px;
		}
		.c-page {
			grid-template-columns: minmax(0, 1fr) auto;
			padding-left: 0;
		}
		.c-page > .num:last-child {
			display: none;
		}
	}
</style>
