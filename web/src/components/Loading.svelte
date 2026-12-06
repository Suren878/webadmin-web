<script>
	// A thin glowing bar at the top of the sheet while anything loads (after a short wait, so
	// quick answers do not flicker).
	import { app } from '../lib/state.svelte.js';
</script>

<div class="loading" class:on={app.busy > 0} aria-hidden="true"><span></span></div>

<style>
	.loading {
		position: absolute;
		top: 0;
		left: 0;
		right: 0;
		height: 2px;
		z-index: 30;
		overflow: hidden;
		opacity: 0;
		transition: opacity 0.3s;
		pointer-events: none;
	}
	.loading.on {
		opacity: 1;
		transition: opacity 0.2s 0.15s;
	}
	span {
		position: absolute;
		top: 0;
		bottom: 0;
		width: 40%;
		background: linear-gradient(90deg, transparent, var(--accent), var(--accent-2), transparent);
		box-shadow: 0 0 12px var(--accent-glow);
		animation: run 1.1s cubic-bezier(0.4, 0, 0.2, 1) infinite;
	}
	@keyframes run {
		from {
			transform: translateX(-100%);
		}
		to {
			transform: translateX(260%);
		}
	}
</style>
