<script>
	// One field for everything, opened from the top bar: projects, sections, a site's pages (to
	// their visits) and its articles (to the editor). Arrows and Enter pick; Escape or the cross
	// closes it, and so does leaving it empty.
	import { onMount } from 'svelte';
	import { fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { allSites } from '../lib/state.svelte.js';
	import { serverApi } from '../lib/api.js';
	import { go } from '../lib/router.svelte.js';
	import { reduced } from '../lib/motion.js';
	import Icon, { I } from './Icon.svelte';

	/** @type {{ siteKey: string, onclose: () => void }} */
	let { siteKey, onclose } = $props();

	let q = $state('');
	let focused = $state(true);
	let pick = $state(0);
	let articles = $state(/** @type {any[]} */ ([]));
	/** @type {HTMLInputElement | undefined} */
	let input = $state();
	let timer = 0;
	let ctl;

	const site = $derived(allSites().find((s) => s.key === siteKey));
	const norm = (s) => (s ?? '').toLowerCase();
	const has = (text, needle) => norm(text).includes(needle);

	const SECTIONS = $derived(
		[
			{ label: 'Обзор', href: '/', icon: I.home },
			siteKey && { label: 'Посещаемость', href: `/traffic/${siteKey}`, icon: I.chart },
			siteKey && { label: 'Статьи', href: `/articles/${siteKey}`, icon: I.doc },
			siteKey && { label: 'Новая статья', href: `/articles/${siteKey}/new`, icon: I.plus },
			siteKey && { label: 'SEO', href: `/seo/${siteKey}`, icon: I.growth },
			{ label: 'Настройки', href: '/settings', icon: I.sliders }
		].filter(Boolean)
	);

	const groups = $derived.by(() => {
		const n = norm(q.trim());
		if (!n) return [];
		const out = [];
		const projects = allSites()
			.filter((s) => has(s.name, n) || has(s.host, n))
			.map((s) => ({ label: s.name, sub: s.host, href: `/traffic/${s.key}`, icon: I.globe }));
		if (projects.length) out.push({ title: 'Проекты', items: projects.slice(0, 5) });
		const sections = SECTIONS.filter((x) => has(x.label, n)).map((x) => ({ ...x, sub: x.href === '/' || x.href === '/settings' ? '' : site?.name }));
		if (sections.length) out.push({ title: 'Разделы', items: sections });
		// pages of every project, the current one first
		const all = allSites().sort((a, b) => (a.key === siteKey ? -1 : b.key === siteKey ? 1 : 0));
		for (const s of all) {
			const pages = (s.manifest?.pages ?? [])
				.filter((p) => has(p.title, n) || has(p.route, n))
				.slice(0, s.key === siteKey ? 5 : 3)
				.map((p) => ({ label: p.title, sub: `${p.route} · посещаемость`, href: `/traffic/${s.key}?period=30d&page=${encodeURIComponent(p.route)}`, icon: I.chart }));
			if (pages.length) out.push({ title: `Страницы · ${s.name}`, items: pages });
		}
		const arts = articles.map((a) => ({ label: a.title || a.slug, sub: a.status === 'published' ? a.slug : `${a.slug} · черновик`, href: `/articles/${siteKey}/${a.id}`, icon: I.doc }));
		if (arts.length) out.push({ title: `Статьи · ${site?.name ?? ''}`, items: arts });
		return out;
	});
	const flat = $derived(groups.flatMap((g) => g.items));

	function typed() {
		pick = 0;
		clearTimeout(timer);
		const needle = q.trim();
		if (!needle || !site) {
			articles = [];
			return;
		}
		timer = setTimeout(async () => {
			ctl?.abort();
			ctl = new AbortController();
			try {
				const p = new URLSearchParams({ site: site.id, q: needle, per: '6' });
				articles = (await serverApi(site.serverId, `articles?${p}`, { signal: ctl.signal, quiet: true })).items ?? [];
			} catch {
				articles = [];
			}
		}, 180);
	}

	function choose(item) {
		if (!item) return;
		onclose();
		go(item.href);
	}

	function key(e) {
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			pick = Math.min(flat.length - 1, pick + 1);
		} else if (e.key === 'ArrowUp') {
			e.preventDefault();
			pick = Math.max(0, pick - 1);
		} else if (e.key === 'Enter') {
			e.preventDefault();
			choose(flat[pick]);
		} else if (e.key === 'Escape') {
			e.preventDefault();
			onclose();
		}
	}

	/** Leaving an empty field closes it; with words in it, only the results hide. */
	function blurred() {
		focused = false;
		setTimeout(() => {
			if (!focused && !q.trim()) onclose();
		}, 150);
	}

	/** ⌘K again while open: the cursor back in the field. */
	export function focus() {
		input?.focus();
	}

	onMount(() => {
		input?.focus();
		return () => {
			clearTimeout(timer);
			ctl?.abort();
		};
	});

	/** The field grows out of the magnifier, from right to left. */
	function reveal(node) {
		return {
			duration: reduced() ? 0 : 260,
			easing: cubicOut,
			css: (t) => `clip-path: inset(0 0 0 ${(1 - t) * 100}% round 14px); opacity: ${Math.min(1, t * 2)}`
		};
	}
</script>

<div class="search" role="search" in:reveal out:reveal>
	<Icon d={I.search} size={18} />
	<input
		bind:this={input}
		bind:value={q}
		oninput={typed}
		onkeydown={key}
		onfocus={() => (focused = true)}
		onblur={blurred}
		placeholder="Поиск: проекты, страницы, статьи"
		aria-label="Поиск по админке"
		autocomplete="off"
		spellcheck="false"
	/>
	<button class="close" onclick={onclose} onmousedown={(e) => e.preventDefault()} aria-label="Закрыть поиск" title="Закрыть (Esc)">
		<Icon d={I.x} size={16} stroke={2.2} />
	</button>
	{#if focused && q.trim()}
		<div class="results" role="listbox" transition:fly={{ y: -6, duration: reduced() ? 0 : 150, easing: cubicOut }}>
			{#each groups as g, gi (gi + g.title)}
				<div class="g-title">{g.title}</div>
				{#each g.items as item, ii (ii + item.href)}
					{@const i = flat.indexOf(item)}
					<button class="res" class:on={i === pick} role="option" aria-selected={i === pick} onmouseenter={() => (pick = i)} onmousedown={(e) => e.preventDefault()} onclick={() => choose(item)}>
						<Icon d={item.icon} size={15} />
						<span class="ellipsis">{item.label}</span>
						{#if item.sub}<span class="sub ellipsis">{item.sub}</span>{/if}
					</button>
				{/each}
			{:else}
				<div class="none">Ничего не нашлось</div>
			{/each}
		</div>
	{/if}
</div>

<style>
	.search {
		position: absolute;
		inset: 0;
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 0 6px 0 14px;
		border-radius: 14px;
		background: var(--field-bg);
		border: 1px solid var(--accent);
		box-shadow: 0 0 0 3px rgba(139, 92, 246, 0.2);
		color: var(--faint);
	}
	.search > :global(svg) {
		flex: none;
	}
	input {
		flex: 1;
		min-width: 0;
		height: 100%;
		border: 0;
		outline: none;
		background: none;
		color: var(--text);
		font-size: 15px;
	}
	input::placeholder {
		color: var(--faint);
	}
	.close {
		display: grid;
		place-items: center;
		width: 32px;
		height: 32px;
		border: 0;
		border-radius: 9px;
		background: none;
		color: var(--faint);
		cursor: pointer;
		flex: none;
		transition: color 0.15s, background 0.15s;
	}
	.close:hover {
		color: var(--text);
		background: var(--hover);
	}
	.results {
		position: absolute;
		top: calc(100% + 8px);
		left: 0;
		width: min(100%, 640px);
		max-height: 70vh;
		overflow-y: auto;
		z-index: 60;
		padding: 6px;
		border-radius: 14px;
		background: var(--pop-bg);
		border: 1px solid var(--line);
		box-shadow: var(--shadow);
	}
	.g-title {
		padding: 8px 10px 4px;
		font-size: 11.5px;
		font-weight: 600;
		color: var(--faint);
	}
	.res {
		display: flex;
		align-items: center;
		gap: 9px;
		width: 100%;
		padding: 8px 10px;
		border: 0;
		border-radius: 9px;
		background: none;
		color: var(--muted);
		text-align: left;
		cursor: pointer;
		font-size: 13.5px;
	}
	.res .ellipsis {
		color: var(--text);
		flex: 1 1 auto;
	}
	.res .sub {
		margin-left: auto;
		padding-left: 8px;
		font-size: 12px;
		color: var(--faint);
		flex: 0 1 auto;
		max-width: 48%;
	}
	.res.on {
		background: rgba(139, 92, 246, 0.2);
	}
	.none {
		padding: 14px 10px;
		color: var(--faint);
		font-size: 13px;
	}
</style>
