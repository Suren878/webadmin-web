<script>
	// The site server's visit counter on every page: its script, and a page view after every
	// navigation to another path. Nothing is loaded from elsewhere, nothing for the CSP to allow.
	// Not in development: there is no site server behind the dev server.
	import { afterNavigate } from '$app/navigation';
	import { trackPageview } from '../analytics.js';

	const on = !import.meta.env.DEV;
	afterNavigate(() => trackPageview());
</script>

<svelte:head>
	{#if on}<script defer src="/api/e.js"></script>{/if}
</svelte:head>
