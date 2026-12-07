<script>
	// "This page is also in <your language>": shown when a version of this page exists in a
	// language the visitor reads (the one chosen on the site before, else the browser's) and the
	// page is in another one. The text comes in that language. Choosing a language anywhere in a
	// `[data-lang-switch]` menu is remembered for next time.
	import { onMount } from 'svelte';
	import { SITE } from '../site.js';
	import { trackEvent } from '../analytics.js';

	/**
	 * @type {{ current: string, texts: Record<string, { text: string, open: string }>, close: string }}
	 * `current` and the keys of `texts` are hreflang values in lower case ('ru', 'zh-hans').
	 */
	let { current, texts, close } = $props();

	const KEY = `${SITE.id}.lang`;
	const SEEN = `${SITE.id}.langbar`;
	const norm = (l) => {
		l = String(l).toLowerCase();
		if (/^zh-(tw|hk|mo|hant)/.test(l)) return 'zh-hant';
		if (/^zh/.test(l)) return 'zh-hans';
		if (/^(no|nn|nb)(-|$)/.test(l)) return 'nb';
		return l.split('-')[0];
	};
	const store = (k, v) => {
		try {
			localStorage.setItem(k, v);
		} catch {}
	};

	/** @type {{ lang: string, href: string, text: string, open: string } | null} */
	let offer = $state(null);

	function find() {
		offer = null;
		try {
			if (localStorage.getItem(SEEN)) return;
		} catch {}
		const alt = {};
		for (const l of document.querySelectorAll('link[rel=alternate][hreflang]')) {
			const c = l.getAttribute('hreflang').toLowerCase();
			if (c !== 'x-default' && !alt[c]) alt[c] = new URL(/** @type {HTMLLinkElement} */ (l).href).pathname;
		}
		const wanted = [];
		try {
			const s = localStorage.getItem(KEY);
			if (s) wanted.push(s);
		} catch {}
		for (const l of navigator.languages ?? [navigator.language]) if (l) wanted.push(norm(l));
		for (const w of wanted) {
			if (w === current) return; // the reader's first language is this page's
			if (alt[w] && texts[w]) {
				offer = { lang: w, href: alt[w] + location.search + location.hash, ...texts[w] };
				return;
			}
		}
	}

	$effect(() => {
		current; // look again after moving to another page or language
		find();
	});

	onMount(() => {
		const remember = (e) => {
			const a = /** @type {HTMLElement} */ (e.target).closest?.('[data-lang-switch] a[hreflang]');
			if (!a) return;
			store(KEY, norm(a.getAttribute('hreflang')));
			trackEvent('language', norm(a.getAttribute('hreflang')));
		};
		document.addEventListener('click', remember);
		return () => document.removeEventListener('click', remember);
	});

	function dismiss() {
		store(SEEN, '1');
		offer = null;
	}
</script>

{#if offer}
	<div class="langbar" role="region" lang={offer.lang} data-lang-switch>
		<span>{offer.text}</span>
		<a href={offer.href} hreflang={offer.lang}>{offer.open}</a>
		<button type="button" aria-label={close} lang={current} onclick={dismiss}>×</button>
	</div>
{/if}

<style>
	.langbar {
		position: fixed;
		inset-inline: 16px;
		bottom: 16px;
		z-index: 50;
		display: flex;
		align-items: center;
		gap: 12px;
		max-width: 560px;
		margin-inline: auto;
		padding: 12px 12px 12px 18px;
		border-radius: 16px;
		background: var(--langbar-bg, rgba(28, 28, 30, 0.86));
		color: var(--langbar-text, #fff);
		backdrop-filter: blur(20px);
		-webkit-backdrop-filter: blur(20px);
		box-shadow: 0 10px 40px rgba(0, 0, 0, 0.35);
		font-size: 15px;
	}
	span {
		flex: 1;
	}
	a {
		padding: 8px 14px;
		border-radius: 10px;
		background: var(--accent, #5e5ce6);
		color: #fff;
		font-weight: 600;
		text-decoration: none;
		white-space: nowrap;
	}
	button {
		width: 32px;
		height: 32px;
		border: 0;
		border-radius: 50%;
		background: transparent;
		color: inherit;
		font-size: 22px;
		line-height: 1;
		cursor: pointer;
		opacity: 0.7;
	}
	button:hover {
		opacity: 1;
	}
</style>
