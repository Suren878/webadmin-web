<script>
	// One's own passkeys: add one from this device, rename, remove.
	import { onMount } from 'svelte';
	import { api } from '../../lib/api.js';
	import { app, toast, isAdmin, ROLE } from '../../lib/state.svelte.js';
	import { makeKey, why } from '../../lib/passkey.js';
	import { ago, date } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let keys = $state(/** @type {any[] | null} */ (null));
	let busy = $state('');

	async function loadKeys() {
		try {
			keys = (await api('/keys')).keys;
		} catch (e) {
			toast(e.message, 'error');
		}
	}
	onMount(loadKeys);

	async function newKey() {
		busy = 'key';
		try {
			const v = await makeKey();
			toast(`Ключ добавлен: ${v.name}`);
			await loadKeys();
		} catch (e) {
			toast(why(e), 'error');
		} finally {
			busy = '';
		}
	}

	async function renameKey(k, name) {
		if (!name.trim() || name.trim() === k.name) return;
		try {
			await api(`/keys/${encodeURIComponent(k.id)}`, { method: 'POST', body: { name } });
			await loadKeys();
			if (k.current) app.auth = await api('/auth/state');
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function removeKey(k) {
		if (!confirm(`Удалить ключ «${k.name}»? Им больше нельзя будет войти.`)) return;
		try {
			await api(`/keys/${encodeURIComponent(k.id)}`, { method: 'DELETE' });
			toast('Ключ удалён');
			await loadKeys();
		} catch (e) {
			toast(e.message, 'error');
		}
	}
</script>

<section class="panel" id="keys">
	<div class="panel-head">
		<h2>Мои ключи входа</h2>
		<button class="btn small" disabled={busy === 'key'} onclick={newKey}><Icon d={I.key} size={14} />Добавить ключ</button>
	</div>
	<div class="panel-body">
		<p class="muted small">
			{app.auth?.person ?? ''} · {ROLE[app.auth?.role] ?? ''}. Ключ доступа (passkey) живёт в связке ключей устройства или менеджере паролей: добавьте ключ с каждого устройства, с которого
			входите.{#if !isAdmin()} Серверы, Google Search Console и участников настраивает админ.{/if}
		</p>
		{#each keys ?? [] as k (k.id)}
			<div class="key">
				<Icon d={I.key} size={16} />
				<div class="grow">
					<div class="strong"><input class="name" value={k.name} maxlength="60" size={Math.max(6, k.name.length + 1)} aria-label="Название ключа" title="Переименовать" onchange={(e) => renameKey(k, e.currentTarget.value)} /> {#if k.current}<span class="pill accent">этот браузер</span>{/if}</div>
					<div class="faint small">создан {date(k.created)}{k.used ? ` · последний вход ${ago(k.used)}` : ''}{k.here ? '' : ` · для ${k.site}`}</div>
				</div>
				<button class="btn ghost icon danger" title="Удалить ключ" onclick={() => removeKey(k)}><Icon d={I.trash} size={15} /></button>
			</div>
		{/each}
	</div>
</section>

<style>
	.small {
		font-size: 12.5px;
	}
	.strong {
		font-weight: 600;
	}
	.grow {
		flex: 1;
		min-width: 0;
	}
	.key {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 10px 0;
		border-top: 1px solid var(--hairline);
	}
	.name {
		max-width: 70%;
		padding: 2px 6px;
		margin-left: -6px;
		border: 1px solid transparent;
		border-radius: 6px;
		background: none;
		color: inherit;
		font: inherit;
	}
	.name:hover {
		border-color: var(--line);
	}
	.name:focus {
		outline: none;
		border-color: var(--accent);
		background: var(--field-bg);
	}
</style>
