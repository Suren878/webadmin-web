<script>
	import Icon, { I } from '../../components/Icon.svelte';

	let { evidence } = $props();

	function external(value) {
		try {
			const url = new URL(value);
			if (url.protocol === 'https:' && !url.username && !url.password) return url;
		} catch {
			// A malformed source must not become a link.
		}
	}
	const links = $derived((evidence ?? []).map(external).filter(Boolean));
</script>

{#if links.length}
	<div class="sources">
		<span class="muted">Источники</span>
		{#each links as url}
			<a class="link" href={url.href} title={url.href} target="_blank" rel="noopener noreferrer">
				{url.host} <Icon d={I.external} size={12} />
			</a>
		{/each}
	</div>
{/if}

<style>
	.sources {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 12px;
		overflow-wrap: anywhere;
	}
	a :global(svg) {
		display: inline;
	}
</style>
