<script>
	// The people in the admin (shown to admins in the settings): their roles, invitations by a
	// one-time link, a new link for a new device, removal.
	import { onMount } from 'svelte';
	import { api } from '../lib/api.js';
	import { app, loadAuth, toast, ROLE } from '../lib/state.svelte.js';
	import { BASE } from '../lib/router.svelte.js';
	import { ago, date, plural } from '../lib/format.js';
	import Icon, { I } from '../components/Icon.svelte';

	let people = $state(/** @type {any[] | null} */ (null));
	let adding = $state(false);
	let form = $state({ name: '', role: 'manager' });
	let busy = $state(false);
	/** the link just made, shown until the dialog closes: the admin sends it ({ id, url, until }) */
	let fresh = $state(/** @type {any} */ (null));

	const linkOf = (/** @type {string} */ code) => `${location.origin}${BASE}/#invite=${code}`;
	const initials = (/** @type {string} */ n) =>
		n
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((w) => w[0].toUpperCase())
			.join('') || '?';

	async function load() {
		try {
			people = (await api('/people')).people;
		} catch (e) {
			toast(e.message, 'error');
		}
	}
	onMount(load);

	async function invite(e) {
		e.preventDefault();
		busy = true;
		try {
			const v = await api('/people', { method: 'POST', body: form });
			fresh = { id: v.id, url: linkOf(v.code), until: v.until };
			form = { name: '', role: 'manager' };
			adding = false;
			await load();
		} catch (err) {
			toast(err.message, 'error');
		} finally {
			busy = false;
		}
	}

	async function relink(p) {
		if (p.keys && !confirm(`Новая ссылка для «${p.name}»? По ней добавится ключ на новом устройстве (например, вместо потерянного). Прежние ключи продолжат работать.`)) return;
		try {
			const v = await api(`/people/${p.id}/invite`, { method: 'POST', body: {} });
			fresh = { id: p.id, url: linkOf(v.code), until: v.until };
			await load();
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function cancel(p) {
		try {
			await api(`/people/${p.id}/invite`, { method: 'DELETE' });
			if (fresh?.id === p.id) fresh = null;
			toast('Ссылка больше не действует');
			await load();
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function change(p, body) {
		try {
			await api(`/people/${p.id}`, { method: 'POST', body });
			if (p.me) await loadAuth();
		} catch (e) {
			toast(e.message, 'error');
		}
		await load();
	}

	async function remove(p) {
		if (!confirm(`Убрать «${p.name}» из админки? Ключи участника перестанут её открывать, открытые входы закончатся.`)) return;
		try {
			await api(`/people/${p.id}`, { method: 'DELETE' });
			if (fresh?.id === p.id) fresh = null;
			toast('Участник убран');
			await load();
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function copy() {
		try {
			await navigator.clipboard.writeText(fresh.url);
			toast('Ссылка скопирована');
		} catch {
			toast('Не получилось скопировать: выделите ссылку и скопируйте её', 'error');
		}
	}

	/** what is known of the person: invited, their keys, the last time they came */
	function status(p) {
		const until = p.invite ? `ссылка до ${date(p.invite * 1000)}` : '';
		if (!p.keys) return until ? `приглашение отправлено · ${until}` : 'ключа нет, ссылка не действует';
		const keys = `${p.keys} ${plural(p.keys, 'ключ', 'ключа', 'ключей')}`;
		return [keys, p.used ? `последний вход ${ago(p.used)}` : 'ещё не входили', until && `новая ${until}`].filter(Boolean).join(' · ');
	}
</script>

<section class="panel" id="people">
	<div class="panel-head">
		<h2>Участники</h2>
		{#if !adding}<button class="btn small" onclick={() => ((adding = true), (fresh = null))}><Icon d={I.plus} size={14} />Пригласить</button>{/if}
	</div>
	<div class="panel-body">
		<p class="muted small">
			<b>Админ</b> может всё: серверы сайтов, Google Search Console, участники. <b>Менеджер</b> работает с сайтами: статьи и переводы, посещаемость, SEO. Имя участника попадает в историю
			правок статей.
		</p>
		{#if adding}
			<form class="form" onsubmit={invite}>
				<label class="field"><span class="label">Имя</span><input class="input" required maxlength="60" placeholder="Например, Анна" bind:value={form.name} /></label>
				<div class="field">
					<span class="label">Роль</span>
					<div class="seg" role="radiogroup" aria-label="Роль">
						{#each ['manager', 'admin'] as r (r)}
							<button type="button" role="radio" aria-checked={form.role === r} class:on={form.role === r} onclick={() => (form.role = r)}>{ROLE[r]}</button>
						{/each}
					</div>
				</div>
				<div class="row">
					<button class="btn primary" disabled={busy}>{#if busy}<span class="spinner"></span>{:else}<Icon d={I.link} size={15} />{/if}Создать ссылку</button>
					<button type="button" class="btn ghost" onclick={() => (adding = false)}>Отмена</button>
				</div>
			</form>
		{/if}
		{#each people ?? [] as p (p.id)}
			<div class="person">
				<span class="avatar">{initials(p.name)}</span>
				<div class="grow">
					<div class="strong ellipsis">{p.name} {#if p.me}<span class="pill accent">вы</span>{/if}</div>
					<div class="faint small">
						{status(p)}{#if p.invite}&nbsp;·&nbsp;<button class="inline" onclick={() => cancel(p)}>отменить ссылку</button>{/if}
					</div>
				</div>
				<select class="input role" value={p.role} onchange={(e) => change(p, { role: e.currentTarget.value })} aria-label="Роль: {p.name}">
					<option value="manager">{ROLE.manager}</option>
					<option value="admin">{ROLE.admin}</option>
				</select>
				<button class="btn ghost icon" title={p.keys ? 'Новая ссылка: ключ на новом устройстве' : 'Новая ссылка-приглашение'} aria-label="Новая ссылка: {p.name}" onclick={() => relink(p)}>
					<Icon d={I.link} size={15} />
				</button>
				{#if !p.me}
					<button class="btn ghost icon danger" title="Убрать из админки" aria-label="Убрать: {p.name}" onclick={() => remove(p)}><Icon d={I.trash} size={15} /></button>
				{/if}
			</div>
			{#if fresh?.id === p.id}
				<div class="invite">
					<p class="small">
						Отправьте эту ссылку — {p.name}: по ней создаётся ключ входа на устройстве, где её откроют (Face ID, Touch ID или телефон). Работает один раз, до {date(fresh.until * 1000)} —
						и видна только сейчас.
					</p>
					<div class="copy">
						<input class="input mono" readonly value={fresh.url} onfocus={(e) => e.currentTarget.select()} aria-label="Ссылка-приглашение" />
						<button class="btn small primary" onclick={copy}><Icon d={I.copy} size={14} />Копировать</button>
					</div>
				</div>
			{/if}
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
	p {
		margin: 0 0 4px;
	}
	.form {
		display: grid;
		gap: 12px;
		padding: 12px 0 16px;
	}
	.form .seg {
		justify-self: start;
	}
	.row {
		display: flex;
		gap: 8px;
	}
	.person {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 10px 0;
		border-top: 1px solid var(--hairline);
	}
	.form + .person,
	p + .person {
		margin-top: 8px;
	}
	.avatar {
		display: grid;
		place-items: center;
		flex: none;
		width: 34px;
		height: 34px;
		border-radius: 50%;
		background: var(--avatar-bg);
		color: var(--text);
		font-size: 12.5px;
		font-weight: 700;
	}
	.role {
		width: 128px;
		height: 32px;
		flex: none;
	}
	.inline {
		padding: 0;
		border: 0;
		background: none;
		color: var(--accent-text, var(--accent));
		font: inherit;
		cursor: pointer;
	}
	.inline:hover {
		text-decoration: underline;
	}
	.invite {
		display: grid;
		gap: 8px;
		margin: 0 0 10px 44px;
		padding: 12px 14px;
		border-radius: 12px;
		background: var(--accent-soft);
		border: 1px solid var(--line);
	}
	.copy {
		display: flex;
		gap: 8px;
	}
	.copy .input {
		flex: 1;
		min-width: 0;
		height: 32px;
		font-size: 12.5px;
	}
	@media (max-width: 600px) {
		.person {
			flex-wrap: wrap;
		}
		.person .grow {
			flex-basis: calc(100% - 44px);
		}
		.role {
			margin-left: 44px;
		}
		.invite {
			margin-left: 0;
		}
		.copy {
			flex-direction: column;
		}
	}
</style>
