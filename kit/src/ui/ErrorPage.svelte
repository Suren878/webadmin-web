<script>
	// A missing page or an error. Inside a site's language layout (its `_shell/404` page, which the
	// server answers every missing address with, in the language of the address) it speaks the
	// reader's language and has the site's header and footer; elsewhere (the root +error.svelte,
	// the build's 404.html) it is plain English.
	import { page } from '$app/state';
	import { SITE } from '../site.js';
	import { useI18n } from '../i18n.js';

	const i18n = useI18n();
	const status = $derived(page.status === 200 ? 404 : page.status);
	const missing = $derived(status === 404 || status === 410);
	const title = $derived(missing ? (i18n?.t('notFound.title') ?? 'Page not found') : String(status));
	const text = $derived(missing ? (i18n?.t('notFound.text') ?? "This page doesn't exist or has moved.") : (page.error?.message ?? ''));
</script>

<!-- inside the frame, the frame says noindex (the page's data) -->
<svelte:head><title>{title} — {SITE.name}</title>{#if !i18n}<meta name="robots" content="noindex" />{/if}</svelte:head>

<main class="container narrow error-page" id="main">
	<p class="error-code">{status}</p>
	<h1 class="h1">{title}</h1>
	{#if text}<p class="lead">{text}</p>{/if}
	<a class="btn btn-primary" href={i18n?.path('/') ?? '/'}>{i18n?.t('notFound.home') ?? SITE.name}</a>
</main>
