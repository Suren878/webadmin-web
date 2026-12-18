<script>
	// Settings as a dialog over the page one is on (the menu and the page stay as they were), by
	// tabs: the servers, Google, the people, the AI helper, the updates (these for admins) and one's
	// own passkeys. `part` opens a tab (`/settings#google`); without it, the tab opened last.
	// Escape, the cross or a click beside it closes it.
	import { onMount } from 'svelte';
	import { fade, fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { reduced } from '../lib/motion.js';
	import { trap } from '../lib/a11y.js';
	import { saved } from '../lib/saved.js';
	import { isAdmin } from '../lib/state.svelte.js';
	import Settings, { TABS } from '../pages/Settings.svelte';
	import Icon, { I } from './Icon.svelte';

	/** @type {{ part?: string, onclose: () => void }} */
	let { part = '', onclose } = $props();

	const tabs = $derived(TABS.filter((t) => isAdmin() || !t.admin));
	const pick = (id) => tabs.find((t) => t.id === id)?.id;
	let chosen = $state('');
	// the tab asked for by the address, else the one opened last, else the first
	const tab = $derived(pick(chosen) ?? pick(part) ?? pick(saved.get('settings-tab') ?? '') ?? tabs[0]?.id ?? 'keys');
	// a new address (a notification's link while the dialog is open) opens its tab
	$effect.pre(() => {
		void part;
		chosen = '';
	});

	/** @type {HTMLElement | undefined} */
	let body = $state();
	let barWidth = $state(0);
	// the chosen tab in sight (a phone's bar scrolls)
	$effect(() => {
		void barWidth;
		document.getElementById(`settings-tab-${tab}`)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
	});
	function choose(id) {
		chosen = id;
		saved.set('settings-tab', id);
		body?.scrollTo(0, 0);
	}

	/** ← → Home End move along the tabs (the bar is one stop for Tab) */
	function arrows(e) {
		const i = tabs.findIndex((t) => t.id === tab);
		const next = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
		if (next === undefined) return;
		e.preventDefault();
		const t = tabs[(next + tabs.length) % tabs.length];
		choose(t.id);
		document.getElementById(`settings-tab-${t.id}`)?.focus();
	}

	/** @type {HTMLButtonElement | undefined} */
	let closer = $state();
	// the keyboard starts in the dialog
	onMount(() => closer?.focus({ preventScroll: true }));

	function key(e) {
		// a pop-up inside (a confirm, a passkey prompt) answers Escape itself
		if (e.key === 'Escape' && !e.defaultPrevented) onclose();
	}
</script>

<svelte:window onkeydown={key} />

<div class="veil" role="presentation" transition:fade={{ duration: reduced() ? 0 : 160 }} onclick={(e) => e.target === e.currentTarget && onclose()}>
	<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="settings-title" use:trap transition:fly={{ y: 18, duration: reduced() ? 0 : 240, easing: cubicOut }}>
		<header>
			<h2 id="settings-title">Настройки</h2>
			<button class="close" bind:this={closer} onclick={onclose} aria-label="Закрыть настройки" title="Закрыть (Esc)"><Icon d={I.x} size={18} stroke={2.2} /></button>
		</header>
		{#if tabs.length > 1}
			<div class="tabs bar" bind:clientWidth={barWidth} role="tablist" tabindex="-1" aria-label="Разделы настроек" onkeydown={arrows}>
				{#each tabs as t (t.id)}
					<button id="settings-tab-{t.id}" class:on={tab === t.id} role="tab" aria-selected={tab === t.id} aria-controls="settings-body" tabindex={tab === t.id ? 0 : -1} onclick={() => choose(t.id)}
						><Icon d={t.icon} size={15} />{t.label}</button
					>
				{/each}
			</div>
		{/if}
		<!-- a link inside (a site of a server) leads to its page: the dialog closes on the way -->
		<div
			class="body"
			id="settings-body"
			bind:this={body}
			role={tabs.length > 1 ? 'tabpanel' : 'presentation'}
			aria-labelledby={tabs.length > 1 ? `settings-tab-${tab}` : undefined}
			onclick={(e) => /** @type {HTMLElement} */ (e.target).closest('a[href^="/"]') && onclose()}
		>
			{#key tab}<Settings {tab} {choose} />{/key}
		</div>
	</div>
</div>

<style>
	.veil {
		position: fixed;
		inset: 0;
		z-index: 80;
		display: grid;
		place-items: center;
		padding: 24px;
		background: rgba(8, 6, 16, 0.5);
		backdrop-filter: blur(3px);
	}
	.dialog {
		display: flex;
		flex-direction: column;
		width: min(880px, 100%);
		/* one size whatever the tab: switching does not make it jump */
		height: min(88vh, 820px);
		border-radius: 22px;
		background: var(--bg-glow), var(--bg);
		border: 1px solid var(--sheet-line);
		box-shadow: var(--shadow);
		overflow: hidden;
	}
	header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		padding: 18px 18px 2px 24px;
		flex: none;
	}
	h2 {
		font-size: 20px;
	}
	.close {
		display: grid;
		place-items: center;
		width: 36px;
		height: 36px;
		border: 0;
		border-radius: 10px;
		background: none;
		color: var(--muted);
		cursor: pointer;
		transition:
			color 0.15s,
			background 0.15s;
	}
	.close:hover {
		color: var(--text);
		background: var(--hover);
	}
	.bar {
		position: relative;
		flex: none;
		gap: 15px;
		margin: 6px 24px 0;
		border-bottom: 1px solid var(--hairline);
	}
	.bar button {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		padding: 8px 0 10px;
		font-size: 13.5px;
	}
	.bar button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: -2px;
		border-radius: 6px;
	}
	.body {
		flex: 1;
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 16px 24px 24px;
	}
	/* a phone: the whole screen */
	@media (max-width: 760px) {
		.veil {
			padding: 0;
			place-items: stretch;
		}
		.dialog {
			width: 100%;
			height: 100%;
			border-radius: 0;
			border: 0;
		}
		.bar {
			margin: 2px 0 0;
			padding: 0 16px;
			gap: 18px;
		}
		.body {
			padding: 12px 16px 32px;
		}
	}
</style>
