<script module>
	import { I } from '../components/Icon.svelte';

	/** The settings' tabs, in order; `admin`: for admins only (a manager has their keys alone). */
	export const TABS = [
		{ id: 'servers', label: 'Серверы', icon: I.server, admin: true },
		{ id: 'google', label: 'Google', icon: I.search, admin: true },
		{ id: 'people', label: 'Участники', icon: I.users, admin: true },
		{ id: 'ai', label: 'ИИ-помощник', icon: I.spark, admin: true },
		{ id: 'copies', label: 'Копии', icon: I.copy, admin: true },
		{ id: 'site-git', label: 'Сайты из Git', icon: I.globe, admin: true },
		{ id: 'updates', label: 'WebAdmin', icon: I.upload, admin: true },
		{ id: 'keys', label: 'Мои ключи', icon: I.key, admin: false }
	];
</script>

<script>
	// One tab of the settings (the dialog, SettingsDialog, has the tab bar): the site servers,
	// Google Search Console, the people, the AI helper, the databases' copies, the admin's updates
	// from git, one's own passkeys.
	import Servers from './settings/Servers.svelte';
	import Copies from './settings/Copies.svelte';
	import Updates from './settings/Updates.svelte';
	import Keys from './settings/Keys.svelte';
	import GoogleSettings from './seo/GoogleSettings.svelte';
	import People from './People.svelte';
	import AiSettings from './AiSettings.svelte';

	/** @type {{ tab: string, choose: (id: string) => void }} */
	let { tab, choose } = $props();
</script>

{#if tab === 'servers'}
	<Servers />
{:else if tab === 'google'}
	<GoogleSettings />
{:else if tab === 'people'}
	<People />
{:else if tab === 'ai'}
	<AiSettings />
{:else if tab === 'copies'}
	<Copies />
{:else if tab === 'site-git'}
	{#await import('./settings/SiteUpdates.svelte')}
		<div class="skeleton" style="height: 120px"></div>
	{:then module}
		<module.default />
	{:catch}
		<div class="note warn">Не удалось открыть список сайтов. Перезагрузите страницу.</div>
	{/await}
{:else if tab === 'updates'}
	<Updates openSites={() => choose('site-git')} />
{:else}
	<Keys />
{/if}
