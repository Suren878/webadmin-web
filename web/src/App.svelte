<script>
	import { saved } from './lib/saved.js';
	import { onMount } from 'svelte';
	import { fade } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import Loading from './components/Loading.svelte';
	import { app, loadAuth, loadSites, loadGsc, loadUpdate, applyTheme, currentSiteKey, rememberSite, allSites, isAdmin, toast } from './lib/state.svelte.js';
	import { route, go, overlays, to } from './lib/router.svelte.js';
	import Login from './components/Login.svelte';
	import Sidebar from './components/Sidebar.svelte';
	import Toast from './components/Toast.svelte';
	import Overview from './pages/Overview.svelte';
	import Traffic from './pages/Traffic.svelte';
	import Articles from './pages/Articles.svelte';
	import Seo from './pages/Seo.svelte';
	import Retention from './pages/Retention.svelte';
	import SeoPart from './pages/SeoPart.svelte';
	import { SECTION_IDS, MOVED_TABS } from './lib/sections.js';
	import SettingsDialog from './components/SettingsDialog.svelte';
	import ConfirmKey from './components/ConfirmKey.svelte';
	import Topbar from './components/Topbar.svelte';
	import { startMarks, reduced } from './lib/motion.js';

	/** The panel folded to icons (kept in this browser). */
	let mini = $state(saved.get('panel') === 'mini');
	/** On a phone the menu is a drawer over the page. */
	let drawer = $state(false);
	const phone = () => matchMedia('(max-width: 760px)').matches;
	function toggle() {
		if (phone()) {
			drawer = !drawer;
			return;
		}
		mini = !mini;
		saved.set('panel', mini ? 'mini' : '');
	}
	// a choice in the drawer closes it
	$effect(() => {
		void route.path;
		void route.search;
		drawer = false;
	});

	onMount(async () => {
		applyTheme();
		startMarks();
		matchMedia('(prefers-color-scheme: light)').addEventListener('change', applyTheme);
		await loadAuth();
		if (app.signedIn) {
			await loadSites();
			loadGsc();
			loadUpdate();
		}
	});
	// the updaters (the admin's and the sites') look for a new version once a day: a page left
	// open hears of it within the hour, in the bell
	onMount(() => {
		const every = setInterval(() => app.signedIn && loadUpdate(), 3600_000);
		return () => clearInterval(every);
	});

	// /traffic/1/tools/… → section, server, site, rest
	const parts = $derived(route.path.split('/').filter(Boolean));
	const section = $derived(parts[0] ?? '');
	const urlSite = $derived(parts.length >= 3 && SECTION_IDS.includes(section) ? `${parts[1]}/${decodeURIComponent(parts[2])}` : '');
	const siteKey = $derived(urlSite || (app.servers ? currentSiteKey() : ''));
	const site = $derived(allSites().find((s) => s.key === siteKey) ?? null);

	$effect(() => {
		if (urlSite && site) rememberSite(urlSite);
	});
	// a section without a site: the last one looked at
	$effect(() => {
		if (app.servers && SECTION_IDS.includes(section) && parts.length < 3) {
			const k = currentSiteKey();
			if (k) go(`/${section}/${k}`, { replace: true });
			else {
				// nothing to show yet: the overview, and (for an admin) the dialog that connects a server
				go('/', { replace: true });
				if (isAdmin()) app.settings = '';
			}
		}
	});
	// SEO's tabs that have their own place in the menu now
	$effect(() => {
		const tab = new URLSearchParams(route.search).get('tab') ?? '';
		if (section === 'seo' && parts.length >= 3 && MOVED_TABS.includes(tab)) {
			const days = new URLSearchParams(route.search).get('days');
			go(`/${tab}/${parts[1]}/${parts[2]}${tab === 'ai' && days ? `?days=${days}` : ''}`, { replace: true });
		}
	});
	$effect(() => {
		document.title = (site && section ? `${site.name} · ` : '') + 'WebAdmin';
	});

	// a link that makes a passkey, opened where someone is signed in already: it is for a new device
	$effect(() => {
		if (app.signedIn && /(^|[#&])(invite|setup)=/.test(location.hash)) {
			toast(`Вы уже вошли (${app.auth?.person ?? ''}). Ссылка создаёт ключ на новом устройстве: откройте её там — или выйдите и откройте снова.`);
		}
	});

	// settings are a dialog over the page; an old address /settings opens it over the overview
	overlays.settings = (part) => (app.settings = part);
	$effect(() => {
		if (section === 'settings') {
			const part = location.hash.slice(1);
			go('/', { replace: true });
			app.settings = part;
		}
	});
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && drawer && (drawer = false)} />

{#if app.signedIn === null}
	<div class="boot"><span class="spinner"></span></div>
{:else if !app.signedIn}
	<Login />
{:else}
	<div class="shell" class:mini>
		<Sidebar {siteKey} {mini} {drawer} ontoggle={toggle} />
		{#if drawer}<button class="drawer-veil" aria-label="Закрыть меню" onclick={() => (drawer = false)} transition:fade={{ duration: 200 }}></button>{/if}
		<div class="work">
		<Topbar {siteKey} ontoggle={toggle} />
		<main class="sheet">
			<Loading />
			<div class="sheet-scroll">
			{#key route.path}
			<div class="route" in:fade={{ duration: reduced() ? 0 : 200, easing: cubicOut }}>
			{#if app.servers === null}
				<div class="boot"><span class="spinner"></span></div>
			{:else if section === ''}
				<Overview />
			{:else if urlSite && !site}
				<div class="page"><div class="empty">Такого сайта нет среди подключённых. <a class="link" href={to('/settings')}>Настройки →</a></div></div>
			{:else if site && section === 'traffic'}
				{#key site.key}<Traffic {site} />{/key}
			{:else if site && section === 'articles' && parts[3]}
				<!-- the editor (with the SEO checks and Markdown) loads when an article is opened -->
				{#await import('./pages/Article.svelte')}
					<div class="boot"><span class="spinner"></span></div>
				{:then {default: Article}}
					{#key route.path}<Article {site} id={parts[3]} />{/key}
				{:catch}
					<div class="error-box">Не удалось загрузить редактор статьи. Обновите страницу.</div>
				{/await}
			{:else if site && section === 'articles'}
				{#key site.key}<Articles {site} />{/key}
			{:else if site && section === 'seo'}
				{#key site.key}<Seo {site} />{/key}
			{:else if site && section === 'editorial'}
				{#await import('./pages/Editorial.svelte')}
					<div class="boot"><span class="spinner"></span></div>
				{:then {default: Editorial}}
					{#key site.key}<Editorial {site} view={parts[3] ?? ''} />{/key}
				{:catch}
					<div class="error-box">Не удалось загрузить SEO-студию. Обновите страницу.</div>
				{/await}
			{:else if site && section === 'retention'}
				{#key site.key}<Retention {site} />{/key}
			{:else if site && MOVED_TABS.includes(section)}
				{#key site.key}<SeoPart {site} part={section} />{/key}
			{:else if ![...SECTION_IDS, 'settings'].includes(section)}
				<div class="page"><div class="empty">Такой страницы нет. <a class="link" href={to('/')}>На обзор →</a></div></div>
			{/if}
			</div>
			{/key}
			</div>
		</main>
		</div>
	</div>
{/if}
{#if app.signedIn && app.settings !== null}<SettingsDialog part={app.settings} onclose={() => (app.settings = null)} />{/if}
{#if app.confirming}<ConfirmKey />{/if}
<Toast />

<style>
	/* the menu on the window's base, the content a sheet laid on it */
	.shell {
		display: grid;
		grid-template-columns: 284px minmax(0, 1fr);
		height: 100vh;
		overflow: hidden;
		transition: grid-template-columns 0.2s ease;
	}
	.shell.mini {
		grid-template-columns: 86px minmax(0, 1fr);
	}
	.shell :global(.side) {
		z-index: 5;
	}
	/* the list of projects of the folded menu opens over the top bar */
	.shell :global(.side:has(.switch .list)) {
		z-index: 45;
	}
	.work {
		display: flex;
		flex-direction: column;
		min-width: 0;
		height: 100vh;
	}
	.sheet {
		position: relative;
		flex: 1;
		min-height: 0;
		min-width: 0;
		margin: 0 10px 10px 0;
		border-radius: 26px;
		background: var(--bg-glow), var(--bg);
		border: 1px solid var(--sheet-line);
		box-shadow: var(--sheet-shadow);
		overflow: hidden;
	}
	.sheet-scroll {
		height: 100%;
		overflow-y: auto;
		overscroll-behavior: contain;
	}
	.boot {
		min-height: 60vh;
		display: grid;
		place-items: center;
	}
	:global(.link) {
		color: var(--accent-text);
		font-weight: 550;
	}
	:global(.link:hover) {
		text-decoration: underline;
	}
	.drawer-veil {
		position: fixed;
		inset: 0;
		z-index: 55;
		border: 0;
		background: rgba(0, 0, 0, 0.5);
		backdrop-filter: blur(2px);
	}
	@media (max-width: 760px) {
		.shell,
		.shell.mini {
			grid-template-columns: minmax(0, 1fr);
			height: auto;
			overflow: visible;
		}
		.work {
			height: auto;
		}
		/* the drawer over everything, the veil under it */
		.shell :global(.side) {
			z-index: 60;
		}
		.work :global(.top) {
			position: sticky;
			top: 0;
			background: var(--frame);
		}
		.sheet {
			margin: 0;
			min-height: calc(100vh - 56px);
			border-radius: 22px 22px 0 0;
			border-bottom: 0;
		}
		.sheet-scroll {
			height: auto;
			overflow: visible;
		}
	}
</style>
