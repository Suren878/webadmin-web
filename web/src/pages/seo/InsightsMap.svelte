<script>
	import { tick } from 'svelte';
	import { num } from '../../lib/format.js';
	import { to, query, route, setQuery } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let { site, report } = $props();

	const nodes = $derived(report.nodes.map((n, id) => ({ ...n, id })));
	const groups = $derived(report.groups);
	const path = $derived((void route.search, query().get('path')));
	const requested = $derived(nodes.find((n) => n.path === path));
	const isolated = (node) => !node.incoming && !node.outgoing;
	const partial = $derived(report.total > nodes.length || report.edges > nodes.reduce((n, page) => n + page.links.length, 0));
	const options = [
		['all', 'Все статьи'], ['isolated', 'Изолированные'], ['noIn', 'Без входящих'],
		['noOut', 'Без исходящих'], ['locked', 'Зарезервированные']
	];

	let term = $state('');
	let kind = $state('all');
	let topic = $state('');
	let diagram = $state();
	const group = $derived(groups.find((g) => g.topic === topic));
	const search = $derived(term.trim().toLowerCase());
	const visible = $derived(nodes.filter((n) =>
		(!group || group.members.includes(n.id)) &&
		(n.path + ' ' + n.title).toLowerCase().includes(search) &&
		(kind === 'all' || kind === 'isolated' && isolated(n) || kind === 'noIn' && !n.incoming ||
		 kind === 'noOut' && !n.outgoing || kind === 'locked' && n.locked || kind === 'missing' && group?.missing.includes(n.id)))
		.sort((a, b) => b.incoming + b.outgoing - a.incoming - a.outgoing));
	let limit = $derived((void visible, 20));
	const active = $derived(visible.find((n) => n.path === path) ?? visible.find((n) => n.id === group?.hub)
		?? visible[0]);
	const incoming = $derived(active ? nodes.filter((n) => n.links.includes(active.id)) : []);
	const outgoing = $derived(active?.links.map((id) => nodes[id]) ?? []);
	const pageSize = 5;
	let left = $derived((void active, 0));
	let right = $derived((void active, 0));
	const sources = $derived(incoming.slice(left, left + pageSize));
	const targets = $derived(outgoing.slice(right, right + pageSize));
	const height = $derived(Math.max(3, sources.length, targets.length) * 78);

	function publicURL(path) {
		try {
			const root = new URL(site.origin);
			const url = new URL(path, root.origin);
			if (path.startsWith('/') && ['http:', 'https:'].includes(url.protocol) &&
				url.origin === root.origin && !url.username && !url.password) return url.href;
		} catch {
			// A site can be missing its public address.
		}
		return '';
	}

	function clear() {
		term = '';
		kind = 'all';
		topic = '';
		setQuery({ path: null });
	}

	async function focus(node) {
		if (!visible.includes(node)) {
			term = '';
			kind = 'all';
			if (!group?.members.includes(node.id)) topic = '';
		}
		setQuery({ path: node.path });
		await tick();
		diagram?.focus({ preventScroll: true });
		diagram?.scrollIntoView({ block: 'nearest' });
	}

	function chooseTopic(value) {
		term = '';
		kind = 'all';
		topic = value;
		const hub = groups.find((g) => g.topic === value)?.hub;
		setQuery({ path: nodes[hub]?.path ?? null });
	}
</script>

{#snippet status(node)}
	{#if node.locked}<span class="pill warn">Зарезервировано</span>{/if}
	{#if isolated(node)}<span class="pill">Изолирована</span>{/if}
{/snippet}

{#snippet branch(rows, isRight)}
	<div class="branch" class:target={isRight}>
		{#each rows as row}
			<button class="node" class:reserved={row.locked} title={row.title + ' · ' + row.path} onclick={() => focus(row)}>
				<b>{row.title || row.path}</b>
				<span class="ellipsis">{row.locked ? 'Зарезервировано' : row.path}</span>
			</button>
		{:else}
			<span class="absent">{(isRight ? active.outgoing : active.incoming) ? 'За пределами карты' : 'Нет ссылок'}</span>
		{/each}
	</div>
{/snippet}

{#snippet curves(rows, isRight)}
	<svg class="flows" height={height} viewBox={'0 0 100 ' + height} preserveAspectRatio="none" aria-hidden="true">
		{#each rows as _, i}
			{@const y = height / 2 + (i - (rows.length - 1) / 2) * 78}
			{@const from = isRight ? height / 2 : y}
			{@const to = isRight ? y : height / 2}
			<path d={'M0 ' + from + ' C50 ' + from + ' 50 ' + to + ' 100 ' + to} vector-effect="non-scaling-stroke" />
		{/each}
	</svg>
{/snippet}

{#snippet pager(rows, first, change, label)}
	{#if rows.length > pageSize}
		<div class="pager">
			<button class="btn small" disabled={!first} aria-label={'Предыдущие ' + label} onclick={() => change(first - pageSize)}><Icon d={I.left} size={13} /></button>
			<span>{first + 1}–{Math.min(first + pageSize, rows.length)} из {rows.length}</span>
			<button class="btn small" disabled={first + pageSize >= rows.length} aria-label={'Следующие ' + label} onclick={() => change(first + pageSize)}><Icon d={I.right} size={13} /></button>
		</div>
	{/if}
{/snippet}

<section class="panel">
	<div class="panel-head">
		<h2>Карта внутренних ссылок</h2>
		<a class="link" href={to('/articles/' + site.key)}>Все статьи →</a>
	</div>
	<div class="panel-body">
		<div class="summary">
			<span>Оригиналы <b>{num(report.total)}</b></span>
			<span>Ссылки <b>{num(report.edges)}</b></span>
			<span>Группы <b>{num(groups.length)}</b></span>
			<button class="toggle" aria-pressed={kind === 'isolated'} onclick={() => { const show = kind !== 'isolated'; clear(); if (show) kind = 'isolated'; }}>
				Изолированные <b>{num(report.isolated)}</b>
			</button>
		</div>
		<p class="muted">Учитываются ссылки из текстов оригиналов. Меню и автоматические блоки исключены. Темы сгруппированы по словам в заголовках свободных статей.</p>
		{#if partial || report.partialGroups}
			<p class="note">На карте {num(nodes.length)} из {num(report.total)} статей и до 32 исходящих ссылок на статью. Часть групп или ссылок не вошла в отчёт. Число ссылок и изолированных статей рассчитано по всем оригиналам.</p>
		{/if}
		{#if path && !requested}
			<p class="note">Выбранной статьи нет на карте. Откройте её в списке статей.</p>
		{/if}
		{#if nodes.length}
			<div class="tools">
				<input class="input" type="search" placeholder="Заголовок или адрес" aria-label="Найти статью" bind:value={term} />
				<select class="select" aria-label="Тематическая группа" value={topic} onchange={(e) => chooseTopic(e.currentTarget.value)}>
					<option value="">Все темы</option>
					{#each groups as g}<option value={g.topic}>{g.topic} · {g.members.length}</option>{/each}
				</select>
				<select class="select" aria-label="Фильтр по ссылкам" bind:value={kind}>
					{#each options as [value, name]}<option {value}>{name}</option>{/each}
					{#if group}<option value="missing">Без ссылки из опорной</option>{/if}
				</select>
			</div>
			{#if group}
				<div class="context">
					<span>Тема «{group.topic}» · статей {group.members.length}</span>
					<button class="toggle" onclick={() => focus(nodes[group.hub])}>Опорная статья · {nodes[group.hub].title}</button>
					{#if group.missing.length}
						<button class="toggle" aria-pressed={kind === 'missing'} onclick={() => { term = ''; kind = kind === 'missing' ? 'all' : 'missing'; }}>
							Без ссылки из опорной · {group.missing.length}
						</button>
					{:else}
						<span class="muted">Из опорной статьи есть переходы ко всем статьям группы.</span>
					{/if}
				</div>
			{:else if groups.length}
				<div class="context">
					<span class="muted">Темы</span>
					{#each groups.slice(0, 5) as g}
						<button class="toggle" onclick={() => chooseTopic(g.topic)}>{g.topic} · {g.members.length}</button>
					{/each}
				</div>
			{/if}
		{/if}
		{#if active}
			{@const url = publicURL(active.path)}
			<div class="diagram" tabindex="-1" bind:this={diagram}>
				<div class="side">
					<b>Входящие · {active.incoming}</b>
					{@render branch(sources, false)}
					<div class="footer">{@render pager(incoming, left, (v) => left = v, 'входящие ссылки')}</div>
				</div>
				{@render curves(sources, false)}
				<div class="center" class:reserved={active.locked} class:linked={sources.length > 0} aria-live="polite">
					{@render status(active)}
					<h3>{active.title || active.path}</h3>
					{#if url}
						<a class="link" href={url} target="_blank" rel="noopener noreferrer">{active.path} <Icon d={I.external} size={13} /></a>
					{:else}
						<span class="muted">{active.path}</span>
					{/if}
					<div><a class="link" href={to('/seo/' + site.key + '?page=' + encodeURIComponent(active.path))}>Отчёт Google →</a></div>
				</div>
				{@render curves(targets, true)}
				<div class="side">
					<b>Исходящие · {active.outgoing}</b>
					{@render branch(targets, true)}
					<div class="footer">{@render pager(outgoing, right, (v) => right = v, 'исходящие ссылки')}</div>
				</div>
			</div>
			<div class="muted">
				{#if active.locked}
					Статья зарезервирована для отдельной работы. Сверьте её статус перед изменениями.
				{:else if isolated(active)}
					У этой статьи нет связей с другими оригиналами. Проверьте, где читателю пригодится переход к ней.
				{:else}
					Выберите соседнюю статью, чтобы перейти к её связям. Фильтры действуют на список статей.
				{/if}
			</div>
		{:else if nodes.length}
			<div class="empty">По заданным условиям нет статей. <button class="btn small" onclick={clear}>Сбросить фильтры</button></div>
		{:else}
			<div class="empty">Здесь появятся связи между опубликованными оригиналами статей.</div>
		{/if}
	</div>
</section>

{#if visible.length}
	<section class="panel">
		<div class="panel-head">
			<h2>Статьи · {num(visible.length)}</h2>
			{#if search || kind !== 'all' || topic}<button class="btn small" onclick={clear}>Сбросить фильтры</button>{/if}
		</div>
		<div class="panel-body">
			{#each visible.slice(0, limit) as node}
				<button class="entry" aria-pressed={node.id === active.id} onclick={() => focus(node)}>
					<span>
						<b>{node.title}</b> {@render status(node)}
						{#if group?.hub === node.id}<span class="pill accent">Опорная</span>
						{:else if group?.missing.includes(node.id)}<span class="pill">Без ссылки из опорной</span>{/if}
						<span class="path">{node.path}</span>
					</span>
					<span class="muted">Входящие {node.incoming} · исходящие {node.outgoing}</span>
					<Icon d={I.right} size={14} />
				</button>
			{/each}
			{#if limit < visible.length}<button class="btn small more" onclick={() => limit += 20}>Показать ещё {Math.min(20, visible.length - limit)}</button>{/if}
		</div>
	</section>
{/if}

<style>
	.summary, .context, .pager { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 16px; }
	.summary { color: var(--muted); }
	.summary b { font-size: 17px; color: var(--text); margin-left: 3px; }
	.toggle {
		border: none;
		background: var(--accent-wash);
		color: var(--accent-text);
		border-radius: 7px;
		padding: 4px 8px;
		cursor: pointer;
		text-align: left;
	}
	.toggle:hover, .toggle[aria-pressed='true'] { background: var(--accent-soft); }
	.tools { display: grid; grid-template-columns: minmax(0, 1fr) 28% 215px; gap: 8px; }
	.context { margin-top: 12px; gap: 6px 8px; }
	.diagram {
		display: grid;
		grid-template-columns: 28% 6% 32% 6% 28%;
		align-items: center;
		margin: 16px 0 10px;
		padding: 12px;
		border: 1px solid var(--hairline);
		background: radial-gradient(var(--line) 0.8px, transparent 1px) 0 0 / 14px 14px;
		border-radius: 12px;
	}
	.diagram:focus { outline: none; }
	.side { display: flex; flex-direction: column; min-width: 0; text-align: center; }
	.side > b, .footer { min-height: 34px; display: grid; align-items: center; }
	.pager { justify-content: center; font-size: 12px; gap: 6px; margin-top: 3px; }
	.pager button { padding: 0 6px; }
	.branch { display: grid; gap: 8px; }
	.absent { font-size: 12px; color: var(--muted); padding: 20px 0; }
	.node, .center {
		background: var(--card);
		border: 1px solid var(--line);
		border-radius: 10px;
		padding: 8px 10px;
		position: relative;
	}
	.node {
		text-align: left;
		height: 70px;
		cursor: pointer;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-content: center;
	}
	.node b { display: -webkit-box; line-height: 17px; -webkit-line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden; }
	.node span { color: var(--muted); font-size: 12px; }
	.node:hover { border-color: var(--accent); background: var(--card-2); }
	.center {
		padding: 16px;
		background: linear-gradient(var(--accent-wash), var(--accent-wash)), var(--card);
		border-color: var(--accent);
		text-align: center;
	}
	.center h3 { margin: 6px 0; font-size: 15px; }
	.center > div { margin-top: 12px; }
	.center :global(svg) { display: inline; }
	.reserved { border-color: var(--warn); }
	.reserved span { color: var(--warn); }
	.flows { width: 100%; }
	path { fill: none; stroke: var(--accent); stroke-width: 1.5px; }
	.linked::before, .target .node::before {
		position: absolute;
		content: '';
		border: 5px solid transparent;
		border-left: 7px solid var(--accent);
		left: -8px;
		top: calc(50% - 5px);
	}
	.entry {
		width: 100%;
		text-align: left;
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto 16px;
		align-items: center;
		gap: 8px;
		background: transparent;
		border: none;
		border-radius: 8px;
		cursor: pointer;
		padding: 10px;
	}
	.entry:hover { background: var(--hover); }
	.entry[aria-pressed='true'] { background: var(--accent-wash); }
	.path { display: block; color: var(--muted); font-size: 12px; }
	.more { margin-top: 10px; }
	@container (max-width: 660px) {
		.tools { grid-template-columns: repeat(2, minmax(0, 1fr)); }
		.tools input { grid-column: 1 / -1; }
		.diagram { grid-template-columns: minmax(0, 1fr); gap: 10px; }
		.flows { display: none; }
		.linked::before, .target .node::before { display: none; }
		.side > b::before { content: '↓'; color: var(--accent-text); margin-right: 5px; }
		.side > b { display: flex; justify-content: center; }
		.footer:empty { display: none; }
		.branch { grid-template-columns: repeat(auto-fit, minmax(min(150px, 100%), 1fr)); }
		.entry { grid-template-columns: minmax(0, 1fr); gap: 3px; }
		.entry :global(svg) { display: none; }
	}
	@container (max-width: 430px) { .tools { grid-template-columns: minmax(0, 1fr); } }
</style>
