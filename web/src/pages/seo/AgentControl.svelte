<script>
	import { onMount } from 'svelte';
	import { isAdmin } from '../../lib/state.svelte.js';
	import { beforeLeave } from '../../lib/router.svelte.js';
	import { dateTime } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	let { plan, site, save, loading, reload } = $props();
	const roles = [
		['keyword','Поиск новых тем','Запросы читателей и вопросы в открытых источниках',3],
		['competitor','Обзор конкурентов','Статьи, источники и нераскрытые вопросы',4],
		['architect','Структура разделов','Группы статей и возможные переходы',5],
		['overlap','Пересечения запросов','Страницы с одинаковыми запросами в одной стране',6],
		['strategist','SEO-стратегия','Динамика показов и целевых действий после правок',7],
		['index','Индексация','Проверки обнаружения и обхода страниц',0],
		['editor','Перелинковка','Контекстные ссылки между руководствами',1],
		['research','Проверка материалов','Пробелы в статьях и первоисточники',2],
		['writer','Автор и проверяющий','Только одобренные темы с наступившей датой',-1],
		['mentions','Ответы ИИ','Контрольные вопросы без подсказки бренда',-2]
	];
	const weekdays = ['Пн','Вт','Ср','Чт','Пт','Сб','Вс'];
	const events = { running:'Выполняется', error:'Ошибка', skipped:'Пропущено', ok:'Готово' };
	const berlin = new Intl.DateTimeFormat('sv-SE',{timeZone:'Europe/Berlin'});
	const formatMoney = new Intl.NumberFormat('ru-RU',{style:'currency',currency:'EUR'});
	const price = (amount) => formatMoney.format(amount);
	const current = $derived(plan.automation);
	const journal = $derived(plan.runs ?? {});
	const history = $derived(journal.history ?? []);
	const pending = $derived(new Set([...(plan.requested ?? []), ...(journal.pending ?? []), ...history.filter(h=>h.status==='running').map(h=>h.role)]));
	const name = (id) => roles.find(r=>r[0]===id)?.[1] ?? id;
	const cached = (i) => i===-2 ? plan.mentions : plan.agents?.[i];
	const last = (id,i) => history.find(h=>h.role===id) ?? cached(i);
	let today = $state(berlin.format(Date.now()));
	const done = (event) => event?.status==='ok' && !!event.at && berlin.format(event.at*1000)===today;
	const complete = (id) => done(cached(roles.find(r=>r[0]===id)?.[3])) || history.some(h=>h.role===id && done(h));
	const when = (timer) => timer.days.length === 7 ? 'Каждый день' : weekdays.filter((_,i)=>timer.days.includes(i+1)).join(' · ');
	const isPaused = (id) => !current.enabled || (plan.profile?.paused && ['keyword','competitor','writer','mentions'].includes(id));
	const canRun = (id) => !loading && !pending.has(id) && !complete(id) && !isPaused(id) && current.dailyLimit>0 &&
		(id!=='writer' || current.draftLimit>0) && (id!=='mentions'||current.questions.length);
	let editing = $state(null);
	let original = $state('');
	let filter = $state('');
	let confirmRole = $state('');
	const dirty = $derived(editing && JSON.stringify(editing)!==original);
	const changed = $derived(editing && JSON.stringify(current)!==original);
	const valid = $derived(editing && Object.values(editing.roles).every(t=>t.days.length && /^\d{2}:\d{2}$/.test(t.time)) &&
		(!editing.monthlyBudget || editing.costPerRun>0));
	const config = $derived(editing ?? current);
	const visible = $derived(filter ? history.filter(h=>h.role===filter) : history);
	onMount(() => {
		const stop = beforeLeave(()=>!!dirty);
		const timer=setInterval(()=>{
			if(document.hidden)return;
			const day=berlin.format(Date.now());
			if(!editing && !confirmRole && (pending.size || today!==day)) reload();
			today=day;
		},30000);
		return ()=>{stop();clearInterval(timer)};
	});
	function start(){
		confirmRole='';
		original=JSON.stringify(current);
		editing=JSON.parse(original);
	}
	async function persist(e){
		e.preventDefault();
		if(!dirty||!valid||changed)return;
		if(await save({automation:editing},'Расписание и лимиты сохранены')) editing=null;
	}
	function toggle(id, n){
		const days=editing.roles[id].days;
		editing.roles[id].days=days.includes(n)?days.filter(d=>d!==n):[...days,n].sort();
	}
	async function run(id){
		if(await save({run:id},'Заявка передана планировщику')) confirmRole='';
	}
</script>

<svelte:window onbeforeunload={(e)=>dirty&&e.preventDefault()} />

<div class="controls">
	<form onsubmit={persist}>
		<section class="panel">
			<div class="panel-head">
				<div class="row"><h2>Агенты и расписание</h2><span class="pill" class:ok={current.enabled} class:warn={!current.enabled}>{current.enabled?'Включено':'Остановлено'}</span></div>
				{#if isAdmin() && !editing}
					<button class="btn small" type="button" disabled={loading} onclick={start}><Icon d={I.sliders} size={15}/>Настроить</button>
				{/if}
			</div>
			<div class="stats num">
				<div><small>Запусков сегодня</small><strong>{journal.today ?? 0} / {current.dailyLimit}</strong></div>
				<div><small>Попыток автора</small><strong>{journal.draftsToday ?? 0} / {current.draftLimit}</strong></div>
				<div><small>За месяц</small><strong>{journal.month ?? 0}</strong></div>
				<div><small>Расход за месяц · оценка</small><strong>{journal.spent || current.costPerRun ? price(journal.spent ?? 0) : 'Нет ставки'}</strong>
					{#if current.monthlyBudget}<span class="muted">из {price(current.monthlyBudget)}</span>{/if}
				</div>
			</div>
			<div class="panel-body">
				{#if editing}
					<label class="row"><input type="checkbox" bind:checked={editing.enabled}/> Разрешить автоматические и ручные запуски</label>
					<div class="settings">
						<label>Запусков в день<input class="input" type="number" step="1" min="0" max="20" required bind:value={editing.dailyLimit}/></label>
						<label>Текстов в день<select class="select" bind:value={editing.draftLimit}><option value={0}>Не готовить</option><option value={1}>Один</option></select></label>
						<label>Цена запуска, €<input class="input" type="number" step="0.01" min="0" max="1000000" required bind:value={editing.costPerRun}/></label>
						<label>Лимит в месяц, €<input class="input" type="number" step="0.01" min="0" max="1000000" required bind:value={editing.monthlyBudget}/></label>
					</div>
					<p class="muted">Оценка равна числу попыток, умноженному на ставку в момент запуска. Пропуски бесплатны. Нулевой месячный лимит снимает ограничение по сумме. Нулевой дневной лимит останавливает все запуски.</p>
					{#if editing.monthlyBudget && !editing.costPerRun}<p class="error-box">Для денежного лимита нужна цена одного запуска.</p>{/if}
					{#if changed}<p class="error-box">Настройки уже изменились. Закройте форму и проверьте новую версию.</p>{/if}
				{:else}
					<p class="muted">Цена попытки · {current.costPerRun?price(current.costPerRun):'не задана'} · Лимит в месяц · {current.monthlyBudget?price(current.monthlyBudget):'не задан'}. Учёт ведётся с момента подключения планировщика. Счёт сервиса ИИ не подключён.</p>
				{/if}
				<p class="muted">Время по Берлину. Очередь проверяется каждые пять минут. Успешное задание повторно в тот же день не запускается. Остановка не прерывает уже начатый расчёт.</p>
				{#if plan.profile?.paused}<div class="pill warn">Пауза в правилах бренда</div>{/if}
			</div>
		</section>
		<section class="panel">
			<div class="panel-head"><h2>Расписание по ролям</h2><div class="muted">В очереди · {pending.size}</div></div>
			{#each roles as [id,title,description,i]}
				{@const rule = config.roles[id]}
				{@const latest = last(id,i)}
				{#if rule}
					<div class="agent" class:editing={!!editing}>
						<div class="desc">
							<div class="row"><b>{title}</b>
								{#if pending.has(id)}<span class="pill accent">В очереди</span>
								{:else if latest?.status==='error'}<span class="pill danger">Ошибка</span>{/if}
							</div>
							<span class="muted">{description}</span>
						</div>
						{#if editing}
							<div class="week">
								{#each weekdays as day,d}
									<button type="button" aria-label={title+' '+day} aria-pressed={rule.days.includes(d+1)} onclick={()=>toggle(id,d+1)}>{day}</button>
								{/each}
								{#if !rule.days.length}<span class="pill danger">Выберите день</span>{/if}
							</div>
							<div class="row">
								<input class="input time" type="time" required aria-label={'Время · '+title} bind:value={editing.roles[id].time}/>
								<label class="row"><input type="checkbox" bind:checked={editing.roles[id].enabled} aria-label={'Расписание · '+title}/>Авто</label>
							</div>
						{:else}
							<div class="desc">
								<b class="num">{rule.enabled ? rule.time : 'Вручную'}</b>
								<span class="muted">{rule.enabled ? when(rule) : 'Без расписания'}</span>
							</div>
							<div class="desc">
								<span>{latest?.at ? dateTime(latest.at*1000) : 'Пока нет запусков'}</span>
								<span class="muted">{latest?.reason || latest?.model || (latest ? events[latest.status] : '')}</span>
							</div>
							{#if isAdmin()}
								<button type="button" class="btn small" onclick={()=>confirmRole=id} disabled={!canRun(id)} aria-label={(complete(id)?'Готово сегодня · ':'Запустить · ')+title}>{complete(id)?'Готово сегодня':'Запустить'}</button>
							{/if}
						{/if}
					</div>
					{#if confirmRole===id}
						<div class="confirm row">
							<span>Поставить задание «{title}» в очередь? {current.costPerRun ? 'Оценка '+price(current.costPerRun)+'.' : 'Стоимость не задана.'}</span>
							<button type="button" class="btn primary small" disabled={!canRun(id)} onclick={()=>run(id)}>В очередь</button>
							<button type="button" class="btn small" onclick={()=>confirmRole=''}>Отмена</button>
						</div>
					{/if}
				{/if}
			{/each}
			{#if editing}
				<div class="panel-body row buttons">
					<button class="btn primary" type="submit" disabled={!dirty||!valid||changed||loading}>Сохранить настройки</button>
					<button class="btn" type="button" disabled={loading} onclick={()=>editing=null}>Отмена</button>
				</div>
			{/if}
		</section>
	</form>

	<section class="panel">
		<div class="panel-head">
			<h2>Журнал запусков</h2>
			<select class="select" aria-label="Роль в журнале" bind:value={filter}><option value="">Все роли</option>
				{#each roles as [id,title]}<option value={id}>{title}</option>{/each}
			</select>
		</div>
		{#each visible as event}
			<div class="event">
				<div class="desc"><b>{name(event.role)}</b><span class="muted">{event.source==='manual'?'Вручную':'По расписанию'} · {dateTime(event.at*1000)}</span></div>
				<div class="row"><span class="pill" class:ok={event.status==='ok'} class:danger={event.status==='error'}>{events[event.status]}</span>{event.reason||''}</div>
				<span class="num muted">{event.finishedAt ? Math.max(0,event.finishedAt-event.at)+' с' : ''}{event.cost?' · '+price(event.cost):''}</span>
			</div>
		{:else}
			<div class="panel-body muted">Для этого фильтра в журнале пока нет запусков. Здесь появятся результаты, длительность и причины пропусков.</div>
		{/each}
	</section>
</div>

<style>
	.controls,form,.desc,.settings label,.stats div {display:grid;min-width:0;gap:12px}
	.row,.week {display:flex;align-items:center;gap:8px;flex-wrap:wrap}
	.stats,.settings {display:grid;grid-template-columns:repeat(4,minmax(0,1fr));gap:10px}
	.stats {padding:8px 18px 0}
	.stats div {gap:4px;padding:13px;border-radius:12px;background:var(--card-2)}
	small,.muted {color:var(--muted);font-size:12px}
	strong {font-size:20px;letter-spacing:-.03em}
	.settings {margin-top:16px}
	.settings label {gap:6px}
	.settings input,.settings select {width:100%;min-width:0}
	.agent,.event {display:grid;align-items:center;grid-template-columns:minmax(0,1.4fr) minmax(0,.8fr) minmax(0,1fr) auto;gap:12px;padding:14px 18px;border-top:1px solid var(--hairline)}
	.agent.editing,.event {grid-template-columns:minmax(0,1fr) minmax(220px,1fr) auto}
	.desc {gap:4px}
	.week {gap:4px}
	.week button {padding:6px;border-radius:7px;background:var(--fill);font-size:12px}
	.week button[aria-pressed=true] {background:var(--accent-soft);color:var(--accent-text);font-weight:650}
	.time {max-width:118px}
	.confirm {padding:14px 18px;background:var(--accent-wash)}
	.buttons {position:sticky;bottom:0;background:var(--card);border-top:1px solid var(--hairline)}
	p {margin:6px 0;line-height:1.55}
	@media(max-width:980px){.stats,.settings {grid-template-columns:repeat(2,minmax(0,1fr))}.agent,.agent.editing,.event {grid-template-columns:1fr auto}.desc:first-child,.agent.editing .week,.event .row {grid-column:1/-1}.agent .btn {justify-self:start}}
	@media(max-width:560px){.agent,.agent.editing,.event {grid-template-columns:minmax(0,1fr)}.panel-head {flex-wrap:wrap}.panel-head select {max-width:100%}.stats {padding:8px}.stats div{padding:9px}strong{font-size:16px}}
</style>
