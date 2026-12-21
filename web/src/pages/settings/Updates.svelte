<script>
	// The admin's own updates from git (for admins): the repository's address and how it is
	// followed (its releases, tags v1.2.3, or every commit of a branch), what is new in it, the
	// button that updates, and how the last update went. The folder's own repository is followed
	// by its releases until someone gives another or turns the checks off. The work is the updater's
	// (deploy/updater.sh, next to the admin on its server): the admin only passes it requests.
	import { onMount, onDestroy } from 'svelte';
	import { api } from '../../lib/api.js';
	import { app, loadUpdate, toast, updateChecked } from '../../lib/state.svelte.js';
	import { ago, plural } from '../../lib/format.js';
	import Icon, { I } from '../../components/Icon.svelte';

	/** @type {{ openSites: () => void }} */
	let { openSites } = $props();
	let form = $state({ url: '', branch: '', track: 'releases' });
	let editing = $state(false);
	let busy = $state('');
	/** the admin did not answer while the updater restarts it */
	let away = $state(false);

	const u = $derived(app.update);
	const repo = $derived(u?.repo ?? null);
	const st = $derived(u?.state ?? null);
	const managed = $derived(u?.updater?.managedRepo ?? null);
	/** the repository fixed on the server (UPDATER_REPO): the page may change how it is followed, not which one */
	const pinned = $derived(u?.updater?.pinnedRepo ?? '');
	const needsSource = $derived(!!managed && (repo?.url !== managed.url || repo?.branch !== managed.branch));
	/** the last check is of the repository given now (it changes when the address does) */
	const fresh = $derived(updateChecked(u));
	const releases = $derived(u?.track === 'releases');
	/** the updater's reasons, in words */
	const why = (e) => (/^the repository has no releases/.test(e) ? 'В репозитории пока нет релизов — тегов вида v1.2.3. Выпустите первый (см. README, «Releases») или следите за веткой.' : e);
	const job = $derived(st?.job ?? null);
	const running = $derived(job?.phase === 'running');
	const checking = $derived(u?.pending?.action === 'check' || !!st?.checking);
	const waiting = $derived(!!u?.pending && u.pending.action !== 'check');
	const alive = $derived(!!u?.updater?.alive);
	/** the version the admin was built from; the folder's, when the admin does not know */
	const current = $derived(u?.running || st?.head?.commit || '');
	/** the folder on the server is at another version than the one running (moved, not rebuilt) */
	const moved = $derived(!!u?.running && !!st?.head?.commit && st.head.commit !== u.running && !running && !waiting);

	const short = (c) => (c ? String(c).slice(0, 7) : '');
	const when = (s) => (s ? ago(s * 1000) : '');

	onMount(loadUpdate);

	// while something is going on, look again every few seconds
	let timer = 0;
	const busyNow = () => checking || waiting || running;
	$effect(() => {
		clearTimeout(timer);
		if (busyNow()) timer = setTimeout(poll, 2500);
	});
	async function poll() {
		try {
			app.update = await api('/update', { quiet: true });
			away = false;
			if (busyNow()) timer = setTimeout(poll, 2500);
		} catch (e) {
			// the admin restarts with the new version: it does not answer for a while
			if (e.status === 0 || e.status >= 500) away = true;
			if (e.status !== 401) timer = setTimeout(poll, 3000);
		}
	}
	onDestroy(() => clearTimeout(timer));

	function edit() {
		form = { url: pinned || repo?.url || '', branch: repo?.branch ?? '', track: u?.track ?? 'releases' };
		editing = true;
	}

	async function save(source) {
		busy = 'save';
		try {
			app.update = await api('/update/repo', { method: 'POST', body: { url: source.url, branch: source.track === 'releases' ? '' : source.branch, track: source.track } });
			editing = false;
		} catch (err) {
			toast(err.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function forget() {
		if (!confirm(managed ? 'Отключить проверку обновлений WebAdmin? Её можно включить снова.' : 'Забыть ссылку на репозиторий? Сама админка останется как есть.')) return;
		try {
			app.update = await api('/update/repo', { method: 'DELETE' });
		} catch (e) {
			toast(e.message, 'error');
		}
	}

	async function act(what, body) {
		busy = what;
		try {
			app.update = await api(`/update/${what}`, { method: 'POST', body });
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			busy = '';
		}
	}

	function update() {
		const to = st.latest;
		const what = st.release ? st.release.tag : `${short(to.commit)} «${to.subject}»`;
		if (!confirm(`Обновить админку до ${what}?\n\nОна пересоберётся и перезапустится — это несколько минут. После перезапуска нужно будет войти снова.`)) return;
		act('apply', { commit: to.commit });
	}

	function rollback() {
		if (!confirm(`Вернуть прежнюю версию админки (${short(st.previous)})? Она пересоберётся и перезапустится.`)) return;
		act('rollback');
	}

	/** Why a job failed, in words; `detail` is what the updater saw. */
	const FAILED = {
		pinned: 'Обновления этой админки берутся только из репозитория, закреплённого на сервере (UPDATER_REPO в .env), а эта версия не из него.',
		dirty: 'В папке админки на сервере есть свои изменения — обновлять поверх них обновлятель не стал. Уберите их там (git status покажет какие) и попробуйте снова.',
		fetch: 'Не удалось скачать репозиторий.',
		missing: 'В репозитории нет этой версии. Проверьте обновления ещё раз.',
		checkout: 'Не удалось переключить папку админки на новую версию.',
		build: 'Сборка не удалась — работает та версия, что была.',
		health: 'Админка из этой версии не запустилась — обновлятель вернул ту, что работала.',
		'health-back': 'Админка из этой версии не запустилась, и прежняя после возврата тоже не отвечает — админка может не работать. Смотрите журнал обновлятеля на сервере (docker compose logs updater).',
		'no-previous': 'Нет прежней версии, к которой можно вернуться.',
		interrupted: 'Обновление прервалось: обновлятель перезапустили посреди работы. Проверьте версию и запустите снова.'
	};
	const ACTION = { update: 'Обновление', rollback: 'Возврат прежней версии' };
</script>

<section class="panel" id="updates">
	<div class="panel-head">
		<h2>Обновления админки</h2>
		{#if repo && !needsSource && !editing}
			<button class="btn small" disabled={checking || waiting || running || !!busy || !alive} onclick={() => act('check')}>
				{#if checking}<span class="spinner"></span>Проверяю…{:else}<Icon d={I.refresh} size={14} />Проверить{/if}
			</button>
		{/if}
	</div>
	<div class="panel-body">
		<button class="link small" onclick={openSites}>Перейти к обновлению сайтов из Git →</button>
		{#if !u}
			<div class="skeleton" style="height: 90px"></div>
		{:else}
			<div class="version">
				<span class="faint">Сейчас работает</span>
				{#if u.version}<b class="mono">{u.version}</b>{/if}
				{#if current}
					<span class="mono">{short(current)}</span>
					{#if !managed && st?.head?.commit === current}<span class="ellipsis">{st.head.subject}</span><span class="faint nowrap">· {when(st.head.date)}</span>{/if}
					{#if managed && st?.integrated && st?.head?.commit === current}
						<span class="faint">· включает {managed.branch} <span class="mono">{short(st.integrated)}</span></span>
					{/if}
					{#if moved}<span class="faint nowrap" title="папку обновили, а админку из неё не пересобрали: ./install.sh на сервере">· в папке {short(st.head.commit)}</span>{/if}
				{:else}
					<span class="faint">версия неизвестна</span>
				{/if}
			</div>

			{#if !alive}
				<div class="note warn">
					<b>Обновлятель не запущен.</b>
					{#if managed}
						Проверьте службу обновлений на сервере.
					{:else}
						Для первой установки выполните в папке админки на сервере <span class="mono">git pull && ./install.sh</span>.
					{/if}
					{#if u.updater?.seen}<span class="faint"> Последний раз был {when(u.updater.seen)}.</span>{/if}
				</div>
			{/if}

			{#if managed}
				<p class="muted small scope">Здесь обновляется сама WebAdmin. Источник задан на сервере. Подключённые сайты обновляются отдельно.</p>
			{/if}
			{#if needsSource}
				<div class="form">
					{#if repo}
						<div class="note warn">Сохранённый адрес или ветка не подходят для этой установки WebAdmin. Восстановите источник, чтобы продолжить проверку.</div>
					{:else}
						<p class="muted small">Проверка обновлений отключена.</p>
					{/if}
					<div class="source">{managed.url} · {managed.branch}</div>
					<div class="row">
						<button class="btn primary" disabled={!!busy || running || waiting} onclick={() => save(managed)}>
							{repo ? 'Восстановить источник' : 'Включить проверку'}
						</button>
					</div>
				</div>
			{:else if !repo || (editing && !managed)}
				<form class="form" onsubmit={(e) => { e.preventDefault(); save(pinned ? { ...form, url: pinned } : form); }}>
					{#if pinned}
						<p class="muted small">Репозиторий закреплён на сервере (<span class="mono">UPDATER_REPO</span> в .env) — со страницы его не сменить, даже если кто-то завладеет входом в админку. Здесь выбирается только, что считать новой версией.</p>
					{:else}
						<p class="muted small">Вставьте ссылку на git-репозиторий админки — свой форк или основной. Админка раз в день проверяет, что в нём нового, и обновляется по кнопке.</p>
					{/if}
					<div class="pair">
						<label class="field grow"><span class="label">Ссылка на репозиторий</span>{#if pinned}<input class="input" readonly value={pinned} />{:else}<input class="input" required inputmode="url" placeholder="https://github.com/Suren878/webadmin-web" bind:value={form.url} />{/if}</label>
						{#if form.track === 'branch'}<label class="field branch"><span class="label">Ветка</span><input class="input mono" placeholder="main" bind:value={form.branch} /></label>{/if}
					</div>
					<div class="tracks" role="radiogroup" aria-label="Что считать новой версией">
						<label class="track"><input type="radio" name="track" value="releases" bind:group={form.track} /><span><b>Релизы</b> <span class="faint">— выпущенные версии (теги v1.2.3). Рекомендуется</span></span></label>
						<label class="track"><input type="radio" name="track" value="branch" bind:group={form.track} /><span><b>Ветка</b> <span class="faint">— каждый новый коммит, для тех, кто разрабатывает админку</span></span></label>
					</div>
					{#if !pinned && !repo && st?.origin && /^https:\/\//.test(st.origin)}
						<p class="faint small">
							Админка на сервере скачана из <span class="mono">{st.origin}</span>{st.origin_branch ? ` (${st.origin_branch})` : ''}.
							<button type="button" class="link" onclick={() => (form = { ...form, url: st.origin, branch: st.origin_branch || '' })}>Подставить</button>
						</p>
					{/if}
					<div class="row">
						<button class="btn primary" disabled={busy === 'save'}>{#if busy === 'save'}<span class="spinner"></span>Сохраняю…{:else}Сохранить{/if}</button>
						{#if editing}<button type="button" class="btn ghost" onclick={() => (editing = false)}>Отмена</button>{/if}
					</div>
				</form>
			{:else}
				<div class="repo">
					<Icon d={I.link} size={16} />
					<div class="grow ellipsis">
						<a class="link ellipsis" href={repo.url} target="_blank" rel="noopener noreferrer">{repo.url.replace(/^https:\/\//, '')}</a>
						<span class="faint small">{#if releases}релизы{:else}ветка <span class="mono">{repo.branch}</span>{/if}{#if pinned} · закреплён на сервере{/if}</span>
					</div>
					{#if !managed}
						<button class="btn ghost small" disabled={running} onclick={edit}>Изменить</button>
					{/if}
					<button class="btn ghost small" class:danger={!managed} disabled={running || waiting || checking || !!busy} onclick={forget}>
						{managed ? 'Отключить проверку' : 'Забыть'}
					</button>
				</div>

				{#if running || waiting}
					<div class="state">
						<span class="spinner"></span>
						<div class="grow">
							<b>{ACTION[job?.action ?? u.pending?.action] ?? 'Обновление'}{job?.to ? ` до ${short(job.to)}` : ''}…</b>
							<div class="faint small">
								{#if waiting}Ждёт обновлятель{:else if away}Админка перезапускается — страница вернётся сама, затем нужно будет войти снова{:else}Сборка и перезапуск занимают несколько минут{/if}
							</div>
						</div>
					</div>
				{:else if checking && !fresh}
					<div class="state"><span class="spinner"></span><span class="muted">Смотрю, что в репозитории…</span></div>
				{:else if fresh && st.error}
					<div class="error-box">
						Не удалось проверить обновления{st.checked ? ` (${when(st.checked)})` : ''}.
						{#if !managed}Проверьте ссылку, {releases ? 'релизы' : 'ветку'} и доступ к репозиторию.{/if}
						<pre class="detail">{why(st.error)}</pre>
					</div>
				{:else if fresh && st.latest}
					{#if st.behind > 0 && st.release?.newer !== false}
						<div class="fresh">
							<div class="fresh-head">
								<div class="grow">
									{#if st.release}
										<b>Вышла версия {st.release.tag}</b>
										<div class="faint small">{st.behind} {plural(st.behind, 'изменение', 'изменения', 'изменений')} · {when(st.latest.date)} · проверено {when(st.checked)}</div>
									{:else}
										<b>Есть новая версия: {st.behind} {plural(st.behind, 'изменение', 'изменения', 'изменений')}</b>
										<div class="faint small">{short(st.latest.commit)} · {when(st.latest.date)} · проверено {when(st.checked)}</div>
									{/if}
								</div>
								<button class="btn primary" disabled={!alive || !!busy} title={alive ? '' : 'обновлятель не запущен'} onclick={update}><Icon d={I.upload} size={15} />{st.release ? `Обновить до ${st.release.tag}` : 'Обновить с гита'}</button>
							</div>
							{#snippet commits()}
								<ul class="commits">
									{#each st.commits.slice(0, 12) as c (c.commit)}
										<li><span class="ellipsis">{c.subject}</span><span class="faint small nowrap">{c.author} · {when(c.date)}</span></li>
									{/each}
								</ul>
								{#if st.behind > 12}<div class="faint small more">и ещё {st.behind - 12}</div>{/if}
							{/snippet}
							{#if st.release}
								{#if st.release.notes?.trim()}<pre class="notes">{st.release.notes.trim()}</pre>{/if}
								<details class="between">
									<summary class="faint small">Все изменения</summary>
									{@render commits()}
								</details>
							{:else}
								{@render commits()}
							{/if}
							{#if st.ahead > 0}
								<div class="note warn small">В папке на сервере есть {st.ahead} {plural(st.ahead, 'коммит', 'коммита', 'коммитов')}, которых нет в {st.release ? st.release.tag : repo.branch}: после обновления папка будет точно как в репозитории.</div>
							{/if}
							{#if st.setup?.length}
								<div class="note small">Эта версия меняет файлы установки ({st.setup.join(', ')}): после обновления выполните на сервере <span class="mono">./install.sh</span>.</div>
							{/if}
						</div>
					{:else}
						<div class="state ok"><Icon d={I.check} size={16} /><span>{#if st.release?.newer === false && st.behind > 0}Стоит версия новее последнего релиза <span class="mono">{st.release.tag}</span>{:else if st.release}Стоит последний релиз <span class="mono">{st.release.tag}</span>{:else}Стоит последняя версия из <span class="mono">{repo.branch}</span>{/if}</span><span class="faint small">· проверено {when(st.checked)}</span></div>
					{/if}
				{:else}
					<div class="state"><span class="muted">Ещё не проверяли.</span>{#if !alive}<span class="faint small">Проверит обновлятель, когда его запустят.</span>{/if}</div>
				{/if}

				{#if job && !running}
					<div class="last" class:failed={job.phase === 'failed'}>
						{#if job.phase === 'done'}
							<Icon d={I.check} size={15} />
							<span>{ACTION[job.action] ?? 'Обновление'} {when(job.finished)}: <span class="mono">{short(job.from)}</span> → <span class="mono">{short(job.to)}</span>{job.by ? ` · ${job.by}` : ''}</span>
						{:else}
							<Icon d={I.alert} size={15} />
							<span>{ACTION[job.action] ?? 'Обновление'} {when(job.finished)} не удалось. {FAILED[job.error] ?? ''}</span>
						{/if}
					</div>
					{#if job.phase === 'failed' && job.detail}<pre class="detail">{job.detail}</pre>{/if}
				{/if}

				{#if u.log && (running || job)}
					<details class="log" open={running || job?.phase === 'failed'}>
						<summary class="faint small">Журнал обновлятеля</summary>
						<pre>{u.log}</pre>
					</details>
				{/if}

				{#if st?.previous && !running && !waiting}
					<div class="row end">
						<button class="btn ghost small" disabled={!alive || !!busy} onclick={rollback}>Вернуть прежнюю версию ({short(st.previous)})</button>
					</div>
				{/if}
			{/if}
		{/if}
	</div>
</section>

<style>
	.small {
		font-size: 12.5px;
	}
	.grow {
		flex: 1;
		min-width: 0;
	}
	.nowrap {
		white-space: nowrap;
	}
	.tracks {
		display: grid;
		gap: 6px;
		font-size: 13px;
	}
	.track {
		display: flex;
		align-items: baseline;
		gap: 8px;
		cursor: pointer;
	}
	.notes {
		margin: 10px 0 0;
		padding: 10px 12px;
		border-radius: 8px;
		background: var(--fill);
		font: inherit;
		font-size: 13px;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		max-height: 260px;
		overflow: auto;
	}
	.between {
		margin-top: 8px;
	}
	.between summary {
		cursor: pointer;
	}
	.version {
		display: flex;
		align-items: baseline;
		flex-wrap: wrap;
		column-gap: 8px;
		font-size: 13px;
		padding-bottom: 12px;
		min-width: 0;
	}
	.version > * {
		white-space: nowrap;
	}
	.version .ellipsis {
		flex: 0 1 auto;
		min-width: 0;
		max-width: 100%;
	}
	.note.warn {
		background: var(--warn-soft);
		color: var(--text);
		margin-bottom: 12px;
	}
	.source, .scope {
		overflow-wrap: anywhere;
		margin: 0 0 8px;
	}
	.form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 12px;
		padding: 2px 0 6px;
	}
	.form .btn {
		white-space: normal;
		height: auto;
		min-height: 34px;
		padding-block: 6px;
	}
	.form p {
		margin: 0;
	}
	.pair {
		display: flex;
		gap: 10px;
	}
	.branch {
		width: 150px;
		flex: none;
	}
	.row {
		display: flex;
		gap: 8px;
	}
	.row.end {
		justify-content: flex-end;
		padding-top: 10px;
	}
	button.link {
		border: 0;
		background: none;
		padding: 0;
		font: inherit;
		cursor: pointer;
	}
	.repo {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 10px 0 12px;
		border-top: 1px solid var(--hairline);
		color: var(--muted);
	}
	.repo .grow {
		display: flex;
		align-items: baseline;
		gap: 10px;
	}
	.state {
		display: flex;
		align-items: center;
		gap: 10px;
		flex-wrap: wrap;
		padding: 12px 14px;
		border-radius: 10px;
		background: var(--hover);
		font-size: 13px;
	}
	.state.ok {
		color: var(--text);
	}
	.state.ok :global(svg) {
		color: var(--ok, var(--accent));
	}
	.fresh {
		border: 1px solid var(--line);
		border-radius: 12px;
		padding: 14px;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 10px;
	}
	.fresh-head {
		display: flex;
		align-items: center;
		gap: 12px;
		flex-wrap: wrap;
	}
	.fresh-head .grow {
		flex-basis: 240px;
	}
	.commits {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 2px;
	}
	.commits li {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 12px;
		padding: 5px 0;
		border-top: 1px solid var(--hairline);
		font-size: 13px;
		min-width: 0;
	}
	.more {
		margin-top: -4px;
	}
	.last {
		display: flex;
		align-items: flex-start;
		gap: 8px;
		margin-top: 12px;
		font-size: 13px;
		color: var(--muted);
	}
	.last :global(svg) {
		flex: none;
		margin-top: 2px;
	}
	.last.failed {
		color: var(--danger);
	}
	.detail,
	.log pre {
		margin: 8px 0 0;
		padding: 10px 12px;
		border-radius: 8px;
		background: var(--field-bg, var(--hover));
		color: var(--muted);
		font: 12px/1.45 ui-monospace, SFMono-Regular, Menlo, monospace;
		white-space: pre-wrap;
		word-break: break-word;
		max-height: 260px;
		overflow: auto;
	}
	.log {
		margin-top: 12px;
	}
	.log summary {
		cursor: pointer;
	}
	@media (max-width: 600px) {
		.pair {
			flex-direction: column;
		}
		.branch {
			width: auto;
		}
		.repo {
			flex-wrap: wrap;
			row-gap: 4px;
		}
		.repo .grow {
			flex-basis: calc(100% - 26px);
			flex-direction: column;
			gap: 0;
		}
		.repo .grow a {
			white-space: normal;
			overflow-wrap: anywhere;
		}
		.repo .btn:first-of-type {
			margin-left: 18px;
		}
		.fresh-head .btn {
			width: 100%;
			justify-content: center;
		}
		.commits li {
			flex-direction: column;
			align-items: stretch;
			gap: 0;
		}
	}
</style>
