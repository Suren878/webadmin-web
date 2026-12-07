<script>
	// The footer every site has: its logo and line, its own columns of links, the platform's other
	// sites (sites.js) and a last line.
	import { SITE } from '../site.js';
	import { PLATFORM_SITES } from '../sites.js';
	import { useI18n } from '../i18n.js';

	/**
	 * @type {{ logo: import('svelte').Snippet<[boolean]>, columns: { title: string, links: { href: string, label: string, rel?: string }[] }[], languages: number }}
	 * `logo(true)`: the logo again, which may reuse the header's drawing; `languages`: how many the
	 * site is in (`{count}` in `footer.note`).
	 */
	let { logo, columns, languages } = $props();
	const { t } = useI18n();
	const others = PLATFORM_SITES.filter((s) => s.id !== SITE.id);
</script>

<footer class="site-footer">
	<div class="container footer-grid">
		<div class="footer-brand">
			<span class="brand brand-foot">{@render logo(true)}</span>
			<span class="muted">{t('footer.tagline')}</span>
		</div>
		{#each columns as c (c.title)}
			<nav aria-label={c.title}>
				<strong>{c.title}</strong>
				{#each c.links as l (l.href)}<a class="link-quiet" href={l.href} rel={l.rel}>{l.label}</a>{/each}
			</nav>
		{/each}
		{#if others.length}
			<nav aria-label={t('footer.sisters')}>
				<strong>{t('footer.sisters')}</strong>
				{#each others as s (s.id)}<a class="link-quiet" href={s.url} rel="noopener">{s.name}</a>{/each}
			</nav>
		{/if}
		<div class="row muted footer-end">
			<span>© {new Date().getFullYear()} {SITE.name}</span>
			<span>{t('footer.note', { count: languages })}</span>
		</div>
	</div>
</footer>
