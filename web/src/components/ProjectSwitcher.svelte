<script>
	// Which project the admin looks at: all of them (the overview) or one. A plate with the
	// current choice opens a list: «Все проекты», every project with who is on it now, and a way
	// to connect another server. Another project opens in the same section.
	import { fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { app, allSites } from '../lib/state.svelte.js';
	import { route, go } from '../lib/router.svelte.js';
	import { reduced } from '../lib/motion.js';
	import Icon, { I } from './Icon.svelte';

	/** @type {{ siteKey: string, global: boolean, mini?: boolean }} */
	let { siteKey, global, mini = false } = $props();

	const sites = $derived(allSites());
	const current = $derived(global ? null : sites.find((s) => s.key === siteKey));
	const section = $derived(route.path.split('/')[1] || '');
	const SECTIONS = ['traffic', 'articles', 'seo'];

	let open = $state(false);
	/** @type {HTMLElement | undefined} */
	let wrap = $state();

	const hue = (s) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);

	// the section looked at last, for a project chosen from the overview
	$effect(() => {
		if (SECTIONS.includes(section)) {
			try {
				localStorage.setItem('section', section);
			} catch {
				/* private mode */
			}
		}
	});
	function lastSection() {
		try {
			const s = localStorage.getItem('section');
			if (s && SECTIONS.includes(s)) return s;
		} catch {
			/* private mode */
		}
		return 'traffic';
	}

	function choose(key) {
		open = false;
		if (!key) go('/');
		else go(`/${SECTIONS.includes(section) ? section : lastSection()}/${key}`);
	}

	function outside(e) {
		if (open && wrap && !wrap.contains(/** @type {Node} */ (e.target))) open = false;
	}
	function keys(e) {
		if (open && e.key === 'Escape') {
			open = false;
			wrap?.querySelector('button')?.focus();
		}
	}
	const total = $derived(sites.reduce((n, s) => n + (app.live[s.key] ?? 0), 0));
</script>

<svelte:window onpointerdown={outside} onkeydown={keys} />

<div class="switch" class:mini bind:this={wrap}>
	<button class="now" class:open onclick={() => (open = !open)} aria-haspopup="listbox" aria-expanded={open} title={mini ? (current ? current.name : 'Все проекты') : ''}>
		{#if current}
			<span class="avatar" style:--h={hue(current.name)}>{current.name.slice(0, 1).toUpperCase()}</span>
			<span class="words fade">
				<b class="ellipsis">{current.name}</b>
				<span class="ellipsis sub">{current.host}</span>
			</span>
		{:else}
			<span class="avatar all"><Icon d={I.grid} size={15} stroke={2} /></span>
			<span class="words fade">
				<b class="ellipsis">Все проекты</b>
				<span class="ellipsis sub">{sites.length} {sites.length === 1 ? 'проект' : sites.length < 5 && sites.length > 1 ? 'проекта' : 'проектов'}{total ? ` · ${total} на сайтах` : ''}</span>
			</span>
		{/if}
		<span class="updown fade"><Icon d={I.updown} size={15} stroke={2} /></span>
	</button>

	{#if open}
		<div class="list" role="listbox" aria-label="Проекты" transition:fly={{ y: mini ? 0 : -6, x: mini ? -6 : 0, duration: reduced() ? 0 : 170, easing: cubicOut }}>
			<button class="opt" class:on={!current} role="option" aria-selected={!current} onclick={() => choose('')}>
				<span class="avatar all"><Icon d={I.grid} size={14} stroke={2} /></span>
				<span class="words"><b>Все проекты</b><span class="sub">обзор</span></span>
				{#if !current}<Icon d={I.check} size={15} stroke={2.4} class="tick" />{/if}
			</button>
			{#if sites.length}<div class="label">Проекты</div>{/if}
			{#each sites as s (s.key)}
				<button class="opt" class:on={current?.key === s.key} role="option" aria-selected={current?.key === s.key} onclick={() => choose(s.key)}>
					<span class="avatar" style:--h={hue(s.name)}>{s.name.slice(0, 1).toUpperCase()}</span>
					<span class="words"><b class="ellipsis">{s.name}</b><span class="ellipsis sub">{s.host}</span></span>
					{#if app.live[s.key]}<span class="live-n" title="Сейчас на сайте"><span class="dot live"></span>{app.live[s.key]}</span>{/if}
					{#if current?.key === s.key}<Icon d={I.check} size={15} stroke={2.4} class="tick" />{/if}
				</button>
			{/each}
			<div class="sep"></div>
			<button class="opt add" onclick={() => ((open = false), go('/settings'))}>
				<span class="avatar plus"><Icon d={I.plus} size={14} stroke={2.2} /></span>
				<span class="words"><b>Подключить сервер</b></span>
			</button>
		</div>
	{/if}
</div>

<style>
	/* words fade out when the menu folds */
	.fade {
		transition: opacity 0.18s ease;
	}
	.mini .fade {
		opacity: 0;
		pointer-events: none;
	}
	.switch {
		position: relative;
		z-index: 6;
	}
	.now {
		display: flex;
		align-items: center;
		gap: 11px;
		width: 100%;
		height: 50px;
		padding: 0 10px 0 9px;
		border: 1px solid var(--line);
		border-radius: 14px;
		background: var(--raise);
		color: var(--text);
		text-align: left;
		cursor: pointer;
		transition:
			background 0.15s,
			border-color 0.15s,
			width 0.22s var(--ease),
			padding 0.22s var(--ease);
	}
	.now:hover,
	.now.open {
		background: var(--raise-hover);
		border-color: var(--raise-line);
	}
	.avatar {
		display: grid;
		place-items: center;
		width: 30px;
		height: 30px;
		border-radius: 9px;
		background: hsl(var(--h) 55% 52%);
		color: #fff;
		font-size: 14px;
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
	.words {
		display: grid;
		flex: 1;
		min-width: 0;
		line-height: 1.25;
	}
	.words b {
		font-size: 14px;
		font-weight: 650;
	}
	.sub {
		font-size: 12px;
		color: var(--faint);
	}
	.updown {
		color: var(--faint);
		flex: none;
	}

	.list {
		position: absolute;
		top: calc(100% + 8px);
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
	.opt {
		display: flex;
		align-items: center;
		gap: 11px;
		height: 46px;
		padding: 0 10px 0 8px;
		border: 0;
		border-radius: 11px;
		background: none;
		color: var(--muted);
		text-align: left;
		cursor: pointer;
		transition: background 0.12s, color 0.12s;
	}
	.opt:hover {
		background: var(--hover);
		color: var(--text);
	}
	.opt.on {
		color: var(--text);
		background: rgba(139, 92, 246, 0.14);
	}
	.opt .avatar {
		width: 26px;
		height: 26px;
		border-radius: 8px;
		font-size: 12.5px;
	}
	.opt :global(.tick) {
		color: var(--accent-text);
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
	.sep {
		height: 1px;
		margin: 4px 6px;
		background: var(--hairline);
	}
	.add .words b {
		font-weight: 550;
	}

	/* folded: the avatar alone, the list opens beside it */
	.mini .now {
		width: 48px;
		padding: 0 0 0 8px;
		border-color: transparent;
		background: none;
	}
	.mini .list {
		top: 0;
		left: calc(100% + 10px);
		right: auto;
		width: 280px;
	}
</style>
