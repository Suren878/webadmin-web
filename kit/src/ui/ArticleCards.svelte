<script>
	// The newest articles, asked from the server in the browser (they live in SQLite, not in the build).
	import { onMount } from 'svelte';
	import Icon from './Icon.svelte';
	import { ICONS } from './icons.js';
	import { latestArticles } from '../articles.js';
	import { articleType } from '../site.js';
	import { useI18n } from '../i18n.js';

	/**
	 * @type {{ title: string, tool?: string, limit?: number, all?: boolean, style?: string, iconOf?: (tool: string) => string | undefined }}
	 * `tool`: only the articles about this tool; `iconOf`: the icon of an article's tool.
	 */
	let { title, tool = '', limit = 6, all = false, style = '', iconOf = () => undefined } = $props();
	const i18n = useI18n();
	const type = articleType();

	/** @type {{ href: string, title: string, description: string, tool: string, lang?: string }[]} */
	let items = $state([]);
	onMount(async () => {
		// the server falls back to English when a language has none: then the block stays away
		if (type) items = (await latestArticles({ type: type.id, lang: i18n.lang, tool, limit })).filter((a) => !a.lang || a.lang === i18n.lang);
	});
</script>

{#if items.length}
	<section class="article-cards" {style}>
		<div class="row article-cards-head">
			<h2 class="h2">{title}</h2>
			{#if all && type?.index}<a class="link-quiet" href={i18n.path(type.index)}>{i18n.t('articles.all')} →</a>{/if}
		</div>
		<div class="grid-3">
			{#each items as g (g.href)}
				<a class="tool-card glass" href={g.href}>
					<span class="tool-icon"><Icon d={(g.tool && iconOf(g.tool)) || ICONS.doc} /></span>
					<span class="tool-name">{g.title}</span>
					<span class="tool-desc">{g.description}</span>
				</a>
			{/each}
		</div>
	</section>
{/if}
