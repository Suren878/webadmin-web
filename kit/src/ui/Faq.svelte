<script>
	import Icon from './Icon.svelte';
	import { ICONS } from './icons.js';

	/** @type {{ items: { q: string, a: string }[] }} the first one opens by itself */
	let { items } = $props();
</script>

<div class="faq">
	{#each items as item, i (item.q)}
		<details class="glass" open={i === 0}>
			<summary>{item.q}<Icon d={ICONS.chevronDown} size={18} stroke={2} /></summary>
			<p>{item.a}</p>
		</details>
	{/each}
</div>
