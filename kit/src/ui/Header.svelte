<script>
	// The header every site has: its logo, its links, the search, the language menu and the
	// light/dark switch, and room for one call to action (`cta`). On an article page (`shell`) the server fills the
	// languages of that article.
	import Icon from './Icon.svelte';
	import Search from './Search.svelte';
	import { ICONS } from './icons.js';
	import { SITE } from '../site.js';
	import { useI18n } from '../i18n.js';
	import { each, val } from '../shell.js';

	/**
	 * @type {{
	 *   languages: { code: string, name: string, hreflang?: string, href: string }[], current: string, shell?: boolean,
	 *   links: { href: string, label: string }[], logo: import('svelte').Snippet<[boolean]>, cta?: import('svelte').Snippet
	 * }}
	 */
	let { languages, current, shell = false, links, logo, cta } = $props();
	const { t, path } = useI18n();

	let theme = $state('dark');
	/** @type {HTMLDetailsElement | undefined} */
	let menu = $state();

	$effect(() => {
		const read = () => (theme = document.documentElement.dataset.theme === 'light' ? 'light' : 'dark');
		read();
		// theme.js follows the device's theme while the page is open
		const watch = new MutationObserver(read);
		watch.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
		return () => watch.disconnect();
	});

	function toggleTheme() {
		theme = theme === 'light' ? 'dark' : 'light';
		document.documentElement.dataset.theme = theme;
		document.querySelector('meta[name="theme-color"]')?.setAttribute('content', theme === 'light' ? '#f2f2f7' : '#0b0b0c');
		// back to the device's theme: follow the device again; otherwise keep the choice
		const device = matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
		try {
			if (theme === device) localStorage.removeItem('theme');
			else localStorage.setItem('theme', theme);
		} catch {}
	}

	const currentName = $derived(languages.find((l) => l.code === current)?.name ?? current);
</script>

<header class="site-header glass">
	<div class="container bar">
		<a class="brand" href={path('/')} aria-label={SITE.name}>{@render logo(false)}</a>
		<div class="header-end">
			<nav class="nav" aria-label={t('nav.tools')}>
				{#each links as l (l.href)}<a href={l.href}>{l.label}</a>{/each}
			</nav>
			<Search lang={current} />
			{#if shell || languages.length > 1}
				<details class="lang-menu" bind:this={menu}>
					<summary class="ghost" aria-label={`${t('nav.language')}: ${currentName}`}>
						<Icon d={ICONS.globe} size={16} />
						<span class="lang-name">{currentName}</span>
					</summary>
					<nav class="lang-list glass" aria-label={t('nav.language')} data-lang-switch>
						{#if shell}
							{@html each('langs', `<a href="${val('langs.href')}" hreflang="${val('langs.hreflang')}" lang="${val('langs.hreflang')}" aria-current="${val('langs.current')}">${val('langs.name')}</a>`)}
						{:else}
							{#each languages as l (l.code)}
								<a href={l.href} hreflang={l.hreflang ?? l.code} lang={l.hreflang ?? l.code} aria-current={l.code === current} onclick={() => menu?.removeAttribute('open')}>{l.name}</a>
							{/each}
						{/if}
					</nav>
				</details>
			{/if}
			<button type="button" class="ghost" aria-label={t('nav.theme')} onclick={toggleTheme}>
				<Icon d={theme === 'light' ? ICONS.moon : ICONS.sun} size={18} />
			</button>
			{@render cta?.()}
		</div>
	</div>
</header>
