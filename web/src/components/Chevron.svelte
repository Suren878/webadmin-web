<script>
	// The arrow of a row that opens: it turns down instead of being swapped.
	import Icon, { I } from './Icon.svelte';

	/** @type {{ open?: boolean, size?: number }} */
	let { open = false, size = 14 } = $props();
</script>

<span class="chev" class:open><Icon d={I.right} {size} stroke={2.2} /></span>

<style>
	.chev {
		display: inline-grid;
		place-items: center;
		transition: transform 0.24s var(--ease-out);
	}
	.chev.open {
		transform: rotate(90deg);
	}
</style>
