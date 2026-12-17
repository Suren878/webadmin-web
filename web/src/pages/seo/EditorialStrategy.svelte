<script>
	import { num } from '../../lib/format.js';

	let { strategy, day, pageLink, hasPeriod = true } = $props();

	const groups = [
		['impact', 'После правок', 'Сравниваем равные периоды до и после правки без дня изменения. На показатели могли повлиять и другие факторы.', 'Пока нет правок с достаточными данными за 7, 14, 30 или 90 дней до и после изменения.'],
		['adjustments', 'Приоритеты', 'Сравниваем последние 28 дней с предыдущими 28 днями.', 'Пока нет данных, чтобы пересмотреть приоритеты.'],
		['clusters', 'Группы статей', 'Общие слова в заголовках помогают найти статьи, между которыми могут понадобиться ссылки.', 'Не нашлось групп статей с похожими заголовками.'],
		['overlap', 'Общие запросы', 'По этим запросам Google показывал обе страницы в одной стране за последние 28 дней. Совпадение само по себе не доказывает потерю трафика.', 'За последние 28 дней в данных Google нет пар страниц с общими запросами.']
	];
	const metrics = [['impressions', 'Показы'], ['clicks', 'Клики'], ['sessions', 'Визиты'], ['goals', 'С целью']];
	let selected = $state('');
	const group = $derived(groups.find(([key]) => key === selected) ?? groups.find(([key]) => strategy[key]?.length) ?? groups[0]);
	const rows = $derived(strategy[group[0]] ?? []);
	let limit = $derived((void group, 4));
</script>

<details class="panel">
	<summary><b>Стратегия и результаты правок</b></summary>
	<div class="panel-body num">
		<div class="line" role="group" aria-label="Раздел стратегии">
			{#each groups as [key, title]}
				<button class="btn small" aria-pressed={key === group[0]} onclick={() => selected = key}>
					{title} · {num(strategy[key]?.length ?? 0)}
				</button>
			{/each}
		</div>
		<p class="muted">{!hasPeriod && group[0] !== 'clusters' ? 'Пока нет завершённого периода Search Console.' : rows.length ? group[2] : group[3]}</p>
		{#each rows.slice(0, limit) as row}
			<div class="line item">
				{@render pageLink(row.path)}
				{#if group[0] === 'impact'}
					<span class="muted">{day(row.date)} · по {num(row.days)} дн.</span>
					{#each metrics as [key, label]}
						{#if row.before[key] != null || row.after[key] != null}
							<span>{label} {num(row.before[key])} → {num(row.after[key])}</span>
						{/if}
					{/each}
				{:else if group[0] === 'adjustments'}
					<span class="pill" class:warn={row.priority === 1}>{row.priority === 1 ? 'Высокий' : 'Средний'} приоритет</span>
					<span>{row.reason}</span>
				{:else if group[0] === 'clusters'}
					<span>«{row.topic}» · статей {num(row.size)} · недостающих ссылок {num(row.missing)}</span>
					{#if row.related}<span class="muted">Пример</span>{@render pageLink(row.related)}{/if}
				{:else}
					{@render pageLink(row.related)}
					<span>Общих запросов {num(row.shared)} · показов {num(row.impressions)} и {num(row.otherImpressions)}</span>
				{/if}
			</div>
		{/each}
		{#if rows.length > limit}
			<button class="btn small" onclick={() => limit += 4}>Показать ещё {Math.min(4, rows.length - limit)}</button>
		{/if}
	</div>
</details>

<style>
	details { margin-bottom: 12px; }
	summary { font-size: 14px; padding: 13px 16px; cursor: pointer; }
	.line { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 12px; }
	.item { padding: 9px 0; border-top: 1px solid var(--hairline); }
	[aria-pressed='true'] { background: var(--accent-soft); color: var(--accent-text); border-color: transparent; }
</style>
