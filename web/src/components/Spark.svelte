<script>
	/** @type {{ values: number[], width?: number, height?: number }} */
	let { values, width = 120, height = 36 } = $props();
	const max = $derived(Math.max(1, ...values));
	const pts = $derived(values.map((v, i) => `${((i / Math.max(1, values.length - 1)) * width).toFixed(1)},${(height - 2 - (v / max) * (height - 4)).toFixed(1)}`).join(' '));
</script>

<svg {width} {height} viewBox="0 0 {width} {height}" aria-hidden="true">
	<polyline points="0,{height} {pts} {width},{height}" fill="var(--accent-wash)" stroke="none" />
	<polyline points={pts} fill="none" stroke="var(--accent)" stroke-width="1.6" stroke-linejoin="round" />
</svg>
