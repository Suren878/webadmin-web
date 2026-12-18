<script>
	import { isAdmin } from '../../lib/state.svelte.js';
	import { to, beforeLeave } from '../../lib/router.svelte.js';
	import { onMount } from 'svelte';
	import { dateTime } from '../../lib/format.js';

	let { plan, site, save, loading } = $props();
	const providers = ['ChatGPT','Gemini','Perplexity','Claude'];
	const host = $derived(new URL(plan.origin).hostname.replace(/^www\./,''));
	const questions = $derived(plan.automation.questions);
	const automated = $derived(plan.mentions ?? {});
	const observations = $derived(plan.observations ?? []);
	const answers = $derived([...(automated.answers ?? []), ...observations].sort((a,b)=>b.date.localeCompare(a.date)));
	const sources = $derived([...new Set(answers.map(a=>a.provider))]);
	const counted = $derived([host,...plan.automation.competitors]);
	let filter = $state('');
	let questionFilter = $state('');
	const visible = $derived(answers.filter(a=>(!filter || filter===a.provider) && (!questionFilter || a.question===questionFilter)));
	const today = () => new Date().toISOString().slice(0,10);
	let editing = $state('');
	let baseline = $state('');
	let input = $state('');
	let provider = $state('ChatGPT');
	let date = $state(today());
	let question = $state('');
	let answer = $state('');
	let removing = $state(null);
	const rows = $derived(input.split('\n').map(s=>s.trim()).filter(Boolean));
	const valid = $derived(rows.length<=10 && rows.every(s=>s.length<=240 && !s.includes('@') && !s.includes('://')) &&
		new Set(rows.map(s=>s.toLowerCase())).size===rows.length);
	const stale = $derived(editing==='questions' && baseline!==questions.join('\n'));

	// Count an exact hostname or one of its subdomains once per response.
	function has(text, domain){
		const hosts = text.toLowerCase().match(/[a-z0-9_-]+(?:\.[a-z0-9_-]+)+/g) ?? [];
		return hosts.some(h=>h===domain||h.endsWith('.'+domain));
	}
	function edit(tab){
		editing=tab;
		baseline=questions.join('\n');
		input=baseline;
		question=questions[0] ?? '';
		answer='';
		date=today();
		removing=null;
	}
	onMount(()=>beforeLeave(()=>editing==='questions'?baseline!==input:!!editing && !!answer.trim()));
	async function submit(e){
		e.preventDefault();
		if(editing==='questions'){
			if(!valid || stale)return;
			if(await save({automation:{...plan.automation,questions:rows}},'Контрольные вопросы сохранены')) editing='';
		} else {
			const observation={provider,date,question:question.trim(),answer:answer.trim()};
			if(await save({observation},'Ответ добавлен')) { editing='';filter='';questionFilter=''; }
		}
	}
	async function remove(id){
		if(await save({observation:{remove:id}},'Ответ удалён')){ removing=null;filter='';questionFilter=''; }
	}
</script>

<section class="panel">
	<div class="panel-head">
		<h2>Контрольные вопросы · {questions.length} из 10</h2>
		{#if isAdmin() && !editing}
			<button class="btn" onclick={()=>edit('questions')}>Изменить вопросы</button>
		{/if}
	</div>
	<div class="panel-body stack">
		<div>Агент GPT-6.3 Astra с веб-поиском получает только текст вопросов. За запуск он проверяет до трёх вопросов, подборка меняется раз в неделю.</div>
		<div class="line">
			<a class="link" href={to('/editorial/'+site.key+'/agents')}>Запуск и расписание →</a>
			<span class="muted">{plan.automation.enabled && plan.automation.roles.mentions.enabled && !plan.profile.paused ? 'По расписанию' : 'Расписание выключено'}</span>
			{#if automated.at}<span class="muted">{automated.status==='error'?'Ошибка проверки':'Последняя проверка'} · {dateTime(automated.at*1000)}</span>{/if}
		</div>
		{#if editing==='questions'}
			<form class="stack" onsubmit={submit}>
				<label class="stack">По одному вопросу в строке, до 240 символов
					<textarea rows="5" class="textarea" bind:value={input}></textarea>
				</label>
				<span class="muted">Используйте публичные вопросы без адресов, личных данных и подсказок о бренде. История сохранится после смены вопросов.</span>
				{#if !valid}<span class="error-box">Проверьте длину, повторы, ссылки и количество вопросов.</span>{/if}
				{#if stale}<span class="error-box">Вопросы уже изменились. Откройте настройки заново.</span>{/if}
				<div class="line">
					<button class="btn primary" disabled={!valid || stale || loading || baseline===input}>Сохранить вопросы</button>
					<button type="button" class="btn" onclick={()=>editing=''}>Отмена</button>
				</div>
			</form>
		{:else}
			{#each questions as q}
				{@const sample = answers.filter(a=>a.question===q)}
				<div class="entry">{q}
					<div class="muted">{sample.length ? host+' в ответах · '+sample.filter(a=>has(a.answer,host)).length+' из '+sample.length : 'Пока нет ответов'}</div>
				</div>
			{:else}<span class="muted">Для запуска добавьте хотя бы один вопрос.</span>{/each}
		{/if}
	</div>
</section>
<section class="panel">
	<div class="panel-head">
		<h2>Упоминания доменов</h2>
		{#if isAdmin() && !editing}
			<button class="btn primary" disabled={observations.length>=60} onclick={()=>edit('manual')}>Добавить ответ</button>
		{/if}
	</div>
	<div class="panel-body stack">
		<div class="muted">ChatGPT, Gemini, Perplexity и Claude учитываются вручную · {observations.length} из 60. Автоматически сохраняются до 30 ответов Astra.</div>
		{#if editing==='manual'}
			<form class="stack" onsubmit={submit}>
				<div class="line">
					<select class="select" aria-label="Сервис" bind:value={provider}>{#each providers as p}<option>{p}</option>{/each}</select>
					<input type="date" class="input" aria-label="Дата ответа" max={today()} min="1970-01-01" required bind:value={date}/>
				</div>
				<label class="stack">Вопрос
					<input class="input" required list="questions" maxlength="240" bind:value={question}/>
					<datalist id="questions">{#each questions as q}<option value={q}></option>{/each}</datalist>
				</label>
				<label class="stack">Ответ со ссылками
					<textarea class="textarea" rows="5" required maxlength="3000" bind:value={answer}></textarea>
				</label>
				<div class="muted">Уберите личные данные. Текст увидят пользователи админки.</div>
				<div class="line">
					<button class="btn primary" disabled={loading||!question.trim()||!answer.trim()}>Сохранить ответ</button>
					<button type="button" class="btn" onclick={()=>editing=''}>Отмена</button>
				</div>
			</form>
		{/if}
		<div class="line">
			<select class="select" aria-label="Фильтр по сервису" bind:value={filter}>
				<option value="">Все сервисы</option>
				{#each sources as p}<option value={p}>{p} · {answers.filter(a=>a.provider===p && has(a.answer,host)).length}/{answers.filter(a=>a.provider===p).length}</option>{/each}
			</select>
			<select class="select" aria-label="Фильтр по вопросу" bind:value={questionFilter}>
				<option value="">Все вопросы</option>
				{#each [...new Set(answers.map(a=>a.question))] as q}<option>{q}</option>{/each}
			</select>
		</div>
		{#if visible.length}
			{#each counted as d}
				{@const n=visible.filter(a=>has(a.answer,d)).length}
				<div class="meter"><b>{d}</b><progress value={n} max={visible.length} aria-label={d}></progress><span class="num">{n} из {visible.length}</span></div>
			{/each}
			<div class="muted">Считаем ответы с доменом или его поддоменом, по одному разу за ответ. Названия без домена пропускаем. Результат зависит от выборки вопросов и даты. <a class="link" href={to('/editorial/'+site.key+'/competitors')}>Настроить конкурентов →</a></div>
		{/if}
		{#each visible as a, i (a.id ? `id:${a.id}` : `auto:${a.date}:${a.provider}:${a.question}:${i}`)}
			<details class="entry">
				<summary>
					<span class="muted">{a.date} · {a.provider} · {a.id?'Вручную':'Автоматически'}</span>
					<b>{a.question}</b>
					<span class="muted">{counted.filter(d=>has(a.answer,d)).join(' · ') || 'Нет отслеживаемых доменов'}</span>
				</summary>
				<p>{a.answer}</p>
				{#if isAdmin() && a.id && !editing}
					{#if removing===a.id}
						<div class="line">Удалить этот ответ?
							<button class="btn" disabled={loading} onclick={()=>remove(a.id)}>Да, удалить</button>
							<button class="btn" onclick={()=>removing=null}>Отмена</button>
						</div>
					{:else}<button class="btn" onclick={()=>removing=a.id}>Удалить ответ</button>{/if}
				{/if}
			</details>
		{:else}<div class="empty">В этой выборке пока нет ответов.</div>{/each}
	</div>
</section>

<style>
	.panel {overflow-wrap:anywhere;font-size:13px}
	.panel-head {flex-wrap:wrap;gap:8px}
	.stack {display:grid;grid-template-columns:minmax(0,1fr);gap:12px}
	.line {display:flex;align-items:center;gap:10px;flex-wrap:wrap}
	.entry {padding:12px 0 0;border-top:1px solid var(--hairline)}
	summary {cursor:pointer}
	summary b,summary span:last-child {display:block;margin-top:5px}
	p {white-space:pre-wrap;line-height:1.55}
	.select,.input {max-width:100%;min-width:0}
	.meter {display:grid;grid-template-columns:minmax(100px,1fr) 2fr auto;align-items:center;gap:12px}
	progress {width:100%;height:9px;accent-color:var(--accent)}
</style>
