<script>
	// The AI helper's settings (for admins): on or off, whether it puts checked edits on the sites
	// by itself, the key of its runner, and the runner's port — is it open.
	import { onMount } from 'svelte';
	import { api } from '../lib/api.js';
	import { toast } from '../lib/state.svelte.js';
	import { BASE } from '../lib/router.svelte.js';
	import Icon, { I } from '../components/Icon.svelte';

	let s = $state(/** @type {any} */ (null));
	let runner = $state('');
	let token = $state('');
	let port = $state(/** @type {any} */ (null));
	let busy = $state('');
	const home = location.origin + BASE;

	async function load() {
		try {
			s = await api('/ai');
			runner = s.runner;
		} catch (e) {
			toast(e.message, 'error');
		}
	}
	onMount(load);

	async function save(body) {
		try {
			s = await api('/ai', { method: 'POST', body });
			runner = s.runner;
			return true;
		} catch (e) {
			toast(e.message, 'error');
			return false;
		}
	}
	async function newToken() {
		if (s.hasToken && !confirm('Старый ключ перестанет работать: программе ai-runner нужно будет дать новый. Продолжить?')) return;
		busy = 'token';
		try {
			token = (await api('/ai/token', { method: 'POST' })).token;
			s.hasToken = true;
		} catch (e) {
			toast(e.message, 'error');
		} finally {
			busy = '';
		}
	}
	async function check() {
		busy = 'check';
		port = null;
		try {
			if (runner.trim() !== s.runner && !(await save({ runner }))) return;
			port = await api('/ai/check', { method: 'POST' });
		} catch (e) {
			port = { open: false, why: e.message };
		} finally {
			busy = '';
		}
	}
	async function copy(text) {
		try {
			await navigator.clipboard.writeText(text);
			toast('Скопировано');
		} catch {
			toast('Не удалось скопировать: выделите и скопируйте вручную', 'error');
		}
	}
	const seen = $derived(s?.seen ? Math.round((Date.now() / 1000 - s.seen) / 60) : null);
	const env = $derived(`WEBADMIN_URL=${home}\nAI_TOKEN=${token}`);
</script>

<section class="panel" id="ai">
	<div class="panel-head">
		<h2>ИИ-помощник</h2>
		{#if s}
			<label class="check"><input type="checkbox" checked={s.enabled} onchange={(e) => save({ enabled: e.currentTarget.checked })} />Включён</label>
		{/if}
	</div>
	<div class="panel-body">
		<p class="muted small">
			Сам улучшает статьи сайтов и сам проверяет, что из этого вышло: берёт только страницы, которые поиск показывает, но которые отстают от своего места в выдаче; правку пишет одна модель и
			проверяет другая; через две–четыре недели правка, от которой стало хуже, откатывается сама. Модели запускает программа ai-runner на компьютере, где установлены Claude Code, Codex или Gemini.
		</p>
		{#if s}
			<label class="check row">
				<input type="checkbox" checked={s.auto} onchange={(e) => save({ auto: e.currentTarget.checked })} />
				<span>Ставить проверенные правки на сайт самому<span class="faint small block">Выключено — правки ждут кнопки «Применить» во вкладке SEO → Помощник</span></span>
			</label>

			<div class="line">
				<div class="grow">
					<div class="strong">Ключ ai-runner</div>
					<div class="faint small">
						{#if !s.hasToken}Ключа ещё нет{:else if seen == null}Запускатель с этим ключом ещё не приходил{:else}Запускатель приходил {seen < 2 ? 'только что' : seen < 120 ? `${seen} мин назад` : `${Math.round(seen / 60)} ч назад`}{s.engines.length ? ` · модели: ${s.engines.join(', ')}` : ''}{/if}
					</div>
				</div>
				<button class="btn small" disabled={busy === 'token'} onclick={newToken}><Icon d={I.key} size={14} />{s.hasToken ? 'Новый ключ' : 'Создать ключ'}</button>
			</div>
			{#if token}
				<div class="fresh">
					<div class="small">Ключ показан один раз. Положите эти две строки в файл настроек ai-runner (<code>/etc/webadmin/ai-runner.env</code>):</div>
					<pre>{env}</pre>
					<button class="btn small primary" onclick={() => copy(env)}><Icon d={I.copy} size={14} />Копировать</button>
				</div>
			{/if}

			<div class="line wrap">
				<div class="grow">
					<div class="strong">Адрес ai-runner</div>
					<div class="faint small">Необязательно. Если админка может достучаться до ai-runner по сети, она сама будит его раз в час; иначе он приходит сам по своему таймеру.</div>
				</div>
				<div class="port">
					<input class="input" placeholder="http://10.0.0.5:8788" bind:value={runner} onchange={() => save({ runner })} aria-label="Адрес ai-runner" />
					<button class="btn small" disabled={busy === 'check' || !runner.trim()} onclick={check}>{busy === 'check' ? 'Проверяю…' : 'Проверить'}</button>
				</div>
			</div>
			{#if port}
				<div class="result" class:ok={port.open}>
					{#if port.open}Порт открыт, ai-runner отвечает{port.engines?.length ? `. Модели на нём: ${port.engines.join(', ')}` : '. Но ни claude, ни codex, ни gemini на нём не найдены'}{:else}Порт закрыт: {port.why}{/if}
				</div>
			{/if}
		{/if}
	</div>
</section>

<style>
	.check {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		font-size: 13px;
		font-weight: 600;
		cursor: pointer;
	}
	.check.row {
		display: flex;
		align-items: flex-start;
		font-weight: 550;
		margin: 14px 0 4px;
	}
	.check.row input {
		margin-top: 3px;
	}
	.block {
		display: block;
		font-weight: 400;
	}
	.line {
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 12px 0;
		border-top: 1px solid var(--hairline);
		margin-top: 10px;
	}
	.grow {
		flex: 1;
		min-width: 0;
	}
	.port {
		display: flex;
		gap: 8px;
	}
	.port .input {
		width: 230px;
	}
	.fresh {
		display: grid;
		gap: 8px;
		justify-items: start;
		padding: 12px;
		border: 1px solid var(--hairline);
		border-radius: var(--radius);
		background: var(--fill);
	}
	pre {
		margin: 0;
		max-width: 100%;
		overflow-x: auto;
		font-size: 12px;
		user-select: all;
	}
	.result {
		padding: 9px 12px;
		border-radius: var(--radius);
		font-size: 13px;
		background: color-mix(in srgb, var(--danger) 12%, transparent);
		color: var(--danger);
	}
	.result.ok {
		background: color-mix(in srgb, var(--ok) 12%, transparent);
		color: var(--ok);
	}
	.small {
		font-size: 12.5px;
	}
	@media (max-width: 700px) {
		.line.wrap {
			flex-direction: column;
			align-items: stretch;
		}
		.port .input {
			flex: 1;
			width: auto;
		}
	}
</style>
