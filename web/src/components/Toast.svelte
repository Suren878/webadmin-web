<script>
	import { app } from '../lib/state.svelte.js';
	import Icon, { I } from './Icon.svelte';
	import { fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { reduced } from '../lib/motion.js';
</script>

{#if app.toast}
	<div class="toast {app.toast.kind}" role="status" aria-live="polite" transition:fly={{ y: 12, duration: reduced() ? 0 : 220, easing: cubicOut }}>
		<Icon d={app.toast.kind === 'error' ? I.alert : I.check} size={16} stroke={2.2} />
		<span>{app.toast.text}</span>
		<button class="x" onclick={() => (app.toast = null)} aria-label="Закрыть"><Icon d={I.x} size={14} /></button>
	</div>
{/if}

<style>
	.toast {
		position: fixed;
		left: 50%;
		bottom: 24px;
		transform: translateX(-50%);
		z-index: 100;
		display: flex;
		align-items: center;
		gap: 10px;
		max-width: min(560px, calc(100vw - 32px));
		padding: 10px 10px 10px 14px;
		border-radius: 12px;
		background: var(--card-2);
		border: 1px solid var(--line);
		box-shadow: var(--shadow);
		font-weight: 550;
	}
	.toast.ok :global(svg:first-child) {
		color: var(--ok);
	}
	.toast.error {
		color: var(--danger);
	}
	.x {
		border: 0;
		background: none;
		color: var(--faint);
		cursor: pointer;
		padding: 4px;
	}
	@keyframes up {
		from {
			opacity: 0;
			transform: translate(-50%, 8px);
		}
	}
</style>
