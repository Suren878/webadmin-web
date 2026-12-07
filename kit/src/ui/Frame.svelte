<script>
	// What wraps every page of a site, in its [[lang=locale]]/+layout.svelte: the visit counter,
	// the header, the footer, the language banner, and what the search engines read in every <head>
	// (the site's verification codes).
	import { page } from '$app/state';
	import Header from './Header.svelte';
	import Footer from './Footer.svelte';
	import LangBanner from '../components/LangBanner.svelte';
	import Analytics from '../components/Analytics.svelte';
	import { useI18n } from '../i18n.js';
	import { localePath } from '../locales.js';
	import { SITE } from '../site.js';

	/**
	 * @type {{
	 *   data: ReturnType<typeof import('../server/layout.js').layoutData>,
	 *   links: (path: (p: string) => string) => { href: string, label: string }[],
	 *   columns: (path: (p: string) => string) => { title: string, links: { href: string, label: string, rel?: string }[] }[],
	 *   logo: import('svelte').Snippet<[boolean]>, cta?: import('svelte').Snippet, skip?: string,
	 *   children: import('svelte').Snippet
	 * }}
	 * The layout sets the language first (provideI18n). `links`, `columns`: the header's links and
	 * the footer's columns; `logo(copy)`: the site's logo, `copy` in the footer, where it may reuse
	 * the header's drawing (`<use>`) instead of a second one; `skip`: the words of the "skip to" link,
	 * which leads to the page's `skip` (from its data, else #main). A page whose data has `noindex`
	 * (the 404 page) is kept out of search results.
	 */
	let { data, links, columns, logo, cta, skip = '', children } = $props();
	const { t, path } = useI18n();

	// the language menu: this page in each language when it exists there, else that language's home page
	const languages = $derived.by(() => {
		const route = page.data.route ?? '/';
		const langs = page.data.langs ?? data.live.map((l) => l.code);
		return data.live.map((l) => ({ ...l, href: localePath(l.code, langs.includes(l.code) ? route : '/') }));
	});
	const shell = $derived(!!page.data.shell);
	const verification = Object.entries({ 'google-site-verification': 'google', 'yandex-verification': 'yandex', 'msvalidate.01': 'bing', 'baidu-site-verification': 'baidu', 'naver-site-verification': 'naver' })
		.map(([name, key]) => [name, SITE.verification?.[key]])
		.filter(([, value]) => value);

	$effect(() => {
		document.documentElement.lang = data.hreflang;
		document.documentElement.dir = data.dir;
	});
</script>

<svelte:head>
	{#if page.data.noindex}<meta name="robots" content="noindex" />{:else if !shell}<meta name="robots" content="index, follow, max-image-preview:large, max-snippet:-1" />{/if}
	{#each verification as [name, value] (name)}<meta {name} content={value} />{/each}
</svelte:head>

<Analytics />
{#if skip}<a class="skip" href={page.data.skip ?? '#main'}>{skip}</a>{/if}
<Header {languages} current={data.lang} {shell} links={links(path)} {logo} {cta} />
{@render children()}
<Footer {logo} columns={columns(path)} languages={data.live.length} />
<LangBanner current={data.hreflang.toLowerCase()} texts={data.langTexts} close={t('lang.close')} />
