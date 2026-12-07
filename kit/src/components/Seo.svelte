<script>
	import { SITE } from '../site.js';
	import { LOCALE_BY_CODE, DEFAULT_LOCALE, localePath } from '../locales.js';

	/**
	 * @type {{ title: string, description: string, lang: string, route: string, langs: string[], jsonld?: object[], image?: { src: string, width: number, height: number, alt: string } | null, locale?: string, localeAlternates?: string[] }}
	 * `route` is the language-free path ('/compress-pdf/'); `langs` are the languages this page exists in.
	 * `image`: the picture shared links show (absolute URL); `locale`, `localeAlternates`: og:locale values ('en_US').
	 */
	let { title, description, lang, route, langs, jsonld = [], image = null, locale = '', localeAlternates = [] } = $props();

	const url = (code) => `${SITE.origin}${localePath(code, route)}`;
	const ld = $derived(jsonld.map((x) => JSON.stringify(x).replace(/</g, '\\u003c')));
</script>

<svelte:head>
	<title>{title}</title>
	<meta name="description" content={description} />
	<link rel="canonical" href={url(lang)} />
	{#each langs as code (code)}
		<link rel="alternate" hreflang={LOCALE_BY_CODE[code]?.hreflang ?? code} href={url(code)} />
	{/each}
	{#if langs.includes(DEFAULT_LOCALE)}
		<link rel="alternate" hreflang="x-default" href={url(DEFAULT_LOCALE)} />
	{/if}
	<meta property="og:type" content="website" />
	<meta property="og:site_name" content={SITE.name} />
	<meta property="og:title" content={title} />
	<meta property="og:description" content={description} />
	<meta property="og:url" content={url(lang)} />
	{#if locale}
		<meta property="og:locale" content={locale} />
		{#each localeAlternates as alt (alt)}
			<meta property="og:locale:alternate" content={alt} />
		{/each}
	{/if}
	{#if image}
		<meta property="og:image" content={image.src} />
		<meta property="og:image:width" content={String(image.width)} />
		<meta property="og:image:height" content={String(image.height)} />
		<meta property="og:image:alt" content={image.alt} />
		<meta name="twitter:card" content="summary_large_image" />
		<meta name="twitter:title" content={title} />
		<meta name="twitter:description" content={description} />
		<meta name="twitter:image" content={image.src} />
	{:else}
		<meta name="twitter:card" content="summary" />
	{/if}
	{#each ld as json, i (i)}
		{@html `<script type="application/ld+json">${json}</script>`}
	{/each}
</svelte:head>
