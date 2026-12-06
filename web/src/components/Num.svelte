<script>
	// A number that runs to its new value instead of jumping.
	import { Tween } from 'svelte/motion';
	import { cubicOut } from 'svelte/easing';
	import { reduced } from '../lib/motion.js';

	/** @type {{ value: number | null | undefined, format: (v: number) => string }} */
	let { value, format } = $props();
	const t = new Tween(0, { duration: reduced() ? 0 : 650, easing: cubicOut });
	$effect(() => {
		t.target = Number(value) || 0;
	});
</script>

{#if value == null}—{:else}{format(t.current)}{/if}
