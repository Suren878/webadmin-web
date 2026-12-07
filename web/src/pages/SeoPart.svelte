<script>
	// Parts of SEO with a place of their own in the menu: the site in the AI assistants (with its
	// period in the address, `days`), the AI helper's edits, and the audit.
	import { route, setQuery, query } from '../lib/router.svelte.js';
	import { SEO_PERIODS } from '../lib/seo.js';
	import { sectionName } from '../lib/sections.js';
	import Ai from './seo/Ai.svelte';
	import Helper from './seo/Helper.svelte';
	import Audit from './seo/Audit.svelte';

	/** @type {{ site: any, part: 'ai' | 'helper' | 'audit' }} */
	let { site, part } = $props();

	const days = $derived(Number((void route.search, query()).get('days')) || 28);
</script>

<div class="page">
	<header class="page-head">
		<h1>{sectionName(part)}</h1>
		{#if part === 'ai'}
			<div class="seg periods" role="tablist" aria-label="Период">
				{#each SEO_PERIODS as p (p.days)}
					<button class:on={days === p.days} onclick={() => setQuery({ days: p.days === 28 ? null : p.days }, { replace: false })}><span class="long">{p.label}</span><span class="short">{p.short}</span></button>
				{/each}
			</div>
		{/if}
	</header>

	{#if part === 'ai'}
		<Ai {site} {days} />
	{:else if part === 'helper'}
		<Helper {site} />
	{:else}
		<Audit {site} />
	{/if}
</div>

<style>
	.periods {
		max-width: 100%;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.periods .short {
		display: none;
	}
	@media (max-width: 760px) {
		.page-head {
			flex-direction: column;
			align-items: stretch;
		}
		.periods {
			display: flex;
			width: 100%;
		}
		.periods button {
			flex: 1 0 auto;
			padding: 0 6px;
			font-size: 12px;
		}
		.periods .long {
			display: none;
		}
		.periods .short {
			display: inline;
		}
	}
</style>
