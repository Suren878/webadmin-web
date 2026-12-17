<script>
	import { isAdmin } from '../../lib/state.svelte.js';
	import InsightsWatch from './InsightsWatch.svelte';
	import InsightsQueries from './InsightsQueries.svelte';
	import InsightsImport from './InsightsImport.svelte';
	import InsightsCompetitors from './InsightsCompetitors.svelte';
	import InsightsMap from './InsightsMap.svelte';

	let { plan, site, section, save, loading } = $props();
	const report = $derived(plan.insights?.[section]);
	const editable = $derived(isAdmin() && plan.strategyEnabled && !!plan.automation);
	let watch = $state();
</script>

{#key site.key + '/' + section}
	<div class="insights num">
		{#if plan.automation && section !== 'map'}
			<InsightsWatch bind:this={watch} {plan} {site} {save} {loading} {editable} domains={section === 'competitors'} />
		{/if}
		{#if !report}
			<div class="panel empty">Аналитика появится после следующего расчёта плана.</div>
		{:else if section === 'queries'}
			<InsightsQueries {report} {site} period={plan.period} tracked={plan.automation?.keywords ?? []}
				edit={editable && !loading ? (q) => watch?.add(q) : null} />
			<InsightsImport {site} {report} {editable} {loading} />
		{:else if section === 'competitors'}
			<InsightsCompetitors {report} {site} tracked={plan.automation?.competitors ?? []}
				edit={editable && !loading ? (host) => watch?.add(host) : null} />
		{:else if section === 'map'}
			<InsightsMap {report} {site} />
		{/if}
	</div>
{/key}

<style>
	.insights {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 14px;
		overflow-wrap: anywhere;
		font-size: 13px;
		container-type: inline-size;
	}
</style>
