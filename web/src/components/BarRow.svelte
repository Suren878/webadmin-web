<script>
	// A row of a report: a name over a bar of its share, numbers on the right. A click filters by
	// it; rows with more inside open with the arrow.
	import Chevron from './Chevron.svelte';
	import { slide } from 'svelte/transition';
	import { opening } from '../lib/motion.js';
	import { onMount } from 'svelte';
	import Icon, { I } from './Icon.svelte';

	/**
	 * @type {{
	 *   frac: number, values: (string | number)[], onclick?: () => void, title?: string,
	 *   open?: boolean, ontoggle?: (() => void) | null, href?: string, sub?: boolean,
	 *   label: import('svelte').Snippet, children?: import('svelte').Snippet
	 * }}
	 */
	let { frac, values, onclick, title = '', open = false, ontoggle = null, href = '', sub = false, label, children } = $props();

	let grown = $state(false);
	onMount(() => {
		const r = requestAnimationFrame(() => (grown = true));
		return () => cancelAnimationFrame(r);
	});
</script>

<div class="row" class:sub class:open>
	{#if ontoggle}
		<button class="tog" onclick={ontoggle} aria-expanded={open} aria-label={open ? 'Свернуть' : 'Раскрыть'}>
			<Chevron open={!!open} size={14} />
		</button>
	{:else if !sub}
		<span class="tog-space"></span>
	{/if}
	<button class="main" {title} onclick={onclick} disabled={!onclick}>
		<span class="bar" style:width="{grown ? Math.max(0, Math.min(1, frac || 0)) * 100 : 0}%"></span>
		<span class="label ellipsis">{@render label()}</span>
	</button>
	{#if href}
		<a class="ext" {href} target="_blank" rel="noopener" title="Открыть страницу"><Icon d={I.external} size={14} /></a>
	{/if}
	{#each values as v, i (i)}
		<span class="v num" class:first={i === 0}>{v}</span>
	{/each}
</div>
{#if open && children}
	<div class="kids" transition:slide={opening()}>{@render children()}</div>
{/if}

<style>
	.row {
		display: flex;
		align-items: center;
		gap: 6px;
		min-height: 34px;
	}
	.tog,
	.tog-space {
		width: 22px;
		height: 22px;
		flex: none;
	}
	.tog {
		display: grid;
		place-items: center;
		border: 0;
		border-radius: 6px;
		background: none;
		color: var(--faint);
		cursor: pointer;
	}
	.tog:hover {
		background: var(--hover);
		color: var(--text);
	}
	.main {
		position: relative;
		flex: 1;
		min-width: 0;
		height: 30px;
		display: flex;
		align-items: center;
		padding: 0 9px;
		border: 0;
		border-radius: 7px;
		background: none;
		text-align: left;
		cursor: pointer;
		overflow: hidden;
	}
	.main:disabled {
		cursor: default;
	}
	.bar {
		position: absolute;
		inset: 0 auto 0 0;
		border-radius: 7px;
		background: var(--bar);
		transition: width 0.6s cubic-bezier(0.2, 0.8, 0.2, 1), background 0.15s;
	}
	.sub .bar {
		background: var(--bar-2);
	}
	.main:not(:disabled):hover .bar {
		background: var(--accent-soft);
	}
	.label {
		position: relative;
		display: flex;
		align-items: center;
		gap: 8px;
		width: 100%;
	}
	.ext {
		display: grid;
		place-items: center;
		width: 24px;
		height: 24px;
		border-radius: 6px;
		color: var(--faint);
		opacity: 0;
	}
	.row:hover .ext,
	.ext:focus-visible {
		opacity: 1;
	}
	.ext:hover {
		background: var(--hover);
		color: var(--text);
	}
	.v {
		width: 72px;
		white-space: nowrap;
		text-align: right;
		color: var(--muted);
		font-size: 13px;
		flex: none;
	}
	.v.first {
		color: var(--text);
		font-weight: 600;
	}
	.kids {
		margin: 2px 0 8px 28px;
		padding-left: 8px;
		border-left: 1px solid var(--hairline);
	}
	@container (max-width: 360px) {
		.v:not(.first) {
			display: none;
		}
	}
</style>
