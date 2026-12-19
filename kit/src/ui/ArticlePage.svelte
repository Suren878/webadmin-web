<script>
	// An article: the page every article of the site is shown in, prerendered once per language with
	// tokens the server fills from SQLite (see ../shell.js), its <head> too: title, robots, the
	// picture shared links show (the article's first, else the site's), structured data. The answer
	// first, the site's tool in the text (where it says {{tool}}, else at the top), the rest of the
	// text, the questions, a call to action, related articles and the site's other tools; on wide
	// screens a sticky column keeps the call to action and the contents in view. Every site's article
	// has these parts, in this order.
	import { onMount } from 'svelte';
	import { ICONS, iconHtml } from './icons.js';
	import { val, raw, when, each, cut, esc, fillHtml, enhanceShell } from '../shell.js';
	import { useI18n } from '../i18n.js';
	import { person } from '../site.js';

	const TOOLS_SHOWN = 6;

	/**
	 * @type {{
	 *   mountTool: (target: HTMLElement, id: string) => void,
	 *   cta: { title: string, text: string, button: string, end?: string, badges?: string[] },
	 *   tools?: { title: string, items: { id: string, href: string, name: string, desc?: string, icon?: string }[] },
	 *   iconOf?: (tool: string) => string | undefined,
	 *   head?: string
	 * }}
	 * `mountTool`: puts the site's tool `id` into `target` (or removes it); `cta`: the call to action,
	 * whose button leads to the tool (`end`: its line under the article, else `title`); `tools`: the
	 * site's tools, most wanted first, of which the page shows six other than the article's own;
	 * `iconOf`: the icon of a tool, for the related articles; `head`: more for <head>.
	 */
	let { mountTool, cta, tools, iconOf = () => undefined, head = '' } = $props();
	const i18n = useI18n();
	const { t, path } = i18n;
	/** @type {HTMLElement} */
	let root;
	/** the article's own tool, known once the page is in the browser */
	let own = $state('');
	const shownTools = $derived((tools?.items ?? []).filter((x) => x.id !== own).slice(0, TOOLS_SHOWN));

	const go = `<a class="btn btn-primary" href="#tool" data-go>${esc(cta.button)}</a>`;
	// who wrote it, when the site names a person (site.config.js `author`), linked to their page
	const author = person();
	const by = author
		? `<span class="post-author">${iconHtml(ICONS.user, 15, 1.8)}${author.url ? `<a class="link-quiet" href="${esc(author.url)}" rel="author">${esc(author.name)}</a>` : esc(author.name)}</span>`
		: '';
	const checks = (cta.badges ?? []).map((b) => `<li>${iconHtml(ICONS.check, 14, 2.4)}${esc(b)}</li>`).join('');

	const post = [
		`<article class="post" data-own="${val('tool')}">`,
		`<nav class="crumbs" aria-label="Breadcrumb"><a class="link-quiet" href="${esc(path('/'))}">${esc(t('nav.home'))}</a><span aria-hidden="true">/</span><a class="link-quiet" href="${val('list')}">${esc(t('nav.articles'))}</a></nav>`,
		when('draft', '<p class="draft-badge">Draft</p>'),
		`<h1 class="h1 post-title">${val('h1')}</h1>`,
		when('lead', `<p class="lead post-lead">${val('lead')}</p>`),
		`<p class="byline post-meta">${by}<span>${iconHtml(ICONS.calendar, 15, 1.8)}${fillHtml(t('articles.updated'), 'date', `<time datetime="${val('updated')}" data-format>${val('updated')}</time>`)}</span><span>${iconHtml(ICONS.clock, 15, 1.8)}${fillHtml(t('articles.readTime'), 'n', val('minutes'))}</span></p>`,
		// the tool goes where the text says {{tool}}, else right after the lead
		cut('tool-slot', `<section class="tool-slot" id="tool" aria-label="${esc(t('articles.toolTitle'))}" data-tool="${val('tool')}"></section>`),
		`<div class="prose post-body">${raw('body')}</div>`,
		when('faq', `<section class="post-faq"><h2 class="h2" id="faq">${esc(t('faq.title'))}</h2><div class="faq">${each('faq', `<details class="glass"><summary>${val('faq.q')}${iconHtml(ICONS.chevronDown, 18, 2)}</summary><div class="faq-a">${raw('faq.a')}</div></details>`)}</div></section>`),
		`<div class="post-cta glass"><p>${esc(cta.end ?? cta.title)}</p>${go}</div>`,
		'</article>',
		`<aside class="post-side" aria-label="${esc(cta.title)}">`,
		`<div class="cta-card glass shadow"><span class="cta-icon">${iconHtml(ICONS.sparkles, 22, 1.8)}</span><h2>${esc(cta.title)}</h2><p>${esc(cta.text)}</p>${go}${checks ? `<ul>${checks}</ul>` : ''}</div>`,
		when('toc', `<nav class="toc" aria-label="${esc(t('articles.toc'))}"><h2>${esc(t('articles.toc'))}</h2><ol>${each('toc', `<li><a href="#${val('toc.id')}">${val('toc.text')}</a></li>`)}${when('faq', `<li><a href="#faq">${esc(t('faq.title'))}</a></li>`)}</ol></nav>`),
		'</aside>'
	].join('');

	const related = when(
		'related',
		`<section class="container post-related"><h2 class="h2">${esc(t('articles.related'))}</h2><div class="grid-3">${each('related', `<a class="tool-card glass" href="${val('related.href')}"><span class="tool-icon" data-icon="${val('related.tool')}"></span><span class="tool-name">${val('related.title')}</span><span class="tool-desc">${val('related.description')}</span></a>`)}</div></section>`
	);

	onMount(() => {
		root.querySelector('.faq details')?.setAttribute('open', '');
		enhanceShell(root, { lang: i18n.lang, mountTool });
		own = /** @type {HTMLElement | null} */ (root.querySelector('[data-own]'))?.dataset.own ?? '';
		for (const el of root.querySelectorAll('[data-icon]')) el.innerHTML = iconHtml(iconOf(/** @type {HTMLElement} */ (el).dataset.icon ?? '') ?? ICONS.doc);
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

<svelte:head>{@html raw('head')}{@html head}</svelte:head>

<main class="post-page" bind:this={root}>
	<div class="glow post-glow"></div>
	<div class="container post-grid">{@html post}</div>
	{@html related}
	{#if shownTools.length}
		<section class="container post-tools">
			<h2 class="h2">{tools?.title}</h2>
			<div class="grid-3">
				{#each shownTools as x (x.id)}
					<a class="tool-card glass" href={x.href}>
						<span class="tool-icon">{@html iconHtml(x.icon ?? ICONS.doc)}</span>
						<span class="tool-name">{x.name}</span>
						{#if x.desc}<span class="tool-desc">{x.desc}</span>{/if}
					</a>
				{/each}
			</div>
		</section>
	{/if}
</main>
