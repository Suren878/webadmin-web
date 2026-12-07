<script>
	/** Stroke icon from a single path string (24×24 grid). */
	let { d, size = 22, stroke = 1.8, color = 'currentColor' } = $props();
</script>

<svg aria-hidden="true" width={size} height={size} viewBox="0 0 24 24" fill="none" stroke={color} stroke-width={stroke} stroke-linecap="round" stroke-linejoin="round"><path {d} /></svg>
