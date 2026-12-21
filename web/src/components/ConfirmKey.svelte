<script>
	// A weighty action — the updates, the site servers, the people and their keys, Google, the AI
	// runner's key — waits for the passkey when it was not used in the last ten minutes (the
	// server asks: `auth.rs`). The prompt comes from the person's own click here: browsers show
	// it only after one. Cancelling stops the action; it is sent again once confirmed (`api.js`).
	import { onMount } from 'svelte';
	import { fade, fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { reduced } from '../lib/motion.js';
	import { trap } from '../lib/a11y.js';
	import { app } from '../lib/state.svelte.js';
	import { confirmKey, why } from '../lib/passkey.js';
	import Icon, { I } from './Icon.svelte';

	let busy = $state(false);
	let error = $state('');
	/** @type {HTMLButtonElement | undefined} */
	let button = $state();
	onMount(() => button?.focus({ preventScroll: true }));

	async function confirm() {
		busy = true;
		error = '';
		try {
			await confirmKey();
			app.confirming?.resolve();
		} catch (e) {
			error = why(e);
		} finally {
			busy = false;
		}
	}
	const cancel = () => app.confirming?.reject();
	// before the settings dialog under it hears Escape
	function key(e) {
		if (e.key !== 'Escape') return;
		e.preventDefault();
		cancel();
	}
</script>

<svelte:window onkeydowncapture={key} />

<div class="veil" role="presentation" transition:fade={{ duration: reduced() ? 0 : 140 }} onclick={(e) => e.target === e.currentTarget && cancel()}>
	<div class="dialog" role="alertdialog" aria-modal="true" aria-labelledby="confirm-title" aria-describedby="confirm-text" use:trap transition:fly={{ y: 12, duration: reduced() ? 0 : 200, easing: cubicOut }}>
		<span class="mark"><Icon d={I.key} size={22} /></span>
		<h2 id="confirm-title">Подтвердите ключом входа</h2>
		<p id="confirm-text">Это действие может передать сервер, его ключи или доступ к админке в чужие руки, поэтому его подтверждают ключом — так же, как при входе. Следующие 10 минут подтверждать снова не придётся.</p>
		{#if error}<div class="error-box" role="alert">{error}</div>{/if}
		<div class="row">
			<button class="btn primary" bind:this={button} disabled={busy} onclick={confirm}>
				{#if busy}<span class="spinner"></span>Жду ключ…{:else}<Icon d={I.key} size={15} />Подтвердить{/if}
			</button>
			<button class="btn ghost" disabled={busy} onclick={cancel}>Отмена</button>
		</div>
	</div>
</div>

<style>
	.veil {
		position: fixed;
		inset: 0;
		z-index: 90;
		display: grid;
		place-items: center;
		padding: 24px;
		background: rgba(8, 6, 16, 0.55);
		backdrop-filter: blur(3px);
	}
	.dialog {
		display: grid;
		gap: 14px;
		justify-items: start;
		width: min(460px, 100%);
		padding: 26px 26px 22px;
		border-radius: 20px;
		background: var(--bg-glow), var(--bg);
		border: 1px solid var(--sheet-line);
		box-shadow: var(--shadow);
	}
	.mark {
		display: grid;
		place-items: center;
		width: 44px;
		height: 44px;
		border-radius: 14px;
		color: var(--accent);
		background: color-mix(in srgb, var(--accent) 14%, transparent);
	}
	h2 {
		margin: 0;
		font-size: 19px;
	}
	p {
		margin: 0;
		color: var(--muted);
		line-height: 1.5;
	}
	.error-box {
		width: 100%;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
		margin-top: 4px;
	}
</style>
