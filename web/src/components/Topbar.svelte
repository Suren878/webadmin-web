<script>
	// The bar above the sheet, on the window's base: the menu button and where one is on the left;
	// on the right, buttons that open pop-ups (the menu on the left is for moving between pages):
	// the search, notifications, settings (the theme, and the way to all settings), the profile.
	// For admins, a new version of the admin brings a button that puts it in.
	import { SECTIONS } from '../lib/sections.js';
	import { saved } from '../lib/saved.js';
	import { app, allSites, setTheme, isAdmin, ROLE, untranslated, newAdminVersion, updateChecked, siteReleases, toast } from '../lib/state.svelte.js';
	import { route, go, query, to } from '../lib/router.svelte.js';
	import { api } from '../lib/api.js';
	import { ago, plural, langName } from '../lib/format.js';
	import { fly } from 'svelte/transition';
	import { cubicOut } from 'svelte/easing';
	import Icon, { I } from './Icon.svelte';
	import Search from './Search.svelte';

	/** @type {{ siteKey: string, ontoggle: () => void }} */
	let { siteKey, ontoggle } = $props();

	// ---------------------------------------------------------------- search
	/** the breadcrumbs' place is the search field while it is open */
	let searching = $state(false);
	/** @type {any} */
	let field = $state();
	function openSearch() {
		menu = '';
		if (searching) field?.focus();
		else searching = true;
	}
	function closeSearch() {
		searching = false;
	}
	/** ⌘K (Ctrl+K) opens it from anywhere */
	function hotkey(e) {
		if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			openSearch();
		}
	}

	const sites = $derived(allSites());
	const parts = $derived(route.path.split('/').filter(Boolean));
	const section = $derived(parts[0] ?? '');
	const site = $derived(sites.find((s) => s.key === siteKey));
	const NAMES = { ...Object.fromEntries(SECTIONS.map((s) => [s.id, s.label])), settings: 'Настройки' };

	const q = $derived((void route.search, query()));

	/** A page of the site by its route or by its address in a language: its title and language. */
	function pageOf(path) {
		for (const p of site?.manifest?.pages ?? []) {
			if (p.route === path) return { title: p.title, lang: '' };
			for (const [lang, pp] of Object.entries(p.paths ?? {})) if (pp === path) return { title: p.title, lang: lang === site.manifest.defaultLang ? '' : lang };
		}
		return null;
	}
	/** The current address without some of its parameters. */
	function without(path, ...keys) {
		const p = new URLSearchParams(route.search);
		for (const k of keys) p.delete(k);
		const rest = p.toString();
		return path + (rest ? '?' + rest : '');
	}

	/**
	 * Where one is; the last crumb is the page itself. `detail`: the page narrows its section to
	 * one thing (a page of the site, an article) — the crumb before it leads back.
	 * @type {{ label: string, href?: string, detail?: boolean }[]}
	 */
	const crumbs = $derived.by(() => {
		const out = [{ label: 'Обзор', href: '/' }];
		if (site && NAMES[section]) {
			out.push({ label: site.name, href: `/traffic/${site.key}` });
			if (section === 'articles' && parts[3]) {
				out.push({ label: 'Статьи', href: `/articles/${site.key}` });
				out.push({ label: parts[3] === 'new' ? 'Новая статья' : app.title || 'Статья', detail: true });
			} else if (section === 'traffic' && q.get('page')) {
				// visits of one page: back to all of them, in the same period
				const route_ = q.get('page') ?? '';
				const lang = q.get('lang');
				const keep = q.get('period');
				out.push({ label: 'Посещаемость', href: `/traffic/${site.key}${keep ? `?period=${encodeURIComponent(keep)}` : ''}` });
				out.push({ label: (pageOf(route_)?.title || route_) + (lang ? ` · ${lang.toUpperCase()}` : ''), detail: true });
			} else if (section === 'seo' && q.get('page')) {
				// the report of one page: back to the tab it was opened from
				const path = q.get('page') ?? '';
				const p = pageOf(path);
				out.push({ label: NAMES.seo, href: without(route.path, 'page') });
				out.push({ label: p ? p.title + (p.lang ? ` · ${p.lang.toUpperCase()}` : '') : path, detail: true });
			} else out.push({ label: NAMES[section] });
		}
		out[out.length - 1].href = undefined;
		return out;
	});
	/** on a phone, where the crumbs before the last do not fit: the way back from a narrowed page */
	const back = $derived(crumbs.at(-1)?.detail ? crumbs.at(-2) : null);

	// ---------------------------------------------------------------- notifications
	/** What needs attention, from what the admin already knows. */
	const notes = $derived.by(() => {
		const out = [];
		// the admin on a site's own domain shares its origin: a script of the site could act here
		const here = location.hostname;
		const shared = isAdmin() && sites.some((s) => s.host.replace(/:\d+$/, '').toLowerCase() === here);
		if (shared) out.push({ id: `shared-origin:${here}`, kind: 'warn', icon: I.key, text: `Админка открыта на домене сайта ${here}`, sub: `скрипт сайта может действовать от имени вошедших — надёжнее свой поддомен, например admin.${here.replace(/^www\./, '')}`, href: '/settings#updates' });
		for (const srv of app.servers ?? []) {
			if (srv.error) out.push({ id: `srv:${srv.id}:${srv.error}`, kind: 'danger', icon: I.server, text: `Сервер «${srv.name}» не отвечает`, sub: srv.error, href: '/settings#servers' });
		}
		// a new version of the admin in its repository, or an update that failed
		const up = app.update;
		const st = updateChecked(up) ? up.state : null;
		if (st?.behind > 0 && st.job?.phase !== 'running' && !st.error && st.release?.newer !== false) {
			const changes = `${st.behind} ${plural(st.behind, 'изменение', 'изменения', 'изменений')}`;
			out.push({ id: `update:${st.latest?.commit}`, kind: '', icon: I.upload, text: st.release ? `Вышла версия админки ${st.release.tag}` : 'Новая версия админки', sub: st.release ? changes : `${changes} в ${up.repo.branch}`, href: '/settings#updates' });
		}
		if (st?.job?.phase === 'failed') out.push({ id: `update-failed:${st.job.id}`, kind: 'danger', icon: I.upload, text: 'Обновление админки не удалось', sub: 'подробности в настройках', href: '/settings#updates' });
		// a new version of a site in its repository (the settings install it), or its last install,
		// rollback or check that failed
		for (const { key, name, item: s, fresh, failed } of siteReleases()) {
			if (fresh) {
				const changes = `${s.behind} ${plural(s.behind, 'изменение', 'изменения', 'изменений')} в ${s.branch}`;
				out.push({ id: `site-update:${key}:${s.latest}`, kind: '', icon: I.upload, text: `Новая версия сайта ${name}`, sub: s.ready ? `${changes} · можно обновить` : s.reason || changes, href: '/settings#site-git' });
			}
			if (failed) {
				const what = { check: 'не удалось проверить новую версию', rollback: 'откат сайта не удался' }[s.job.action] ?? 'обновление сайта не удалось';
				out.push({ id: `site-update-failed:${key}:${s.job.id}`, kind: s.job.action === 'check' ? 'warn' : 'danger', icon: I.upload, text: `${name}: ${what}`, sub: s.job.detail || 'подробности в настройках', href: '/settings#site-git' });
			}
		}
		for (const s of sites) {
			const check = app.seo.find((r) => String(r.server) === String(s.serverId) && r.site === s.id);
			const errors = check?.counts?.error ?? 0;
			if (errors) out.push({ id: `seo:${s.key}:${check.finished}`, kind: 'danger', icon: I.search, text: `${s.name}: ${errors} ${plural(errors, 'ошибка', 'ошибки', 'ошибок')} SEO`, sub: `проверено ${ago(check.finished)}`, href: `/audit/${s.key}` });
			const g = app.gsc?.sites?.find((x) => x.site === s.key);
			if (g?.error) out.push({ id: `gsc:${s.key}:${g.error}`, kind: 'danger', icon: I.search, text: `${s.name}: Search Console не загружается`, sub: g.error, href: '/settings#google' });
			const drafts = Object.values(s.raw?.articles ?? {}).reduce((n, t) => n + (t.draft ?? 0), 0);
			if (drafts) out.push({ id: `drafts:${s.key}:${drafts}`, kind: '', icon: I.doc, text: `${s.name}: ${drafts} ${plural(drafts, 'черновик', 'черновика', 'черновиков')}`, sub: 'ждут публикации', href: `/articles/${s.key}?status=draft` });
			// a language without an up-to-date text of some articles (none, or older than the original):
			// what the articles' list shows for it; a new language lacks them all
			const lacking = untranslated(s);
			if (lacking.length) {
				const [top, ...rest] = lacking;
				const why = top.stale
					? top.absent
						? `нет перевода: ${top.absent}, устарели: ${top.stale} — оригинал менялся после перевода`
						: 'оригинал менялся после перевода'
					: 'этот язык видят посетители, а статей на нём нет';
				out.push({
					id: `lacking:${s.key}:${lacking.map((l) => `${l.code}${l.absent}-${l.stale}`).join(',')}`,
					kind: 'warn',
					icon: I.globe,
					text: `${s.name}: ${top.missing} ${plural(top.missing, 'статья', 'статьи', 'статей')} без актуального перевода (${langName(top.code).toLowerCase()})`,
					sub: rest.length ? `и ещё ${rest.length} ${plural(rest.length, 'язык', 'языка', 'языков')} с пропусками` : why,
					href: `/articles/${s.key}?lacking=${rest.length ? '*' : top.code}`
				});
			}
		}
		return out;
	});
	let seen = $state(
		(() => {
			try {
				return new Set(JSON.parse(saved.get('seen') || '[]'));
			} catch {
				return new Set();
			}
		})()
	);
	const unread = $derived(notes.filter((n) => !seen.has(n.id)).length);

	let menu = $state(/** @type {'' | 'notes' | 'prefs' | 'me'} */ (''));
	const THEMES = [
		{ id: 'dark', label: 'Тёмная', icon: I.moon },
		{ id: 'light', label: 'Светлая', icon: I.sun },
		{ id: '', label: 'Системная', icon: I.monitor }
	];
	function toggle(m) {
		menu = menu === m ? '' : m;
		if (menu === 'notes') {
			seen = new Set([...seen, ...notes.map((n) => n.id)]);
			saved.set('seen', JSON.stringify([...seen].slice(-200)));
		}
	}
	function open(href) {
		menu = '';
		go(href);
	}

	// ---------------------------------------------------------------- a new version
	const fresh = $derived(newAdminVersion());
	let updating = $state(false);
	async function updateNow() {
		const v = fresh;
		if (!v) return;
		const setup = v.setup.length ? `\n\nЭта версия меняет файлы установки (${v.setup.join(', ')}): после обновления выполните на сервере ./install.sh.` : '';
		if (!confirm(`Обновить админку до ${v.label}?\n\nОна пересоберётся и перезапустится — это несколько минут. После перезапуска нужно будет войти снова.${setup}`)) return;
		updating = true;
		try {
			app.update = await api('/update/apply', { method: 'POST', body: { commit: v.commit } });
			// the settings show how it goes
			go('/settings#updates');
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			updating = false;
		}
	}

	const who = $derived(app.auth?.person || '');
	const initials = $derived(
		(who || app.auth?.key || 'А')
			.split(/\s+/)
			.filter(Boolean)
			.slice(0, 2)
			.map((w) => w[0].toUpperCase())
			.join('')
	);

	async function logout() {
		menu = '';
		try {
			await api('/auth/logout', { method: 'POST', body: {} });
		} finally {
			app.signedIn = false;
			app.servers = null;
		}
	}
</script>

<svelte:window onkeydown={(e) => (e.key === 'Escape' && (menu = ''), hotkey(e))} />

<header class="top" class:searching>
	<button class="ic" onclick={ontoggle} aria-label="Меню" title="Свернуть или развернуть меню"><Icon d={I.panel} size={20} /></button>
	<span class="sep" aria-hidden="true"></span>
	<div class="mid">
		<nav class="crumbs" aria-label="Где вы" aria-hidden={searching} inert={searching}>
			{#if back?.href}<a class="back" href={to(back.href)} aria-label="Назад: {back.label}" title="Назад: {back.label}"><Icon d={I.left} size={18} stroke={2.2} /></a>{/if}
			{#each crumbs as c, i (i)}
				{#if i}<Icon d={I.right} size={14} stroke={2} class="crumb-sep" />{/if}
				{#if c.href}<a href={to(c.href)} class="crumb">{c.label}</a>{:else}<span class="crumb here">{c.label}</span>{/if}
			{/each}
		</nav>
		{#if searching}<Search bind:this={field} {siteKey} onclose={closeSearch} />{/if}
	</div>

	<div class="actions">
		{#if fresh}
			<button class="update" disabled={updating} onclick={updateNow} title="Вышла новая версия админки: {fresh.label}. Обновить сейчас">
				<Icon d={I.upload} size={15} /><span class="update-text">Обновить <span class="update-to">до {fresh.label}</span></span>
			</button>
		{/if}
		<button class="ic find" class:active={searching} onclick={openSearch} aria-label="Поиск (⌘K)" title="Поиск (⌘K)"><Icon d={I.search} size={20} /></button>
		<div class="pop-wrap">
			<button class="ic" class:active={menu === 'notes'} onclick={() => toggle('notes')} aria-label="Уведомления" aria-expanded={menu === 'notes'} title="Уведомления">
				<Icon d={I.bell} size={20} />
				{#if unread}<span class="count">{unread > 9 ? '9+' : unread}</span>{/if}
			</button>
			{#if menu === 'notes'}
				<div class="pop notes" transition:fly={{ y: -6, duration: 160, easing: cubicOut }}>
					<div class="pop-head">Уведомления</div>
					{#each notes as n (n.id)}
						<button class="note" onclick={() => open(n.href)}>
							<span class="note-ic {n.kind}"><Icon d={n.icon} size={15} /></span>
							<span class="note-text"><span class="ellipsis">{n.text}</span><span class="sub ellipsis">{n.sub}</span></span>
						</button>
					{:else}
						<div class="empty-note"><Icon d={I.check} size={18} /> Всё в порядке</div>
					{/each}
				</div>
			{/if}
		</div>
		<div class="pop-wrap">
			<button class="ic" class:active={menu === 'prefs'} onclick={() => toggle('prefs')} aria-label="Настройки" aria-expanded={menu === 'prefs'} title="Настройки">
				<Icon d={I.gear} size={20} />
			</button>
			{#if menu === 'prefs'}
				<div class="pop prefs" transition:fly={{ y: -6, duration: 160, easing: cubicOut }}>
					<div class="pop-head">Тема</div>
					<div class="themes">
						{#each THEMES as t (t.id)}
							<button class="theme" class:on={app.theme === t.id} onclick={() => setTheme(t.id)} aria-pressed={app.theme === t.id}>
								<span class="swatch {t.id || (app.systemDark ? 'dark' : 'light')}"><Icon d={t.icon} size={16} /></span>
								<span>{t.label}</span>
							</button>
						{/each}
					</div>
					<div class="pop-sep"></div>
					<button class="pop-item" onclick={() => open('/settings')}>
						<Icon d={I.sliders} size={16} />
						<span class="item-text"><span>{isAdmin() ? 'Все настройки' : 'Настройки'}</span><span class="sub">{isAdmin() ? 'серверы, Google, участники, ИИ, обновления, ключи' : 'мои ключи входа'}</span></span>
					</button>
				</div>
			{/if}
		</div>
		<div class="pop-wrap">
			<button class="avatar" class:active={menu === 'me'} onclick={() => toggle('me')} aria-label="Профиль" aria-expanded={menu === 'me'}>{initials}</button>
			{#if menu === 'me'}
				<div class="pop me" transition:fly={{ y: -6, duration: 160, easing: cubicOut }}>
					<div class="me-head">
						<span class="avatar big">{initials}</span>
						<span class="me-text"><b class="ellipsis">{who || 'Администратор'}</b><span class="sub ellipsis">{[ROLE[app.auth?.role], app.auth?.key].filter(Boolean).join(' · ') || 'вход по ключу доступа'}</span></span>
					</div>
					<button class="pop-item" onclick={() => open('/settings#keys')}><Icon d={I.key} size={16} />Мои ключи входа</button>
					<button class="pop-item danger" onclick={logout}><Icon d={I.logout} size={16} />Выйти</button>
				</div>
			{/if}
		</div>
	</div>
</header>
{#if menu}<button class="veil" aria-label="Закрыть" onclick={() => (menu = '')}></button>{/if}

<style>
	.top {
		position: relative;
		z-index: 40;
		display: flex;
		align-items: center;
		gap: 10px;
		height: 62px;
		padding: 0 14px 0 6px;
		color: var(--text);
	}
	.update {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 32px;
		padding: 0 12px;
		margin-right: 6px;
		border: 0;
		border-radius: 999px;
		background: linear-gradient(135deg, var(--accent), var(--accent-2));
		color: #fff;
		box-shadow: 0 6px 18px -6px var(--accent-glow);
		font: inherit;
		font-size: 13px;
		font-weight: 600;
		white-space: nowrap;
		cursor: pointer;
	}
	.update:hover {
		filter: brightness(1.08);
	}
	.update:disabled {
		opacity: 0.6;
		cursor: default;
	}
	@media (max-width: 640px) {
		.update-to {
			display: none;
		}
	}
	.ic {
		position: relative;
		display: grid;
		place-items: center;
		width: 40px;
		height: 40px;
		border: 0;
		border-radius: 12px;
		background: none;
		color: var(--muted);
		cursor: pointer;
		transition: color 0.15s, background 0.15s;
		flex: none;
	}
	.ic:hover,
	.ic.active {
		color: var(--text);
		background: var(--hover);
	}
	.sep {
		width: 1px;
		height: 22px;
		background: var(--line);
		margin: 0 6px;
		flex: none;
	}
	/* the breadcrumbs, or the search field over their place */
	.mid {
		position: relative;
		flex: 1;
		min-width: 0;
		height: 44px;
		display: flex;
		align-items: center;
	}
	.crumbs {
		display: flex;
		align-items: center;
		gap: 10px;
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		font-size: 16px;
		font-weight: 550;
		transition:
			opacity 0.2s,
			transform 0.25s var(--ease-out);
	}
	.searching .crumbs {
		opacity: 0;
		transform: translateX(-8px);
	}
	/* the magnifier gives way to the field it opened */
	.find {
		transition:
			opacity 0.2s,
			color 0.15s,
			background 0.15s;
	}
	.searching .find {
		opacity: 0;
		pointer-events: none;
	}
	.crumbs :global(.crumb-sep) {
		color: var(--faint);
		flex: none;
	}
	.crumb {
		color: var(--faint);
		overflow: hidden;
		text-overflow: ellipsis;
		transition: color 0.15s;
	}
	/* the way back, on phones only */
	.back {
		display: none;
		place-items: center;
		width: 32px;
		height: 32px;
		margin-right: -2px;
		border-radius: 9px;
		color: var(--muted);
		flex: none;
	}
	.back:hover {
		color: var(--text);
		background: var(--hover);
	}
	a.crumb:hover {
		color: var(--text);
	}
	.crumb.here {
		color: var(--text);
		font-weight: 600;
	}
	.actions {
		margin-left: 10px;
		display: flex;
		align-items: center;
		gap: 6px;
		flex: none;
	}
	.count {
		position: absolute;
		top: 3px;
		right: 3px;
		display: grid;
		place-items: center;
		min-width: 18px;
		height: 18px;
		padding: 0 5px;
		border-radius: 999px;
		background: #f04f5f;
		color: #fff;
		font-size: 11px;
		font-weight: 700;
		box-shadow: 0 0 0 2px var(--frame);
		animation: pop 0.3s cubic-bezier(0.2, 0.8, 0.2, 1.4);
	}
	@keyframes pop {
		from {
			transform: scale(0.4);
		}
	}
	.avatar {
		display: grid;
		place-items: center;
		width: 42px;
		height: 42px;
		margin-left: 6px;
		border: 1px solid var(--line);
		border-radius: 50%;
		background: var(--avatar-bg);
		color: var(--muted);
		font-size: 14px;
		font-weight: 700;
		letter-spacing: 0.02em;
		cursor: pointer;
		transition: border-color 0.15s, box-shadow 0.15s;
		flex: none;
	}
	.avatar:hover,
	.avatar.active {
		border-color: rgba(139, 92, 246, 0.7);
		box-shadow: 0 0 0 4px rgba(139, 92, 246, 0.18);
	}
	.avatar.big {
		width: 40px;
		height: 40px;
		margin: 0;
		cursor: default;
	}
	.pop-wrap {
		position: relative;
	}
	.pop {
		position: absolute;
		top: calc(100% + 10px);
		right: 0;
		z-index: 50;
		width: 340px;
		max-width: calc(100vw - 24px);
		padding: 6px;
		border-radius: 16px;
		background: var(--pop-bg);
		border: 1px solid var(--line);
		box-shadow: 0 24px 70px rgba(0, 0, 0, 0.55);
		color: var(--text);
	}
	.pop.me {
		width: 280px;
	}
	.pop.prefs {
		width: 320px;
	}
	.themes {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 6px;
		padding: 2px 4px 6px;
	}
	.theme {
		display: grid;
		justify-items: center;
		gap: 7px;
		padding: 10px 4px 9px;
		border: 1px solid var(--line);
		border-radius: 12px;
		background: none;
		color: var(--muted);
		font-size: 12.5px;
		font-weight: 550;
		cursor: pointer;
		transition:
			border-color 0.15s,
			color 0.15s,
			background 0.15s;
	}
	.theme:hover {
		color: var(--text);
		background: var(--hover);
	}
	.theme.on {
		color: var(--text);
		border-color: var(--accent);
		box-shadow: 0 0 0 3px var(--accent-soft);
	}
	.swatch {
		display: grid;
		place-items: center;
		width: 44px;
		height: 30px;
		border-radius: 8px;
		border: 1px solid var(--line);
	}
	.swatch.dark {
		background: #16161b;
		color: #f4f4f7;
	}
	.swatch.light {
		background: #f4f3f8;
		color: #18161f;
	}
	.pop-sep {
		height: 1px;
		margin: 4px 6px;
		background: var(--hairline);
	}
	.item-text {
		display: grid;
		min-width: 0;
		text-align: left;
	}
	.pop-head {
		padding: 8px 10px 6px;
		font-size: 12.5px;
		font-weight: 600;
		color: var(--faint);
	}
	.note,
	.pop-item {
		display: flex;
		align-items: center;
		gap: 11px;
		width: 100%;
		padding: 9px 10px;
		border: 0;
		border-radius: 11px;
		background: none;
		color: var(--text);
		text-align: left;
		cursor: pointer;
		font-size: 13.5px;
	}
	.note:hover,
	.pop-item:hover {
		background: var(--hover);
	}
	.note-ic {
		display: grid;
		place-items: center;
		width: 30px;
		height: 30px;
		border-radius: 9px;
		background: rgba(139, 92, 246, 0.18);
		color: var(--accent-text);
		flex: none;
	}
	.note-ic.danger {
		background: rgba(251, 113, 133, 0.15);
		color: var(--danger);
	}
	.note-ic.warn {
		background: rgba(251, 191, 36, 0.14);
		color: var(--warn);
	}
	.note-text {
		display: grid;
		min-width: 0;
		gap: 1px;
	}
	.sub {
		font-size: 12px;
		color: var(--faint);
	}
	.ellipsis {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.empty-note {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 16px 10px;
		color: var(--ok);
		font-size: 13.5px;
	}
	.me-head {
		display: flex;
		align-items: center;
		gap: 11px;
		padding: 10px 10px 12px;
		margin-bottom: 4px;
		border-bottom: 1px solid var(--line);
	}
	.me-text {
		display: grid;
		min-width: 0;
	}
	.pop-item {
		color: var(--muted);
	}
	.pop-item:hover {
		color: var(--text);
	}
	.pop-item.danger:hover {
		color: var(--danger);
	}
	.veil {
		position: fixed;
		inset: 0;
		z-index: 35;
		border: 0;
		background: none;
		cursor: default;
	}
	@media (max-width: 760px) {
		.top {
			height: 56px;
			padding: 0 8px 0 4px;
			gap: 4px;
		}
		.sep {
			display: none;
		}
		.crumbs {
			font-size: 15px;
			gap: 6px;
		}
		.crumb:not(.here),
		.crumbs :global(.crumb-sep) {
			display: none;
		}
		.back {
			display: grid;
		}
		.searching .actions > :not(.find) {
			display: none;
		}
		.searching .find {
			width: 0;
			margin: 0;
		}
		.avatar {
			width: 36px;
			height: 36px;
			margin-left: 2px;
			font-size: 12.5px;
		}
		/* pop-ups span the screen under the bar instead of hanging off their button */
		.pop-wrap {
			position: static;
		}
		.pop,
		.pop.me,
		.pop.prefs {
			position: fixed;
			top: 62px;
			left: 10px;
			right: 10px;
			width: auto;
			max-width: none;
		}
	}
</style>
