<script>
	// The site's search, in the header of every site: the button (and Ctrl/⌘+K, or /) opens a
	// dialog that asks the site server (`/_api/search`) as one types and lists the tools, pages and
	// articles it finds, in the page's language. The words found are marked in what is shown.
	import { tick, untrack } from 'svelte';
	import Icon from './Icon.svelte';
	import { ICONS } from './icons.js';
	import { SITE } from '../site.js';
	import { useI18n } from '../i18n.js';
	import { modalFocus, trapTab } from '../focus.js';
	import { trackEvent } from '../analytics.js';

	/** @type {{ lang: string }} */
	let { lang } = $props();
	const { t } = useI18n();

	/** @typedef {{ href: string, title: string, description: string, type: string, tool?: string, snippet?: string }} Result */

	let open = $state(false);
	let query = $state('');
	/** @type {Result[]} */
	let results = $state([]);
	/** what the list shows: idle (nothing typed), loading, done, error */
	let status = $state('idle');
	let active = $state(0);
	/** @type {HTMLUListElement | undefined} */
	let list = $state();
	/** @type {HTMLInputElement | undefined} */
	let field = $state();

	/** answers already received, by language and query */
	const seen = new Map();
	/** @type {AbortController | null} */
	let pending = null;
	/** @type {ReturnType<typeof setTimeout> | undefined} */
	let timer;

	function show() {
		open = true;
		document.documentElement.classList.add('search-open');
		// the last query stays, selected: typing replaces it
		tick().then(() => field?.select());
	}

	function hide() {
		open = false;
		pending?.abort();
		clearTimeout(timer);
		document.documentElement.classList.remove('search-open');
	}

	$effect(() => () => document.documentElement.classList.remove('search-open'));

	/** Puts the dialog in <body>: in the header it would stay in the header's layer and blur. */
	function portal(node) {
		document.body.append(node);
		return { destroy: () => node.remove() };
	}

	async function ask(q, key) {
		pending?.abort();
		const ctl = (pending = new AbortController());
		try {
			const res = await fetch(`/_api/search?${new URLSearchParams({ q, lang, limit: '8' })}`, { signal: ctl.signal });
			if (!res.ok) throw new Error(String(res.status));
			const got = await res.json();
			seen.set(key, got);
			if (pending !== ctl) return;
			results = got;
			status = 'done';
			active = 0;
		} catch (e) {
			if (pending !== ctl || /** @type {Error} */ (e).name === 'AbortError') return;
			results = [];
			status = 'error';
		}
	}

	// ask as one types: what was asked before at once, anything else after a short pause
	$effect(() => {
		const q = query.trim();
		if (open) untrack(() => update(q));
	});

	function update(q) {
		clearTimeout(timer);
		if (!q) {
			pending?.abort();
			results = [];
			status = 'idle';
			return;
		}
		const key = `${lang}\n${q.toLowerCase()}`;
		if (seen.has(key)) {
			pending?.abort();
			results = seen.get(key);
			status = 'done';
			active = 0;
			return;
		}
		// what was found for the words before stays until the new answer comes
		if (!results.length) status = 'loading';
		timer = setTimeout(() => ask(q, key), 140);
	}

	/** Whether a key press is typing (in a field or an editor), not a shortcut for the page. */
	const typing = (el) => el instanceof HTMLElement && (el.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName));

	function onWindowKey(e) {
		if (open) return onKey(e);
		if (e.defaultPrevented || e.isComposing) return;
		// a tool's own full-screen dialog (an editor, the scanner) keeps its keys
		if (document.querySelector('[aria-modal="true"]')) return;
		const k = e.key.toLowerCase();
		if ((k === 'k' && (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey) || (k === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !typing(e.target))) {
			e.preventDefault();
			show();
		}
	}

	function onKey(e) {
		trapTab(e);
		if (e.key === 'Escape') {
			e.preventDefault();
			hide();
		} else if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && results.length) {
			e.preventDefault();
			active = (active + (e.key === 'ArrowDown' ? 1 : results.length - 1)) % results.length;
			list?.querySelectorAll('a')[active]?.scrollIntoView({ block: 'nearest' });
		} else if (e.key === 'Enter' && e.target instanceof HTMLInputElement && results[active]) {
			e.preventDefault();
			// the link itself, so the site's router takes it like a click
			list?.querySelectorAll('a')[active]?.click();
		}
	}

	function picked(r) {
		trackEvent('search', r.href);
		hide();
	}

	/** What a result is: a tool, an article or another page of the site. */
	function kind(r) {
		if (SITE.types?.[r.type]?.section === 'articles') return t('search.article');
		return r.type === 'tools' || r.tool ? t('search.tool') : t('search.page');
	}

	const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

	/** Scripts written without spaces: their words are marked wherever they are. */
	const DENSE = /[\u0e00-\u0eff\u1000-\u109f\u1780-\u17ff\u3040-\u30ff\u3400-\u9fff\uf900-\ufaff]/u;

	/** The query's words as patterns, longest first (a longer word wins over its start); words of
	 * other scripts only where a word starts, as the server finds them. */
	const words = $derived(
		[...new Set(query.toLowerCase().split(/[\s\p{P}]+/u).filter((w) => w.length > 1 || DENSE.test(w)))]
			.sort((a, b) => b.length - a.length)
			.map((w) => (DENSE.test(w) ? '' : '(?<![\\p{L}\\p{N}\\p{M}])') + w.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
	);

	/** Text as HTML with the query's words in <mark> (accents are not looked through). */
	function marked(s) {
		if (!words.length) return esc(s);
		const re = new RegExp(`(${words.join('|')})`, 'giu');
		return String(s)
			.split(re)
			.map((part, i) => (i % 2 ? `<mark>${esc(part)}</mark>` : esc(part)))
			.join('');
	}
</script>

<svelte:window onkeydown={onWindowKey} />

<button type="button" class="ghost search-button" aria-label={t('search.open')} title={t('search.open')} aria-haspopup="dialog" onclick={show}>
	<Icon d={ICONS.search} size={18} />
</button>

{#if open}
	<div class="search-layer" use:portal>
		<button type="button" class="search-backdrop" tabindex="-1" aria-label={t('search.close')} onclick={hide}></button>
		<div class="search-dialog glass" role="dialog" aria-modal="true" aria-label={t('search.label')} use:modalFocus={'input'}>
			<div class="search-field">
				<Icon d={ICONS.search} size={18} />
				<input
					type="search"
					bind:this={field}
					bind:value={query}
					placeholder={t('search.placeholder')}
					aria-label={t('search.label')}
					aria-controls="search-results"
					autocomplete="off"
					autocapitalize="off"
					spellcheck="false"
					enterkeyhint="go"
					maxlength="200"
				/>
				<button type="button" class="ghost search-close" aria-label={t('search.close')} onclick={hide}><Icon d={ICONS.close} size={18} /></button>
			</div>
			{#if results.length}
				<!-- ↑ and ↓ move the highlighted result, Enter opens it; marked() escapes the texts -->
				<ul class="search-results" id="search-results" aria-label={t('search.label')} bind:this={list}>
					{#each results as r, i (r.href)}
						<li>
							<a href={r.href} class:active={i === active} onclick={() => picked(r)} onpointermove={() => (active = i)}>
								<span class="search-kind">{kind(r)}</span>
								<span class="search-title">{@html marked(r.title)}</span>
								<span class="search-text">{@html marked(r.snippet || r.description)}</span>
							</a>
						</li>
					{/each}
				</ul>
			{:else if status === 'done'}
				<p class="search-note" role="status">{t('search.empty', { query: query.trim() })}</p>
			{:else if status === 'error'}
				<p class="search-note" role="status">{t('search.error')}</p>
			{:else if status === 'idle'}
				<p class="search-note">{t('search.hint')}</p>
			{/if}
		</div>
	</div>
{/if}
