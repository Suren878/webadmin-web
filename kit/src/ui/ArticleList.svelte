<script>
	// The list of the site's articles, prerendered once per language with tokens the server fills
	// (see ../shell.js): newest first, by pages.
	import { onMount } from 'svelte';
	import { val, raw, when, each, esc, fillHtml } from '../shell.js';
	import { ICONS, iconHtml } from './icons.js';
	import { SITE } from '../site.js';
	import { useI18n } from '../i18n.js';

	/** @type {{ iconOf?: (tool: string) => string | undefined }} the icon of an article's tool, for its card */
	let { iconOf = () => undefined } = $props();
	const { t } = useI18n();
	/** @type {HTMLElement} */
	let root;

	const html = [
		`<h1 class="h1">${esc(t('articles.title'))}</h1>`,
		`<p class="lead list-lead">${esc(t('articles.lead'))}</p>`,
		when('fallback', `<p class="muted list-fallback">${esc(t('articles.fallback'))}</p>`),
		`<div class="grid-3">${each(
			'items',
			`<a class="tool-card glass" href="${val('items.href')}" hreflang="${val('items.lang')}"><span class="tool-icon" data-icon="${val('items.tool')}"></span><span class="tool-name">${val('items.title')}</span><span class="tool-desc">${val('items.description')}</span><span class="byline">${fillHtml(t('articles.readTime'), 'n', val('items.minutes'))}</span></a>`
		)}</div>`,
		`<nav class="pager" aria-label="${esc(t('articles.pages'))}">`,
		when('prev', `<a class="btn btn-glass" href="${val('prev')}" rel="prev">← ${esc(t('articles.prev'))}</a>`),
		`<span class="muted">${val('page')} / ${val('pages')}</span>`,
		when('next', `<a class="btn btn-glass" href="${val('next')}" rel="next">${esc(t('articles.next'))} →</a>`),
		'</nav>'
	].join('');

	// the icons of the articles' tools: the server only knows the tool's id; an article without a
	// tool gets the page icon, so every card looks the same
	onMount(() => {
		for (const el of root.querySelectorAll('[data-icon]')) el.innerHTML = iconHtml(iconOf(/** @type {HTMLElement} */ (el).dataset.icon ?? '') ?? ICONS.doc);
	});
</script>

<svelte:head>
	<title>{t('meta.articlesTitle', { site: SITE.name })}</title>
	<meta name="description" content={t('meta.articlesDescription')} />
	{@html raw('head')}
</svelte:head>

<main class="list-page">
	<div class="glow list-glow"></div>
	<div class="container list-body" bind:this={root}>{@html html}</div>
</main>
