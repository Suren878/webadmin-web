<script>
	import { onMount } from 'svelte';
	import { beforeLeave } from '../../lib/router.svelte.js';
	import { isAdmin } from '../../lib/state.svelte.js';

	let { profile, save, loading } = $props();

	const fields = [
		['audience', 'Аудитория', 'Кто читает статьи и с какими задачами приходит'],
		['goal', 'Цель', 'Какой результат нужен читателю и проекту'],
		['voice', 'Стиль и тон', 'Как обращаться к читателю и объяснять сложные вещи'],
		['facts', 'Проверенные факты', 'Что можно утверждать о проекте'],
		['avoid', 'Чего избегать', 'Какие формулировки и обещания исключить']
	];
	const multiline = (key) => key === 'facts' || key === 'avoid';
	const lines = (text) => text.split('\n').map((s) => s.trim()).filter(Boolean);
	const current = $derived({
		audience: profile.audience ?? '', goal: profile.goal ?? '', voice: profile.voice ?? '',
		facts: (profile.facts ?? []).join('\n'), avoid: (profile.avoid ?? []).join('\n'), paused: !!profile.paused
	});
	let draft = $state(null);
	let original = $state('');
	const invalid = (items) => items.length > 20 || items.some((v) => [...v].length > 400);
	const overLimit = $derived(!!draft && (invalid(lines(draft.facts)) || invalid(lines(draft.avoid))));
	const changed = $derived(!!draft && JSON.stringify(draft) !== original);
	const conflict = $derived(!!draft && JSON.stringify(current) !== original);

	onMount(() => beforeLeave(() => changed));

	function edit() {
		draft = { ...current };
		original = JSON.stringify(current);
	}

	async function submit(e) {
		e.preventDefault();
		const data = { ...draft };
		for (const [key] of fields) data[key] = multiline(key) ? lines(data[key]) : data[key].trim();
		if (await save({ profile: data }, 'Правила бренда сохранены')) draft = null;
	}
</script>

<svelte:window onbeforeunload={(e) => changed && e.preventDefault()} />

<details class="panel">
	<summary>
		<b>Правила бренда</b>
		{#if profile.paused}<span class="pill warn">ИИ на паузе</span>{/if}
		{#if changed}<span class="pill accent">Не сохранено</span>{/if}
	</summary>
	<div class="panel-body">
		{#if draft && isAdmin()}
			<form onsubmit={submit}>
				<div class="muted">Правила используются при подборе тем и подготовке текстов. Указывайте только публичные сведения о проекте.</div>
				{#each fields as [key, title, placeholder]}
					<label class="field">
						<span class="label">{title}</span>
						<textarea class="textarea" rows={multiline(key) ? 4 : 2} maxlength={multiline(key) ? undefined : 600}
							{placeholder} bind:value={draft[key]} disabled={loading}></textarea>
						{#if multiline(key)}
							{@const items = lines(draft[key])}
							<span class="muted" class:invalid={invalid(items)}>
								По одному пункту на строку, до 400 символов. Строк {items.length} из 20.
							</span>
						{/if}
					</label>
				{/each}
				<label class="pause">
					<input type="checkbox" bind:checked={draft.paused} disabled={loading} />
					Приостановить подбор тем, проверку ответов ИИ и подготовку текстов
				</label>
				{#if conflict}
					<div class="error-box" role="alert">Правила изменились, пока вы их редактировали. При сохранении ваши правки заменят текущие правила. Нажмите «Отмена», чтобы увидеть их.</div>
				{/if}
				<div class="buttons">
					<button class="btn primary" disabled={!changed || overLimit || loading}>Сохранить правила</button>
					<button type="button" class="btn" disabled={loading} onclick={() => draft = null}>Отмена</button>
				</div>
			</form>
		{:else}
			{#each fields as [key, title]}
				{#if current[key]}<p><b>{title}</b> · {current[key]}</p>{/if}
			{/each}
			{#if isAdmin()}
				<button class="btn" disabled={loading} onclick={edit}>Изменить правила</button>
			{:else}
				<span class="muted">Изменить правила может администратор.</span>
			{/if}
		{/if}
	</div>
</details>

<style>
	details { margin-bottom: 12px; }
	summary { padding: 13px 16px; cursor: pointer; }
	summary b { font-size: 14px; }
	summary span { margin-left: 8px; }
	p { white-space: pre-line; margin: 0 0 10px; }
	form {
		display: grid;
		gap: 12px;
		grid-template-columns: repeat(2, minmax(0, 1fr));
	}
	.field:nth-of-type(3), form > :not(.field) { grid-column: 1 / -1; }
	.pause, .buttons {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.buttons { flex-wrap: wrap; }
	.invalid { color: var(--danger); }
	@container (max-width: 600px) {
		form { grid-template-columns: minmax(0, 1fr); }
	}
</style>
