<script>
	// The head of the menu, in line with the top bar: the admin's mark and name, and under the
	// name what it looks at — all projects (the overview) or one. A click opens the list: «Все
	// проекты», every project with who is on it now, and (for an admin) a way to connect another
	// server. Another project opens in the same section. Arrows move through the list; with many
	// projects a field finds one by name.
	import { SECTION_IDS } from '../lib/sections.js';
	import { saved } from '../lib/saved.js';
	import { fly, scale } from 'svelte/transition';
	import { cubicOut, backOut } from 'svelte/easing';
	import { app, allSites, isAdmin } from '../lib/state.svelte.js';
	import { route, go, to } from '../lib/router.svelte.js';
	import { plural } from '../lib/format.js';
	import { reduced } from '../lib/motion.js';
	import Icon, { I } from './Icon.svelte';

	/** @type {{ siteKey: string, global: boolean, mini?: boolean }} */
	let { siteKey, global, mini = false } = $props();

	const sites = $derived(allSites());
	const current = $derived(global ? null : sites.find((s) => s.key === siteKey));
	const section = $derived(route.path.split('/')[1] || '');
	const SECTIONS = SECTION_IDS;
	/** a field that finds a project, when there are many */
	const MANY = 7;

	let open = $state(false);
	let q = $state('');
	/** @type {HTMLElement | undefined} */
	let wrap = $state();
	/** @type {HTMLButtonElement | undefined} */
	let button = $state();

	const hue = (s) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
	const initial = (s) => s.slice(0, 1).toUpperCase();
	const shown = $derived.by(() => {
		const t = q.trim().toLowerCase();
		return t ? sites.filter((s) => s.name.toLowerCase().includes(t) || s.host.toLowerCase().includes(t)) : sites;
	});
	const total = $derived(sites.reduce((n, s) => n + (app.live[s.key] ?? 0), 0));

	// the section looked at last, for a project chosen from the overview
	$effect(() => {
		if (SECTIONS.includes(section)) saved.set('section', section);
	});
	function lastSection() {
		const s = saved.get('section');
		return s && SECTIONS.includes(s) ? s : 'traffic';
	}

	function toggle(focusList = false) {
		open = !open;
		q = '';
		// from the keyboard: straight into the list, on the current choice (or the field)
		if (open && focusList) requestAnimationFrame(() => (wrap?.querySelector('.find') ?? wrap?.querySelector('.opt.on') ?? wrap?.querySelector('.opt'))?.focus());
	}
	function close(back = false) {
		open = false;
		if (back) button?.focus();
	}
	function choose(key) {
		close();
		if (!key) go('/');
		else go(`/${SECTIONS.includes(section) ? section : lastSection()}/${key}`);
	}

	function outside(e) {
		if (open && wrap && !wrap.contains(/** @type {Node} */ (e.target))) close();
	}
	function keys(e) {
		if (!open) return;
		if (e.key === 'Escape') {
			e.preventDefault();
			close(true);
		} else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
			const opts = /** @type {HTMLElement[]} */ ([...(wrap?.querySelectorAll('.find, .opt') ?? [])]);
			if (!opts.length) return;
			e.preventDefault();
			const i = opts.indexOf(/** @type {HTMLElement} */ (document.activeElement));
			const next = e.key === 'ArrowDown' ? (i + 1) % opts.length : i <= 0 ? opts.length - 1 : i - 1;
			opts[next].focus();
		} else if (e.key === 'Enter' && /** @type {HTMLElement} */ (e.target).classList?.contains('find') && shown.length) {
			e.preventDefault();
			choose(shown[0].key);
		}
	}
</script>

<svelte:window onpointerdown={outside} onkeydown={keys} />

<div class="switch" class:mini bind:this={wrap}>
	<button
		class="now"
		class:open
		bind:this={button}
		onclick={(e) => toggle(e.detail === 0)}
		onkeydown={(e) => e.key === 'ArrowDown' && !open && (e.preventDefault(), toggle(true))}
		aria-haspopup="listbox"
		aria-expanded={open}
		aria-label="WebAdmin: {current ? current.name : 'все проекты'}. Выбрать проект"
		title={mini ? (current ? current.name : 'Все проекты') : ''}
	>
		<span class="mark">
			<img src={to('/favicon.svg')} alt="" width="36" height="36" />
			{#if current}
				{#key current.key}
					<span class="badge" style:--h={hue(current.name)} in:scale={{ start: 0.3, duration: reduced() ? 0 : 280, easing: backOut }}>{initial(current.name)}</span>
				{/key}
			{/if}
		</span>
		<span class="words fade">
			<b>WebAdmin</b>
			{#key current?.key ?? ''}
				<span class="scope ellipsis" in:fly={{ y: 5, duration: reduced() ? 0 : 220, easing: cubicOut }}>{current ? current.name : 'Все проекты'}</span>
			{/key}
		</span>
		<span class="updown fade"><Icon d={I.updown} size={16} stroke={2} /></span>
	</button>

	{#if open}
		<div class="list" role="listbox" aria-label="Проекты" transition:fly={{ y: mini ? 0 : -6, x: mini ? -6 : 0, duration: reduced() ? 0 : 170, easing: cubicOut }}>
			{#if sites.length >= MANY}
				<label class="find-row">
					<Icon d={I.search} size={15} />
					<input class="find" placeholder="Найти проект" bind:value={q} aria-label="Найти проект" />
				</label>
			{/if}
			<button class="opt" class:on={!current} role="option" aria-selected={!current} onclick={() => choose('')}>
				<span class="avatar all"><Icon d={I.grid} size={14} stroke={2} /></span>
				<span class="words-o"><b>Все проекты</b><span class="sub">обзор · {sites.length} {plural(sites.length, 'проект', 'проекта', 'проектов')}</span></span>
				{#if total}<span class="live-n" title="Сейчас на сайтах"><span class="dot live"></span>{total}</span>{/if}
				{#if !current}<Icon d={I.check} size={15} stroke={2.4} class="tick" />{/if}
			</button>
			{#if sites.length}<div class="label">Проекты</div>{/if}
			{#each shown as s (s.key)}
				<button class="opt" class:on={current?.key === s.key} role="option" aria-selected={current?.key === s.key} onclick={() => choose(s.key)}>
					<span class="avatar" style:--h={hue(s.name)}>{initial(s.name)}</span>
					<span class="words-o"><b class="ellipsis">{s.name}</b><span class="ellipsis sub">{s.host}</span></span>
					{#if app.live[s.key]}<span class="live-n" title="Сейчас на сайте"><span class="dot live"></span>{app.live[s.key]}</span>{/if}
					{#if current?.key === s.key}<Icon d={I.check} size={15} stroke={2.4} class="tick" />{/if}
				</button>
			{:else}
				{#if sites.length}<div class="none">Ничего не нашлось</div>{/if}
			{/each}
			{#if isAdmin()}
				<div class="sep"></div>
				<button class="opt add" onclick={() => (close(), go('/settings'))}>
					<span class="avatar plus"><Icon d={I.plus} size={14} stroke={2.2} /></span>
					<span class="words-o"><b>Подключить сервер</b></span>
				</button>
			{/if}
		</div>
	{/if}
</div>

<style>
	/* words fade out when the menu folds; the mark stays where it is */
	.fade {
		transition: opacity 0.18s ease;
	}
	.mini .fade {
		opacity: 0;
		pointer-events: none;
	}
	/* as high as the top bar beside it */
	.switch {
		position: relative;
		z-index: 6;
		display: flex;
		align-items: center;
		height: 62px;
		flex: none;
	}
	.now {
		display: flex;
		align-items: center;
		gap: 12px;
		width: 100%;
		height: 52px;
		padding: 0 10px 0 5px;
		border: 1px solid transparent;
		border-radius: 15px;
		background: none;
		color: var(--text);
		text-align: left;
		cursor: pointer;
		transition:
			background 0.15s,
			border-color 0.15s,
			width 0.22s var(--ease);
	}
	.now:hover {
		background: var(--hover);
	}
	.now.open {
		background: var(--raise);
		border-color: var(--raise-line);
	}
	.now:hover .updown,
	.now.open .updown {
		color: var(--text);
	}
	.mark {
		position: relative;
		flex: none;
		width: 36px;
		height: 36px;
	}
	.mark img {
		display: block;
		border-radius: 10px;
		/* the mark is a rounded square of its own: a soft violet glow under it */
		box-shadow: 0 6px 18px -6px var(--accent-glow);
		transition: transform 0.22s var(--ease);
	}
	.now:active .mark img {
		transform: scale(0.94);
	}
	/* the chosen project, pinned to the mark: seen in the folded menu too */
	.badge {
		position: absolute;
		right: -6px;
		bottom: -6px;
		display: grid;
		place-items: center;
		width: 19px;
		height: 19px;
		border-radius: 7px;
		background: hsl(var(--h) 55% 52%);
		color: #fff;
		font-size: 10.5px;
		font-weight: 800;
		box-shadow: 0 0 0 2.5px var(--frame);
	}
	.words {
		display: grid;
		flex: 1;
		min-width: 0;
		line-height: 1.22;
	}
	.words b {
		font-size: 16px;
		font-weight: 700;
		letter-spacing: -0.015em;
		white-space: nowrap;
	}
	/* one line under the name; a new choice rises into it */
	.scope {
		grid-area: 2 / 1;
		font-size: 13px;
		font-weight: 550;
		color: var(--muted);
	}
	.updown {
		color: var(--faint);
		flex: none;
		transition: color 0.15s;
	}

	.list {
		position: absolute;
		top: calc(100% - 2px);
		left: 0;
		right: 0;
		display: grid;
		gap: 2px;
		padding: 6px;
		border-radius: 16px;
		background: var(--pop-bg);
		border: 1px solid var(--line);
		box-shadow: var(--shadow);
		max-height: min(70vh, 520px);
		overflow-y: auto;
	}
	.find-row {
		display: flex;
		align-items: center;
		gap: 8px;
		height: 38px;
		margin-bottom: 4px;
		padding: 0 10px;
		border-radius: 10px;
		background: var(--field-bg);
		border: 1px solid var(--line);
		color: var(--faint);
	}
	.find-row:focus-within {
		border-color: var(--accent);
	}
	.find {
		flex: 1;
		min-width: 0;
		border: 0;
		background: none;
		color: var(--text);
		font: inherit;
		font-size: 13.5px;
		outline: none;
	}
	.opt {
		display: flex;
		align-items: center;
		gap: 11px;
		height: 46px;
		flex: none;
		padding: 0 10px 0 8px;
		border: 0;
		border-radius: 11px;
		background: none;
		color: var(--muted);
		text-align: left;
		cursor: pointer;
		transition:
			background 0.12s,
			color 0.12s;
	}
	.opt:hover,
	.opt:focus-visible {
		background: var(--hover);
		color: var(--text);
		outline: none;
	}
	.opt.on {
		color: var(--text);
		background: rgba(139, 92, 246, 0.14);
	}
	.avatar {
		display: grid;
		place-items: center;
		width: 26px;
		height: 26px;
		border-radius: 8px;
		background: hsl(var(--h) 55% 52%);
		color: #fff;
		font-size: 12.5px;
		font-weight: 800;
		flex: none;
	}
	.avatar.all {
		background: linear-gradient(135deg, var(--accent), var(--accent-2));
	}
	.avatar.plus {
		background: var(--fill);
		color: var(--muted);
	}
	.words-o {
		display: grid;
		flex: 1;
		min-width: 0;
		line-height: 1.25;
	}
	.words-o b {
		font-size: 14px;
		font-weight: 650;
	}
	.sub {
		font-size: 12px;
		color: var(--faint);
	}
	.opt :global(.tick) {
		color: var(--accent-text);
		flex: none;
	}
	.live-n {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		font-size: 12.5px;
		font-weight: 650;
		color: var(--ok);
		font-variant-numeric: tabular-nums;
	}
	.label {
		padding: 8px 10px 4px;
		font-size: 11.5px;
		font-weight: 600;
		color: var(--faint);
	}
	.none {
		padding: 10px;
		font-size: 13px;
		color: var(--faint);
	}
	.sep {
		height: 1px;
		margin: 4px 6px;
		background: var(--hairline);
	}
	.add .words-o b {
		font-weight: 550;
	}

	/* folded: the mark alone, the list opens beside it */
	.mini .now {
		width: 50px;
	}
	.mini .list {
		top: 5px;
		left: calc(100% + 10px);
		right: auto;
		width: 280px;
	}
</style>
