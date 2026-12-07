<script>
	// An article: the page every article of the site is shown in, prerendered once per language with
	// tokens the server fills from SQLite (see ../shell.js). The answer first, the site's tool in the
	// text (where it says {{tool}}, else at the top), the rest of the text, the questions, a call to
	// action; on wide screens a sticky column keeps the call to action and the contents in view.
	import { onMount } from 'svelte';
	import { ICONS, iconHtml } from './icons.js';
	import { val, raw, when, each, cut, esc, fillHtml, enhanceShell } from '../shell.js';
	import { useI18n } from '../i18n.js';
	import { ogImage } from '../site.js';

	/**
	 * @type {{
	 *   mountTool: (target: HTMLElement, id: string) => void,
	 *   cta: { title: string, text: string, button: string, end?: string, badges?: string[] },
	 *   head?: string, after?: import('svelte').Snippet
	 * }}
	 * `mountTool`: puts the site's tool `id` into `target` (or removes it); `cta`: the call to action,
	 * whose button leads to the tool; `head`: more for <head>; `after`: what follows the article.
	 */
	let { mountTool, cta, head = '', after } = $props();
	const i18n = useI18n();
	const { t, path } = i18n;
	/** @type {HTMLElement} */
	let root;

	// the picture shared links show
	const og = ogImage(i18n.lang);
	const ogHead = og ? `<meta property="og:image" content="${esc(og)}" /><meta property="og:image:width" content="1200" /><meta property="og:image:height" content="630" /><meta name="twitter:image" content="${esc(og)}" />` : '';

	const go = `<a class="btn btn-primary" href="#tool" data-go>${esc(cta.button)}</a>`;
	const checks = (cta.badges ?? []).map((b) => `<li>${iconHtml(ICONS.check, 14, 2.4)}${esc(b)}</li>`).join('');

	const post = [
		'<article class="post">',
		`<nav class="crumbs" aria-label="Breadcrumb"><a class="link-quiet" href="${esc(path('/'))}">${esc(t('nav.home'))}</a><span aria-hidden="true">/</span><a class="link-quiet" href="${val('list')}">${esc(t('nav.articles'))}</a></nav>`,
		when('draft', '<p class="draft-badge">Draft</p>'),
		`<h1 class="h1 post-title">${val('h1')}</h1>`,
		when('lead', `<p class="lead post-lead">${val('lead')}</p>`),
		`<p class="byline">${fillHtml(t('articles.updated'), 'date', `<time datetime="${val('updated')}" data-format>${val('updated')}</time>`)} · ${fillHtml(t('articles.readTime'), 'n', val('minutes'))}</p>`,
		// the tool goes where the text says {{tool}}, else right after the lead
		cut('tool-slot', `<section class="tool-slot" id="tool" aria-label="${esc(t('articles.toolTitle'))}" data-tool="${val('tool')}"></section>`),
		`<div class="prose post-body">${raw('body')}</div>`,
		when('faq', `<section class="post-faq"><h2 class="h2" id="faq">${esc(t('faq.title'))}</h2><div class="faq">${each('faq', `<details class="glass"><summary>${val('faq.q')}${iconHtml(ICONS.chevronDown, 18, 2)}</summary><div class="faq-a">${raw('faq.a')}</div></details>`)}</div></section>`),
		cta.end ? `<div class="post-cta glass"><p>${esc(cta.end)}</p>${go}</div>` : '',
		'</article>',
		`<aside class="post-side" aria-label="${esc(cta.title)}">`,
		`<div class="cta-card glass shadow"><span class="cta-icon">${iconHtml(ICONS.sparkles, 22, 1.8)}</span><h2>${esc(cta.title)}</h2><p>${esc(cta.text)}</p>${go}${checks ? `<ul>${checks}</ul>` : ''}</div>`,
		when('toc', `<nav class="toc" aria-label="${esc(t('articles.toc'))}"><h2>${esc(t('articles.toc'))}</h2><ol>${each('toc', `<li><a href="#${val('toc.id')}">${val('toc.text')}</a></li>`)}${when('faq', `<li><a href="#faq">${esc(t('faq.title'))}</a></li>`)}</ol></nav>`),
		'</aside>'
	].join('');

	const related = when(
		'related',
		`<section class="container post-related"><h2 class="h2">${esc(t('articles.related'))}</h2><div class="grid-3">${each('related', `<a class="tool-card glass" href="${val('related.href')}"><span class="tool-name">${val('related.title')}</span><span class="tool-desc">${val('related.description')}</span></a>`)}</div></section>`
	);

	onMount(() => {
		root.querySelector('.faq details')?.setAttribute('open', '');
		enhanceShell(root, { lang: i18n.lang, mountTool });
		// an article whose tool was taken out: the buttons lead to the site's home page
		if (!root.querySelector('#tool')) for (const a of root.querySelectorAll('[data-go]')) /** @type {HTMLAnchorElement} */ (a).href = path('/');
		return tocSpy();
	});

	// the contents column: the section being read is lit
	function tocSpy() {
		const links = [...root.querySelectorAll('.toc a[href^="#"]')];
		if (!links.length || !('IntersectionObserver' in window)) return;
		const byId = new Map(links.map((a) => [decodeURIComponent(/** @type {HTMLAnchorElement} */ (a).hash.slice(1)), a]));
		const seen = new Set();
		const io = new IntersectionObserver(
			(entries) => {
				for (const e of entries) e.isIntersecting ? seen.add(e.target.id) : seen.delete(e.target.id);
				const current = [...byId.keys()].find((id) => seen.has(id));
				if (!current) return;
				for (const a of links) a.classList.toggle('on', a === byId.get(current));
			},
			{ rootMargin: '-64px 0px -70% 0px' }
		);
		for (const id of byId.keys()) {
			const h = document.getElementById(id);
			if (h) io.observe(h);
		}
		return () => io.disconnect();
	}
</script>

<svelte:head>{@html raw('head')}{@html ogHead}{@html head}</svelte:head>

<main class="post-page" bind:this={root}>
	<div class="glow post-glow"></div>
	<div class="container post-grid">{@html post}</div>
	{@html related}
	{@render after?.()}
</main>
