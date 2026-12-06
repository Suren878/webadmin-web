<script>
	// Settings as a dialog over the page one is on (the menu and the page stay as they were):
	// the servers, Google Search Console, the passkeys. Escape, the cross or a click beside it
	// closes it.
	import { onMount } from 'svelte';
	import { fade, fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { reduced } from '../lib/motion.js';
	import { trap } from '../lib/a11y.js';
	import Settings from '../pages/Settings.svelte';
	import Icon, { I } from './Icon.svelte';

	/** @type {{ part?: string, onclose: () => void }} */
	let { part = '', onclose } = $props();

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
		<!-- a link inside (a site of a server) leads to its page: the dialog closes on the way -->
		<div class="body" role="presentation" onclick={(e) => /** @type {HTMLElement} */ (e.target).closest('a[href^="/"]') && onclose()}>
			<Settings {part} />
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
		max-height: min(88vh, 960px);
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
		padding: 18px 18px 6px 24px;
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
	.body {
		min-height: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 8px 24px 24px;
	}
	/* a phone: the whole screen */
	@media (max-width: 760px) {
		.veil {
			padding: 0;
			place-items: stretch;
		}
		.dialog {
			width: 100%;
			max-height: none;
			height: 100%;
			border-radius: 0;
			border: 0;
		}
		.body {
			padding: 4px 16px 32px;
		}
	}
</style>
