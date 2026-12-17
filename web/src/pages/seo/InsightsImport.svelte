<script>
	import { onDestroy } from 'svelte';
	import { api } from '../../lib/api.js';
	import { planPath } from '../../lib/editorial.js';
	import { country } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let { site, report, editable, loading } = $props();

	const meta = $derived(report.external);
	const matched = $derived(report.rows.filter((r) => r.volume != null || r.difficulty != null).length);
	const template = $derived.by(() => {
		const queries = report.rows.map((r) => r.query);
		const data = {
			server: site.serverId, site: site.id, source: '', market: 'GLOBAL',
			date: new Date().toISOString().slice(0, 10),
			rows: (queries.length ? queries : ['']).map((query) => ({ query, volume: null, difficulty: null }))
		};
		return 'data:application/json;charset=utf-8,' + encodeURIComponent(JSON.stringify(data, null, 2));
	});

	let preview = $state.raw(null);
	let busy = $state(false);
	let error = $state('');
	let sent = $state(false);
	let file = $state();
	let sequence = 0;
	const controller = new AbortController();
	onDestroy(() => {
		sequence++;
		controller.abort();
	});

	async function select(event) {
		const id = ++sequence;
		preview = null;
		error = '';
		sent = false;
		const selected = event.currentTarget.files?.[0];
		if (!selected || !editable || busy) return;
		if (selected.size > 128 * 1024) {
			error = 'Размер файла превышает 128 КиБ.';
			return;
		}
		try {
			const data = JSON.parse(await selected.text());
			if (sequence !== id) return;
			if (data?.site !== site.id || data?.server !== site.serverId) {
				error = 'Сайт или сервер в файле отличается от текущего проекта.';
			} else if (typeof data.source !== 'string' || !data.source.trim() || typeof data.market !== 'string'
				|| typeof data.date !== 'string' || !Array.isArray(data.rows) || !data.rows.length || data.rows.length > 200) {
				error = 'Проверьте источник, рынок, дату и число строк. Используйте шаблон для этого проекта.';
			} else {
				preview = data;
			}
		} catch {
			if (sequence === id) error = 'Не удалось прочитать файл. Выберите JSON в кодировке UTF-8.';
		}
	}

	async function submit() {
		if (!editable || !preview || loading || busy) return;
		busy = true;
		error = '';
		const signal = controller.signal;
		try {
			const result = await api(planPath(site) + '/keywords', { method: 'POST', body: preview, signal });
			if (!signal.aborted) {
				if (result?.ok !== true) throw new Error('Сервер не подтвердил импорт.');
				sent = true;
				preview = null;
				file.value = '';
			}
		} catch (e) {
			if (!signal.aborted) error = e.message;
		} finally {
			if (!signal.aborted) busy = false;
		}
	}
</script>

<section class="panel" id="query-import">
	<div class="panel-head"><h2>Спрос и сложность запроса</h2></div>
	<div class="panel-body">
		{#if meta?.error}
			<div class="error-box" role="alert">Файл показателей не прошёл проверку. Проверьте проект, формат и диапазоны значений.</div>
		{:else if meta}
			<b>{meta.source}</b> · {meta.market === 'GLOBAL' ? 'Все страны' : country(meta.market)} · {meta.date}
			<div class="muted">В отчёт вошло запросов из файла — {matched} из {meta.count}.
				{#if matched < meta.count}Добавьте недостающие запросы в список отслеживаемых.{/if}</div>
		{:else}
			<div class="muted">Данные о числе запросов в месяц и сложности продвижения появятся после импорта из внешнего источника. Search Console показывает только видимость вашего сайта.</div>
		{/if}
		{#if editable}
			<details>
				<summary>Импортировать показатели из JSON</summary>
				<p>Скачайте шаблон с запросами из отчёта. Укажите источник, дату оценки и рынок (две заглавные латинские буквы или GLOBAL).</p>
				<p>Для каждой фразы заполните хотя бы одно поле целым числом. В <code>volume</code> укажите число поисков в месяц, в <code>difficulty</code> — сложность от 0 до 100. Для неизвестного значения оставьте <code>null</code>. До 200 уникальных фраз и 128 КиБ.</p>
				<div class="actions">
					<a class="btn" href={template} download={site.id + '-keywords.json'}>Скачать шаблон</a>
					<input type="file" bind:this={file} aria-label="Файл показателей запросов" disabled={busy || loading}
						accept=".json,application/json" onchange={select} />
				</div>
				{#if preview}
					<div class="note">
						<b>{preview.source} · {preview.market} · {preview.date}</b> · строк {preview.rows.length}
						<p>Импорт заменит предыдущие внешние показатели для проекта «{site.name}».</p>
						<button class="btn primary" onclick={submit} disabled={loading || busy}>
							<Icon d={I.upload} size={15} />{busy ? 'Загрузка…' : 'Импортировать'}
						</button>
					</div>
				{/if}
				{#if sent}<div class="note" role="status">Файл принят. После следующего расчёта плана обновите отчёт.</div>{/if}
				{#if error}<div class="error-box" role="alert">{error}</div>{/if}
			</details>
		{/if}
	</div>
</section>

<style>
	details, .note, .error-box { margin-top: 10px; }
	summary { cursor: pointer; color: var(--accent-text); font-weight: 550; }
	.actions { display: flex; flex-wrap: wrap; align-items: center; gap: 12px; }
	input { max-width: 100%; }
</style>
