<script>
	import { delta } from '../lib/format.js';
	/** @type {{ cur: number, prev: number, inverse?: boolean, title?: string }} */
	let { cur, prev, inverse = false, title = '' } = $props();
	const d = $derived(delta(cur, prev, inverse));
</script>

{#if d}<span class="d {d.good}" {title}>{d.text}</span>{/if}

<style>
	.d {
		font-size: 12px;
		font-weight: 650;
		font-variant-numeric: tabular-nums;
	}
	.up {
		color: var(--ok);
	}
	.down {
		color: var(--danger);
	}
	.flat {
		color: var(--faint);
	}
</style>
