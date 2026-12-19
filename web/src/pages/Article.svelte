<script>
	// One article: its text in every language of the site (the source first), its address and
	// tool, publishing, a preview on the site itself, deleting. ⌘S saves the open language. The SEO
	// checks run as the text is typed (the kit's seo-lint.js, the same the import and the
	// translation use); a published article is not saved, and a draft not published, with an error.
	import { onMount } from 'svelte';
	import { fade, scale } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import { marked } from 'marked';
	import { serverApi } from '../lib/api.js';
	import { linkDraft, readIdea } from '../lib/editorial.js';
	import EditorialEvidence from './seo/EditorialEvidence.svelte';
	import { go, to, beforeLeave, query } from '../lib/router.svelte.js';
	import { trap } from '../lib/a11y.js';
	import { app, isAdmin, toast } from '../lib/state.svelte.js';
	import { ago, dateTime, langName, plural } from '../lib/format.js';
	import Icon, { I } from '../components/Icon.svelte';
	import { checkArticle, describe, width, TITLE_MAX, DESCRIPTION_MAX } from '../../../kit/src/seo-lint.js';

	/** @type {{ site: any, id: string }} */
	let { site, id } = $props();

	const isNew = $derived(id === 'new');
	const m = $derived(site.manifest);
	const source = $derived(m?.defaultLang ?? 'en');
	const languages = $derived([...(m?.languages ?? [])].sort((a, b) => (a.code === source ? -1 : b.code === source ? 1 : 0)));
	const types = $derived(Object.keys(m?.articles ?? {}));
	const tools = $derived(Object.keys(m?.tools ?? {}));

	let data = $state(/** @type {any} */ (null));
	let error = $state('');
	const ctl = new AbortController();
	const ideaId = query().get('idea');
	let idea = $state.raw(null);
	let lang = $state('');
	let busy = $state('');
	/** the form of each language */
	let forms = $state(/** @type {Record<string, any>} */ ({}));
	let saved = $state(/** @type {Record<string, string>} */ ({}));
	let current = $state(true);
	let preview = $state(false);
	let meta = $state({ type: '', slug: '', tool: '' });
	let showDelete = $state(false);
	let del = $state({ mode: 'default', path: '' });

	const empty = () => ({ title: '', description: '', h1: '', lead: '', keywords: '', body: '', faq: [] });
	const snapshot = (f) => JSON.stringify(f);

	function fill(v) {
		data = v;
		for (const l of languages) {
			const t = v.texts[l.code];
			forms[l.code] = t ? { title: t.title, description: t.description, h1: t.h1, lead: t.lead, keywords: t.keywords ?? '', body: t.body, faq: t.faq_items.map((x) => ({ ...x })) } : empty();
			saved[l.code] = snapshot(forms[l.code]);
		}
		meta = { type: v.article.type, slug: v.article.slug, tool: v.article.tool ?? '' };
	}

	async function load() {
		try {
			const result = await serverApi(site.serverId, `articles/${id}`);
			if (result.article?.site !== site.id) throw new Error('Статья относится к другому проекту.');
			fill(result);
			error = '';
		} catch (e) {
			error = e.message;
		}
	}

	// Open the editor only once the assignment has arrived. A slow response
	// can never replace text that the author has started to type.
	async function startArticle() {
		lang = source;
		meta = { type: types[0] ?? 'guides', slug: '', tool: '' };
		const text = empty();
		if (ideaId !== null) {
			try {
				if (!isAdmin()) throw new Error('Задания из плана доступны только администратору.');
				const draft = await readIdea(site, ideaId, ctl.signal);
				if (ctl.signal.aborted) return;
				idea = draft;
				for (const key of Object.keys(text)) text[key] = draft[key] ?? text[key];
				if (draft.type && (!types.length || types.includes(draft.type))) meta.type = draft.type;
				meta.slug = draft.slug || slugify(text.title);
				meta.slugTouched = !!draft.slug;
			} catch (e) {
				if (!ctl.signal.aborted) error = e.message;
				return;
			}
		}
		forms[source] = text;
		saved[source] = snapshot(text);
	}

	onMount(() => {
		if (isNew) {
			startArticle();
		} else {
			const requested = query().get('lang');
			lang = languages.some((l) => l.code === requested) ? requested : source;
			load();
		}
		const key = (e) => {
			if (e.key === 'Escape' && showDelete) {
				showDelete = false;
				return;
			}
			if ((e.metaKey || e.ctrlKey) && e.key === 's') {
				e.preventDefault();
				save();
			}
		};
		const leave = (e) => {
			if (dirtyAny()) e.preventDefault();
		};
		addEventListener('keydown', key);
		addEventListener('beforeunload', leave);
		const unguard = beforeLeave(() => !leaving && dirtyAny());
		return () => {
			ctl.abort();
			unguard();
			removeEventListener('keydown', key);
			removeEventListener('beforeunload', leave);
		};
	});

	const form = $derived(forms[lang]);
	$effect(() => {
		app.title = forms[source]?.title || data?.article?.slug || '';
		return () => (app.title = '');
	});
	const dirty = (l) => forms[l] && snapshot(forms[l]) !== saved[l];
	/** a stale translation can be marked current without changing it */
	const canSave = (l) => dirty(l) || (l !== source && langState(l) === 'stale' && current && !!forms[l]);
	/** set when the page is left on purpose (deleted): no question about unsaved edits */
	let leaving = false;
	const dirtyAny = () => Object.keys(forms).some(dirty);
	const langState = (l) => data?.langs?.[l]?.state ?? 'missing';
	const isSource = $derived(lang === source);
	const words = $derived((form?.body ?? '').trim().split(/\s+/).filter(Boolean).length);
	const seo = $derived(form ? checkArticle(form, { slug: meta.slug, source: isSource, origin: m?.origin, tool: meta.tool, tools: m ? tools : undefined }) : []);
	const seoErrors = $derived(seo.filter((i) => i.level === 'error'));
	/** the source text's errors, which keep a draft from being published */
	const sourceErrors = $derived(forms[source] ? checkArticle(forms[source], { slug: meta.slug, source: true, origin: m?.origin, tool: meta.tool, tools: m ? tools : undefined }).filter((i) => i.level === 'error') : []);

	// raw HTML in the text is shown as text here, never run
	marked.use({
		renderer: {
			html: ({ text }) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;'),
			// only web, mail and the site's own addresses; a `javascript:` link stays plain text, also
			// written as the browser will read it (`java&#9;script:`, `javascript&colon;`)
			link(token) {
				const read = document.createElement('textarea');
				read.innerHTML = String(token.href ?? '');
				const href = read.value.replace(/[\t\n\r]/g, '').replace(/^[\x00-\x20]+/, '');
				const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(href)?.[1]?.toLowerCase();
				if (scheme && !['http', 'https', 'mailto'].includes(scheme)) return this.parser.parseInline(token.tokens);
				return false;
			}
		}
	});
	const html = $derived(
		preview && form
			? marked
					.parse(form.body.replace(/\]\((article|tool):/g, '](#$1:'), { async: false })
					// where the article's tool will stand on the site
					.replace(/<p>\{\{tool\}\}<\/p>/g, `<div class="tool-slot">${meta.tool ? `Здесь будет инструмент «${meta.tool.replace(/[<&"]/g, '')}»` : 'Здесь будет инструмент статьи (не выбран)'}</div>`)
			: ''
	);

	function slugify(s) {
		const map = { а: 'a', б: 'b', в: 'v', г: 'g', д: 'd', е: 'e', ё: 'e', ж: 'zh', з: 'z', и: 'i', й: 'y', к: 'k', л: 'l', м: 'm', н: 'n', о: 'o', п: 'p', р: 'r', с: 's', т: 't', у: 'u', ф: 'f', х: 'h', ц: 'c', ч: 'ch', ш: 'sh', щ: 'sch', ы: 'y', э: 'e', ю: 'yu', я: 'ya' };
		return s
			.toLowerCase()
			.split('')
			.map((c) => map[c] ?? c)
			.join('')
			.replace(/[^a-z0-9]+/g, '-')
			.replace(/^-+|-+$/g, '')
			.slice(0, 80);
	}

	async function save() {
		if (busy || !form) return;
		if (isNew) return create();
		if (!canSave(lang)) return;
		if (data?.article?.status === 'published' && seoErrors.length) {
			toast(`Статья опубликована: сначала исправьте ошибки SEO-проверки (${seoErrors.length})`, 'error');
			return;
		}
		busy = 'save';
		const wasScheduled = data?.article?.status === 'scheduled';
		try {
			const v = await serverApi(site.serverId, `articles/${id}/texts/${lang}`, { method: 'POST', body: { text: form, current: isSource ? false : current } });
			const keep = { ...forms };
			fill(v);
			// other languages keep what is being typed there
			for (const l of Object.keys(keep)) if (l !== lang) forms[l] = keep[l];
			toast(isSource ? 'Сохранено' : `Перевод (${lang}) сохранён`);
			if (wasScheduled && v.article?.status !== 'scheduled') toast('Публикация по расписанию отменена: статья снова черновик', 'error');
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function create() {
		busy = 'save';
		try {
			// another tab or admin may have made this brief's draft meanwhile: it must still be
			// waiting for one, or a second article would be made for it
			if (idea) {
				try {
					idea = await readIdea(site, ideaId, ctl.signal);
				} catch (e) {
					if (!ctl.signal.aborted) toast(`Черновик не создан: ${e.message} Откройте план заново.`, 'error');
					return;
				}
			}
			const slug = meta.slug.trim() || slugify(form.title);
			const v = await serverApi(site.serverId, 'articles', { method: 'POST', body: { site: site.id, type: meta.type, slug, tool: meta.tool || null, text: form } });
			let warning = '';
			if (idea) {
				try {
					await linkDraft(site, ideaId, idea, v.id);
				} catch (e) {
					warning = `Черновик №${v.id} создан, но план не обновлён. ${e.message}`;
				}
			}
			if (ctl.signal.aborted) return;
			saved[source] = snapshot(form);
			toast(warning || 'Черновик создан', warning ? 'error' : 'ok');
			go(`/articles/${site.key}/${v.id}`, { replace: true });
		} catch (e) {
			if (!ctl.signal.aborted) toast(e.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function saveMeta() {
		busy = 'meta';
		const wasScheduled = data?.article?.status === 'scheduled';
		try {
			const v = await serverApi(site.serverId, `articles/${id}`, { method: 'POST', body: { slug: meta.slug.trim(), tool: meta.tool || null } });
			const keep = { ...forms };
			fill(v.article);
			for (const l of Object.keys(keep)) forms[l] = keep[l];
			toast(v.moved ? `Адрес изменён, старые адреса перенаправляют на новый (${v.moved})` : 'Сохранено');
			if (wasScheduled && v.article?.article?.status !== 'scheduled') toast('Публикация по расписанию отменена: статья снова черновик', 'error');
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function setStatus(status) {
		if (dirty(source)) {
			toast('Сначала сохраните текст', 'error');
			return;
		}
		if (status === 'published' && sourceErrors.length) {
			lang = source;
			toast(`Сначала исправьте ошибки SEO-проверки в оригинале (${sourceErrors.length})`, 'error');
			return;
		}
		busy = 'status';
		// a scheduled article taken back: only if it is still scheduled (never take down what went out meanwhile)
		const unschedule = status === 'draft' && data.article.status === 'scheduled';
		try {
			const keep = { ...forms };
			fill(await serverApi(site.serverId, `articles/${id}/status`, { method: 'POST', body: unschedule ? { status, from: 'scheduled' } : { status } }));
			for (const l of Object.keys(keep)) forms[l] = keep[l];
			toast(status === 'published' ? 'Опубликовано' : unschedule ? 'Публикация отменена, статья снова черновик' : 'Снято с публикации');
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			busy = '';
		}
	}

	async function remove() {
		busy = 'delete';
		try {
			const body = del.mode === 'gone' ? { gone: true } : del.mode === 'path' ? { redirect: del.path.trim() } : {};
			const v = await serverApi(site.serverId, `articles/${id}`, { method: 'DELETE', body });
			for (const l of Object.keys(forms)) saved[l] = snapshot(forms[l]);
			leaving = true;
			toast(v.gone ? `Удалено. Старые адреса (${v.gone}) ${del.mode === 'gone' ? 'отвечают «удалено»' : 'перенаправляют'}` : 'Удалено');
			go(`/articles/${site.key}`, { replace: true });
		} catch (e) {
			toast(e.message, 'error');
			busy = '';
		}
	}

	function openPreview() {
		const p = data?.previews?.[lang];
		if (!p) {
			toast('Сначала сохраните текст на этом языке', 'error');
			return;
		}
		window.open(site.base + p, '_blank', 'noopener');
	}

	function copyFromSource() {
		const s = forms[source];
		forms[lang] = { ...s, faq: s.faq.map((x) => ({ ...x })) };
	}

	// as wide as search results measure it: a CJK letter counts twice
	const counter = (s, max) => ({ n: width(s ?? ''), over: width(s ?? '') > max });
	const STATE = { published: ['ok', 'актуален'], stale: ['warn', 'устарел'], missing: ['', 'нет перевода'] };
</script>

<div class="page">
	<header class="page-head">
		<div class="crumbs">
			<h1 class="ellipsis">{isNew ? 'Новая статья' : forms[source]?.title || data?.article?.slug || '…'}</h1>
			{#if data}
				{#if data.article.status === 'published'}<span class="pill ok">Опубликована</span>
				{:else if data.article.status === 'scheduled'}<span class="pill accent">Выйдет {dateTime(data.article.publish_at)}</span>
				{:else}<span class="pill">Черновик</span>{/if}
			{/if}
		</div>
		<div class="actions">
			{#if !isNew && data}
				<button class="btn" onclick={openPreview} title="Открыть на сайте, как будет выглядеть"><Icon d={I.eye} size={16} />Предпросмотр</button>
				{#if data.article.status === 'published'}
					<button class="btn" disabled={!!busy} onclick={() => setStatus('draft')}>Снять с публикации</button>
				{:else if data.article.status === 'scheduled'}
					<button class="btn" disabled={!!busy} onclick={() => setStatus('draft')}>Отменить публикацию</button>
					<button class="btn" disabled={!!busy} onclick={() => setStatus('published')}><Icon d={I.upload} size={16} />Опубликовать сейчас</button>
				{:else}
					<button class="btn" disabled={!!busy} onclick={() => setStatus('published')}><Icon d={I.upload} size={16} />Опубликовать</button>
				{/if}
			{/if}
			<button class="btn primary" disabled={!form || !!busy || (!isNew && !canSave(lang))} onclick={save}>
				{#if busy === 'save'}<span class="spinner"></span>{/if}
				{isNew ? 'Создать черновик' : 'Сохранить'}
				<kbd>⌘S</kbd>
			</button>
		</div>
	</header>

	{#if error}
		<div class="error-box" role="alert">
			{error}
			{#if isNew && ideaId !== null}<a class="link" href={to(`/editorial/${site.key}`)}>Вернуться в план</a>{/if}
		</div>
	{:else if !form}
		<div class="panel skeleton" style="height: 480px"></div>
	{:else}
		{#if data?.article?.status === 'scheduled'}
			<section class="note" role="status">
				Статья выйдет сама {dateTime(data.article.publish_at)}: сервер сайта опубликует её и сообщит поисковикам. Выйдет проверенная версия:
				если сохранить правку текста, адреса или инструмента, публикация отменится и статья вернётся в черновики.
			</section>
		{/if}
		{#if idea}
			<section class="note assignment">
				<div class="row">
					<a class="link" href={to(`/editorial/${site.key}`)}>← План работ</a>
					<b>{idea.body ? 'ИИ подготовил текст. Проверьте факты и ссылки перед сохранением.' : 'Текст пока не готов. Можно написать статью вручную.'}</b>
				</div>
				{#if idea.detail}<div>{idea.detail}</div>{/if}
				<EditorialEvidence evidence={idea.evidence} />
				<div>После сохранения черновик появится в списке статей. Опубликовать его можно отдельно.</div>
			</section>
		{/if}
		{#if !isNew && languages.length > 1}
			<div class="langs" role="tablist">
				{#each languages as l (l.code)}
					{@const [cls] = STATE[langState(l.code)]}
					<button class="lang" class:on={lang === l.code} onclick={() => (lang = l.code)} title="{l.name || langName(l.code)}: {STATE[langState(l.code)][1]}">
						<span class="dot {cls}"></span>
						<span>{l.code}</span>
						{#if dirty(l.code)}<span class="unsaved" title="Не сохранено">•</span>{/if}
					</button>
				{/each}
			</div>
		{/if}

		<div class="layout" inert={isNew && !!busy}>
			<section class="panel editor">
				{#if !isSource}
					<div class="note row">
						<span>
							<b>{languages.find((l) => l.code === lang)?.name || langName(lang)}</b> —
							{langState(lang) === 'missing' ? 'перевода ещё нет' : langState(lang) === 'stale' ? 'оригинал менялся после перевода' : 'перевод актуален'}.
						</span>
						{#if langState(lang) === 'missing' && !dirty(lang)}
							<button class="btn small" onclick={copyFromSource}><Icon d={I.copy} size={14} />Взять текст оригинала</button>
						{/if}
					</div>
				{/if}
				<label class="field">
					<span class="label"><span>Заголовок для поиска (title)</span><span class="counter" class:over={counter(form.title, TITLE_MAX).over}>{counter(form.title, TITLE_MAX).n}/{TITLE_MAX}</span></span>
					<input class="input" bind:value={form.title} oninput={(e) => isNew && !meta.slugTouched && (meta.slug = slugify(e.currentTarget.value))} />
				</label>
				<label class="field">
					<span class="label"><span>Описание для поиска (description)</span><span class="counter" class:over={counter(form.description, DESCRIPTION_MAX).over}>{counter(form.description, DESCRIPTION_MAX).n}/{DESCRIPTION_MAX}</span></span>
					<textarea class="textarea" rows="2" bind:value={form.description}></textarea>
				</label>
				<label class="field">
					<span class="label"><span>Ключевые фразы</span><span class="faint">через запятую, первая — главная</span></span>
					<input class="input" bind:value={form.keywords} placeholder={isSource ? 'как сжать pdf, уменьшить размер pdf' : 'как ищут на этом языке, не дословный перевод'} />
				</label>
				<label class="field">
					<span class="label"><span>Заголовок на странице (H1)</span></span>
					<input class="input" bind:value={form.h1} />
				</label>
				<label class="field">
					<span class="label"><span>Вступление</span></span>
					<textarea class="textarea" rows="2" bind:value={form.lead}></textarea>
				</label>
				<div class="field">
					<span class="label">
						<span>Текст (Markdown)</span>
						<span class="body-tools">
							{#if words}<span class="faint">{words} {plural(words, 'слово', 'слова', 'слов')} · ~{Math.max(1, Math.round(words / 200))} мин</span>{/if}
							<span class="seg">
								<button class:on={!preview} onclick={() => (preview = false)}>Текст</button>
								<button class:on={preview} onclick={() => (preview = true)}>Как будет</button>
							</span>
						</span>
					</span>
					{#if preview}
						<div class="prose">{@html html}</div>
					{:else}
						<textarea class="textarea body" rows="22" bind:value={form.body} spellcheck="true"></textarea>
						<span class="faint hint">## Заголовок раздела, **жирный**, [ссылка](https://…), ссылка на статью — [текст](article:адрес), на инструмент — [текст](tool:id), картинка — ![что на ней](/images/файл.webp "подпись")</span>
					{/if}
				</div>
				<div class="field">
					<span class="label"><span>Вопросы и ответы (FAQ)</span></span>
					{#each form.faq as f, i (i)}
						<div class="faq">
							<input class="input" placeholder="Вопрос" bind:value={f.q} />
							<textarea class="textarea" rows="2" placeholder="Ответ" bind:value={f.a}></textarea>
							<button class="btn ghost icon" title="Убрать" onclick={() => form.faq.splice(i, 1)}><Icon d={I.trash} size={15} /></button>
						</div>
					{/each}
					<button class="btn small add" onclick={() => form.faq.push({ q: '', a: '' })}><Icon d={I.plus} size={14} />Добавить вопрос</button>
				</div>
				{#if !isSource && !isNew}
					<label class="check"><input type="checkbox" bind:checked={current} /> Перевод соответствует текущему оригиналу</label>
				{/if}
			</section>

			<aside class="side">
				<section class="panel box seo" aria-live="polite">
					<h2>
						SEO-проверка
						{#if seoErrors.length}<span class="pill danger">{seoErrors.length} {plural(seoErrors.length, 'ошибка', 'ошибки', 'ошибок')}</span>
						{:else if seo.length}<span class="pill warn">{seo.length} {plural(seo.length, 'замечание', 'замечания', 'замечаний')}</span>
						{:else}<span class="pill ok">Всё в порядке</span>{/if}
					</h2>
					{#if seo.length}
						<ul class="issues">
							{#each seo as i, k (k)}
								<li class={i.level}><span class="dot {i.level === 'error' ? 'danger' : 'warn'}"></span><span>{describe(i, 'ru')}</span></li>
							{/each}
						</ul>
					{/if}
					{#if seoErrors.length}<p class="faint small">С ошибками статью нельзя опубликовать, а опубликованную — сохранить.</p>{/if}
				</section>
				<section class="panel box">
					<h2>Адрес и инструмент</h2>
					{#if isNew && types.length > 1}
						<label class="field"><span class="label">Тип</span>
							<select class="select" bind:value={meta.type}>{#each types as t (t)}<option value={t}>{m.articles[t].title?.ru || m.articles[t].title?.[source] || t}</option>{/each}</select>
						</label>
					{/if}
					<label class="field">
						<span class="label">Адрес (slug)</span>
						<input class="input mono" bind:value={meta.slug} oninput={() => (meta.slugTouched = true)} placeholder="kak-szhat-pdf" />
					</label>
					{#if tools.length}
						<label class="field">
							<span class="label">Инструмент статьи</span>
							<select class="select" bind:value={meta.tool}>
								<option value="">Без инструмента</option>
								{#each tools as t (t)}<option value={t}>{t}</option>{/each}
							</select>
						</label>
					{/if}
					{#if !isNew && data && (meta.slug !== data.article.slug || (meta.tool || null) !== (data.article.tool || null))}
						<button class="btn small" disabled={!!busy} onclick={saveMeta}>Сохранить адрес и инструмент</button>
						{#if meta.slug !== data.article.slug && data.article.published}
							<p class="faint small">Старый адрес будет перенаправлять на новый.</p>
						{/if}
					{/if}
					{#if !isNew && data?.langs?.[lang]?.url}
						<a class="link small ext" href={data.langs[lang].url} target="_blank" rel="noopener"><Icon d={I.external} size={13} />{data.langs[lang].url.replace(/^https?:\/\//, '')}</a>
					{/if}
				</section>

				{#if !isNew && data}
					<section class="panel box">
						<h2>Языки</h2>
						<div class="small muted">Актуальны {data.fresh} из {data.of}</div>
						<div class="lang-list">
							{#each languages as l (l.code)}
								{@const [cls, word] = STATE[langState(l.code)]}
								<button class="lang-line" class:on={lang === l.code} onclick={() => (lang = l.code)}>
									<span class="dot {cls}"></span><span class="ellipsis">{l.name || langName(l.code)}</span><span class="faint">{word}</span>
								</button>
							{/each}
						</div>
					</section>
					<section class="panel box small muted">
						<div>Создана {dateTime(data.article.created)}</div>
						{#if data.article.published}<div>Опубликована {dateTime(data.article.published)}</div>{/if}
						{#if data.article.publish_at}<div>Запланирована на {dateTime(data.article.publish_at)}</div>{/if}
						{#if data.texts[lang]}<div>Текст ({lang}) изменён {ago(data.texts[lang].updated)}</div>{/if}
						<div>Сохранений: {data.revisions}</div>
						<button class="btn small danger del" onclick={() => (showDelete = true)}><Icon d={I.trash} size={14} />Удалить статью</button>
					</section>
				{/if}
			</aside>
		</div>
	{/if}
</div>

{#if showDelete}
	<div class="modal-bg" role="presentation" transition:fade={{ duration: 140 }} onclick={(e) => e.target === e.currentTarget && (showDelete = false)}>
		<div class="modal panel" role="dialog" aria-modal="true" aria-labelledby="del-title" use:trap transition:scale={{ start: 0.96, duration: 160, easing: cubicOut }}>
			<h2 id="del-title">Удалить статью?</h2>
			<p class="muted">Статья удалится со всеми переводами и историей. {data?.article?.published ? 'Что делать с её адресами:' : ''}</p>
			{#if data?.article?.published}
				<label class="check"><input type="radio" bind:group={del.mode} value="default" /> Перенаправить на страницу инструмента (или список статей)</label>
				<label class="check"><input type="radio" bind:group={del.mode} value="path" /> Перенаправить на адрес на сайте</label>
				{#if del.mode === 'path'}<input class="input mono" placeholder="/compress-pdf/" bind:value={del.path} />{/if}
				<label class="check"><input type="radio" bind:group={del.mode} value="gone" /> Ответить «страница удалена» (410)</label>
			{/if}
			<div class="modal-actions">
				<!-- svelte-ignore a11y_autofocus -->
				<button class="btn" autofocus onclick={() => (showDelete = false)}>Отмена</button>
				<button class="btn primary danger-bg" disabled={busy === 'delete'} onclick={remove}>Удалить</button>
			</div>
		</div>
	</div>
{/if}

<style>
	.crumbs {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
		flex: 1 1 320px;
	}
	.crumbs h1 {
		font-size: 19px;
	}
	.actions {
		display: flex;
		gap: 8px;
		flex-wrap: wrap;
	}
	kbd {
		font: inherit;
		font-size: 11px;
		opacity: 0.7;
	}
	.langs {
		display: flex;
		gap: 4px;
		overflow-x: auto;
		padding-bottom: 10px;
		margin-bottom: 4px;
		scrollbar-width: thin;
	}
	.lang {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 28px;
		padding: 0 10px;
		border: 1px solid var(--hairline);
		border-radius: 8px;
		background: var(--card);
		font-size: 12.5px;
		font-weight: 600;
		text-transform: uppercase;
		cursor: pointer;
		flex: none;
	}
	.lang.on {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.unsaved {
		color: var(--accent-text);
	}
	.layout {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 300px;
		gap: 14px;
		align-items: start;
	}
	.editor {
		display: grid;
		gap: 16px;
		padding: 18px;
	}
	.assignment {
		display: grid;
		gap: 6px;
		margin-bottom: 14px;
		overflow-wrap: anywhere;
	}
	.assignment b {
		color: var(--text);
	}
	.row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		flex-wrap: wrap;
	}
	.body {
		font-family: var(--mono);
		font-size: 13px;
		min-height: 360px;
	}
	.body-tools {
		display: flex;
		align-items: center;
		gap: 10px;
		font-weight: 400;
	}
	.label:has(.body-tools) {
		flex-wrap: wrap;
		align-items: center;
		row-gap: 6px;
	}
	.hint {
		font-size: 12px;
	}
	.prose {
		min-height: 360px;
		padding: 4px 2px;
		line-height: 1.65;
		font-size: 15px;
	}
	.prose :global(.tool-slot) {
		display: grid;
		place-items: center;
		min-height: 64px;
		margin: 12px 0;
		padding: 12px;
		border: 1px dashed var(--line);
		border-radius: 12px;
		background: var(--fill);
		color: var(--faint);
		font-size: 13px;
	}
	.prose :global(h2) {
		font-size: 19px;
		margin: 22px 0 8px;
	}
	.prose :global(h3) {
		font-size: 16px;
		margin: 18px 0 6px;
	}
	.prose :global(a) {
		color: var(--accent-text);
	}
	.prose :global(table) {
		border-collapse: collapse;
	}
	.prose :global(td),
	.prose :global(th) {
		border: 1px solid var(--line);
		padding: 4px 8px;
	}
	.prose :global(blockquote) {
		margin: 0;
		padding: 4px 14px;
		border-left: 3px solid var(--accent);
		color: var(--muted);
	}
	.prose :global(code) {
		font-family: var(--mono);
		font-size: 13px;
		background: var(--fill);
		padding: 1px 4px;
		border-radius: 4px;
	}
	.faq {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 6px 8px;
		padding: 10px;
		border: 1px solid var(--hairline);
		border-radius: 10px;
	}
	.faq .input {
		grid-column: 1;
	}
	.faq .textarea {
		grid-column: 1;
	}
	.faq .btn {
		grid-column: 2;
		grid-row: 1 / 3;
		align-self: start;
	}
	.add {
		justify-self: start;
	}
	.check {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 13.5px;
	}
	.side {
		display: grid;
		gap: 14px;
		position: sticky;
		top: 16px;
	}
	.box {
		display: grid;
		gap: 10px;
		padding: 14px;
	}
	.seo h2 {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
	}
	.issues {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: 8px;
		font-size: 12.5px;
		line-height: 1.45;
		max-height: 420px;
		overflow: auto;
	}
	.issues li {
		display: flex;
		gap: 8px;
		align-items: baseline;
	}
	.issues .dot {
		transform: translateY(-1px);
	}
	.issues li.error {
		color: var(--text);
	}
	.issues li.warning {
		color: var(--muted);
	}
	.small {
		font-size: 12.5px;
	}
	.ext {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		word-break: break-all;
	}
	.lang-list {
		display: grid;
		gap: 1px;
		max-height: 300px;
		overflow-y: auto;
		margin: 0 -6px;
	}
	.lang-line {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 5px 6px;
		border: 0;
		border-radius: 7px;
		background: none;
		text-align: left;
		cursor: pointer;
		font-size: 13px;
	}
	.lang-line .ellipsis {
		flex: 1;
	}
	.lang-line:hover,
	.lang-line.on {
		background: var(--hover);
	}
	.del {
		justify-self: start;
		margin-top: 4px;
	}
	.modal-bg {
		position: fixed;
		inset: 0;
		z-index: 50;
		display: grid;
		place-items: center;
		padding: 16px;
		background: rgba(8, 6, 16, 0.62);
		backdrop-filter: blur(3px);
	}
	.modal {
		width: min(460px, 100%);
		padding: 20px;
		display: grid;
		gap: 12px;
		box-shadow: var(--shadow);
	}
	.modal p {
		margin: 0;
	}
	.modal-actions {
		display: flex;
		justify-content: flex-end;
		gap: 8px;
		margin-top: 6px;
	}
	.danger-bg {
		background: var(--danger);
	}
	@media (max-width: 1000px) {
		.layout {
			grid-template-columns: minmax(0, 1fr);
		}
		.side {
			position: static;
		}
	}
</style>
