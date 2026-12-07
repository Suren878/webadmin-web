<script>
	// The admin's menu, on the window's dark base. Its head, in line with the top bar, is the admin's
	// name with what it looks at under it (all projects or one) and opens the list of projects;
	// from the sheet's top down, the pages of that choice — the overview for all projects, the
	// sections of one project. Settings are a dialog from the top bar.
	// A lit plate slides to the open page. The menu folds into a rail of icons without moving them.
	import { onMount, tick } from 'svelte';
	import { app, allSites, loadSeo, loadLive } from '../lib/state.svelte.js';
	import { route, to } from '../lib/router.svelte.js';
	import ProjectSwitcher from './ProjectSwitcher.svelte';
	import Icon, { I } from './Icon.svelte';
	import { SECTIONS, SECTION_IDS } from '../lib/sections.js';

	/** @type {{ siteKey: string, mini?: boolean, drawer?: boolean, ontoggle?: () => void }} */
	let { siteKey, mini = false, drawer = false, ontoggle } = $props();

	/** a phone: the menu is a drawer, and out of the keyboard's way while closed */
	let phone = $state(typeof matchMedia === 'function' && matchMedia('(max-width: 760px)').matches);
	$effect(() => {
		const mq = matchMedia('(max-width: 760px)');
		const on = () => (phone = mq.matches);
		mq.addEventListener('change', on);
		return () => mq.removeEventListener('change', on);
	});

	const sites = $derived(allSites());
	const section = $derived(route.path.split('/')[1] || '');
	/** all projects (the overview) or one project (its sections) */
	const global = $derived(!SECTION_IDS.includes(section));
	const current = $derived(global ? undefined : sites.find((s) => s.key === siteKey));

	const drafts = $derived(Object.values(current?.raw?.articles ?? {}).reduce((n, t) => n + (t.draft ?? 0), 0));
	const seoErrors = $derived(app.seo.find((r) => current && String(r.server) === String(current.serverId) && r.site === current.id)?.counts?.error ?? 0);

	/** what a section's badge counts */
	const badges = $derived({
		articles: { badge: drafts, hint: 'черновики' },
		audit: { badge: seoErrors, hint: 'ошибки в последней проверке', bad: true }
	});
	const sections = $derived(SECTIONS.map((s) => ({ ...s, icon: I[s.icon], ...badges[s.id] })));

	// the lit plate under the open section, sliding from one to another
	/** @type {HTMLElement | undefined} */
	let menu = $state();
	let plate = $state({ y: 0, h: 46, shown: false, still: true });
	function place() {
		const el = menu?.querySelector('.item.on');
		if (!(el instanceof HTMLElement)) {
			plate.shown = false;
			return;
		}
		plate = { y: el.offsetTop, h: el.offsetHeight, shown: true, still: !plate.shown };
	}
	/** Keeps the plate on its section while the list above it slides open or shut. */
	let following = 0;
	function follow(ms = 320) {
		const until = performance.now() + ms;
		cancelAnimationFrame(following);
		const step = () => {
			place();
			if (performance.now() < until) following = requestAnimationFrame(step);
		};
		step();
		// and once more when it has surely ended (frames do not run in a hidden tab)
		setTimeout(place, ms + 60);
	}
	$effect(() => {
		void section;
		void siteKey;
		void mini;
		tick().then(() => follow());
	});
	onMount(() => {
		loadSeo();
		const ro = new ResizeObserver(() => place());
		if (menu) ro.observe(menu);
		const t = setInterval(() => document.visibilityState === 'visible' && loadLive(), 60_000);
		return () => {
			clearInterval(t);
			ro.disconnect();
			cancelAnimationFrame(following);
		};
	});
	$effect(() => {
		// the projects are known (or a server was connected): their badges
		if (sites.length) loadLive();
	});
</script>

<aside class="side" class:mini={mini && !drawer} class:drawer inert={phone && !drawer}>
	<div class="rail">
		<ProjectSwitcher {siteKey} {global} mini={mini && !drawer} />

		<nav class="menu" bind:this={menu} aria-label="Меню">
			<span class="plate" class:shown={plate.shown} class:still={plate.still} style:transform="translateY({plate.y}px)" style:height="{plate.h}px" aria-hidden="true"></span>
			{#if current}
				{#each sections as n (n.id)}
					<a href={to(`/${n.id}/${siteKey}`)} class="item" class:on={section === n.id} title={mini ? n.label : ''}>
						<Icon d={n.icon} size={20} stroke={section === n.id ? 2.1 : 1.8} />
						<span class="text fade">{n.label}</span>
						{#if n.badge}<span class="badge" class:bad={n.bad} title="{n.badge} — {n.hint}">{n.badge}</span>{/if}
					</a>
				{/each}
			{:else}
				<a href={to('/')} class="item" class:on={section === ''} title={mini ? 'Обзор' : ''}>
					<Icon d={I.home} size={20} stroke={section === '' ? 2.1 : 1.8} />
					<span class="text fade">Обзор</span>
				</a>
			{/if}
		</nav>

	</div>
</aside>

<style>
	/* The menu lies on the window's base; the content is a sheet on top. */
	.side {
		color: var(--text);
		position: relative;
		height: 100vh;
		min-width: 0;
	}
	.rail {
		height: 100%;
		display: flex;
		flex-direction: column;
		padding: 0 12px 14px 16px;
	}
	/* words fade out when the menu folds; the icons stay where they are */
	.fade {
		transition: opacity 0.18s ease;
	}
	.mini .fade {
		opacity: 0;
		pointer-events: none;
	}

	.menu {
		position: relative;
		display: flex;
		flex-direction: column;
		gap: 4px;
		min-height: 0;
		overflow-y: auto;
		overflow-x: hidden;
		scrollbar-width: none;
		margin: 0 -12px 0 -16px;
		padding: 0 12px 0 16px;
	}
	.plate {
		position: absolute;
		top: 0;
		left: 16px;
		right: 12px;
		z-index: 0;
		border-radius: 14px;
		background: var(--plate);
		border: 1px solid var(--plate-line);
		box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.05);
		opacity: 0;
		transition:
			transform 0.32s var(--ease),
			height 0.32s var(--ease),
			opacity 0.2s;
		pointer-events: none;
	}
	.plate.shown {
		opacity: 1;
	}
	.plate.still {
		transition: opacity 0.2s;
	}
	.plate::before {
		content: '';
		position: absolute;
		left: -16px;
		top: 9px;
		bottom: 9px;
		width: 4px;
		border-radius: 0 4px 4px 0;
		background: var(--accent);
		box-shadow: 0 0 14px 1px var(--accent-glow);
	}

	.item {
		position: relative;
		z-index: 1;
		display: flex;
		align-items: center;
		gap: 14px;
		height: 46px;
		flex: none;
		padding: 0 14px;
		border: 0;
		border-radius: 14px;
		background: none;
		color: var(--muted);
		font-size: 15px;
		font-weight: 550;
		text-align: left;
		cursor: pointer;
		white-space: nowrap;
		overflow: hidden;
		transition: background 0.15s, color 0.15s;
	}
	.item:hover {
		background: var(--hover);
		color: var(--text);
	}
	.item.on {
		color: var(--text);
	}
	.menu .item.on:hover {
		background: none;
	}
	.text {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}

	.badge {
		display: inline-grid;
		place-items: center;
		min-width: 24px;
		height: 24px;
		padding: 0 7px;
		margin-left: auto;
		border-radius: 999px;
		background: linear-gradient(135deg, var(--accent), var(--accent-2));
		color: #fff;
		font-size: 12px;
		font-weight: 700;
		box-shadow: 0 4px 14px -4px var(--accent-glow);
		flex: none;
		transition: transform 0.22s var(--ease);
	}
	.badge.bad {
		background: var(--danger);
		box-shadow: none;
	}

	/* folded: icons only, in place, on 48px plates centred on them */
	.mini .item {
		width: 48px;
	}
	.mini .plate {
		right: auto;
		width: 48px;
	}
	.mini .badge {
		position: absolute;
		top: 5px;
		left: 32px;
		min-width: 16px;
		height: 16px;
		padding: 0 4px;
		font-size: 10px;
	}

	/* a phone: the menu slides in over the page */
	@media (max-width: 760px) {
		.side {
			position: fixed;
			inset: 0 auto 0 0;
			z-index: 60;
			width: min(300px, 86vw);
			background: var(--frame);
			box-shadow: 30px 0 80px rgba(0, 0, 0, 0.3);
			transform: translateX(-104%);
			transition: transform 0.3s var(--ease);
		}
		.side.drawer {
			transform: none;
		}
	}
</style>
