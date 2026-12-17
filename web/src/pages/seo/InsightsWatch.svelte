<script>
	import { onMount, tick } from 'svelte';
	import { beforeLeave } from '../../lib/router.svelte.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let { plan, site, domains, save, loading, editable } = $props();

	const field = $derived(domains ? 'competitors' : 'keywords');
	const items = $derived(plan.automation[field] ?? []);
	const max = $derived(domains ? 20 : 50);
	const original = $derived(items.join('\n'));
	let draft = $state(null);
	let initial = $state('');
	let editor = $state();
	let active = true;
	const changed = $derived(draft !== null && draft !== initial);
	const conflict = $derived(draft !== null && original !== initial);
	const entries = $derived((draft ?? '').split('\n').map((line) => line.trim()).filter(Boolean)
		.map((s) => domains ? s.toLowerCase().replace(/^www\./, '') : s));

	const dns = /^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}$/;
	const excluded = 'localhost internal local home lan arpa test invalid localdomain onion nip.io sslip.io localtest.me lvh.me xip.io local.gd'.split(' ');
	const problem = $derived.by(() => {
		if (entries.length > max) return 'Сократите список до ' + max + ' строк.';
		if (new Set(entries.map((s) => s.toLowerCase())).size !== entries.length) return 'Удалите повторяющиеся строки.';
		if (!domains) return entries.some((s) => [...s].length > 120 || /[\u0000-\u001f\u007f-\u009f]/.test(s))
			? 'Оставьте до 120 символов в каждом запросе и удалите управляющие символы.' : '';
		let own = '';
		try {
			own = new URL(site.origin).hostname.replace(/^www\./, '');
		} catch {
			return 'Проверьте адрес сайта в настройках проекта.';
		}
		const invalid = entries.findIndex((s) => s.length > 253 || !dns.test(s) || s.startsWith('www.') ||
			[own, ...excluded].some((d) => s === d || s.endsWith('.' + d)));
		return invalid < 0 ? '' : 'Проверьте домен «' + entries[invalid] + '». Укажите внешний публичный домен без протокола и пути.';
	});

	onMount(() => {
		const release = beforeLeave(() => changed);
		return () => { active = false; release(); };
	});

	export async function add(value = '') {
		if (!editable || loading) return;
		if (draft === null) draft = initial = original;
		if (value && !entries.some((s) => s.toLowerCase() === value.toLowerCase())) {
			draft = [draft.trim(), value].filter(Boolean).join('\n');
		}
		await tick();
		if (active && editor) {
			editor.focus();
			editor.setSelectionRange(draft.length, draft.length);
		}
	}

	async function submit(event) {
		event.preventDefault();
		if (!editable || conflict || !changed || problem || loading) return;
		const automation = { ...plan.automation, [field]: entries };
		const ok = await save({ automation }, domains ? 'Список конкурентов сохранён' : 'Список запросов сохранён');
		if (active && ok) draft = null;
	}
</script>

<svelte:window onbeforeunload={(e) => changed && e.preventDefault()} />

<section class="panel">
	<div class="panel-head">
		<h2>{domains ? 'Домены для сравнения' : 'Отслеживаемые запросы'} <span class="muted">{items.length} из {max}</span></h2>
		{#if editable && draft === null}
			<button class="btn small" disabled={loading} onclick={() => add()}>
				<Icon d={items.length ? I.edit : I.plus} size={14} />{items.length ? 'Изменить список' : domains ? 'Добавить домены' : 'Добавить запросы'}
			</button>
		{/if}
	</div>
	<div class="panel-body">
		{#if editable && draft !== null}
			<form onsubmit={submit}>
				<label class="field">
					<span class="label">
						{domains ? 'По одному домену в строке, например example.org' : 'По одному запросу в строке, до 120 символов'}
						<span>{entries.length}/{max}</span>
					</span>
					<textarea class="textarea" bind:this={editor} bind:value={draft} disabled={loading} rows={Math.min(10, Math.max(4, entries.length + 1))}></textarea>
				</label>
				<div class="muted">{domains
					? 'Домены получит агент поиска конкурентов. Если оставить список пустым, агент выберет сайты самостоятельно.'
					: 'Данные Search Console появятся после следующего расчёта плана. Оставьте список пустым, чтобы видеть только популярные запросы.'}</div>
				{#if conflict}
					<div role="alert" class="error-box">Список изменился во время редактирования. Скопируйте нужные строки и нажмите «Отмена», чтобы открыть актуальную версию.</div>
				{:else if problem}
					<div class="error-box" role="alert">{problem}</div>
				{/if}
				<div class="buttons">
					<button class="btn primary" disabled={!changed || loading || !!problem || conflict}>Сохранить список</button>
					<button type="button" class="btn" disabled={loading} onclick={() => draft = null}>Отмена</button>
				</div>
			</form>
		{:else if items.length > 0}
			<div class="muted">{items.slice(0, 5).join(' · ')}{items.length > 5 ? ' · ещё ' + (items.length - 5) : ''}</div>
			{#if items.length > 5}
				<details><summary>Показать весь список</summary>{items.join(' · ')}</details>
			{/if}
		{:else}
			<div class="muted">{domains ? 'Агент подбирает конкурентов по теме проекта.' : 'Добавьте запросы, чтобы видеть их в отчёте даже при небольшом числе показов.'}
				{#if !editable}Настроить список может администратор.{/if}</div>
		{/if}
	</div>
</section>

<style>
	h2 span { font-size: 13px; font-weight: 500; margin-left: 6px; white-space: nowrap; }
	form { display: grid; gap: 10px; }
	summary { cursor: pointer; color: var(--accent-text); margin-top: 6px; }
	.buttons { display: flex; gap: 8px; flex-wrap: wrap; }
</style>
