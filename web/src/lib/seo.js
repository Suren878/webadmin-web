// Words for Search Console data: Google's indexing states in Russian with what to do, formats
// for positions and shares, and the periods of the SEO pages.

export const SEO_PERIODS = [
	{ days: 7, label: '7 дней', short: '7 дн.' },
	{ days: 28, label: '28 дней', short: '28 дн.' },
	{ days: 90, label: '3 месяца', short: '3 мес.' },
	{ days: 180, label: '6 месяцев', short: '6 мес.' },
	{ days: 365, label: 'Год', short: 'Год' },
	{ days: 486, label: '16 месяцев', short: '16 мес.' }
];

/** A position's change in places: `{ text: '−1,2', cls: 'up' }` (smaller is better). */
export function posChange(cur, prev) {
	if (!cur || !prev) return null;
	const d = cur - prev;
	if (Math.abs(d) < 0.05) return { text: '0', cls: 'flat' };
	return { text: `${d > 0 ? '+' : '−'}${Math.abs(d).toFixed(1).replace('.', ',')}`, cls: d < 0 ? 'up' : 'down' };
}

/** Numbers a day: whole from 100, one decimal below. */
export const perDay = (v) => (v == null ? '—' : v >= 100 ? Math.round(v).toLocaleString('ru-RU') : v.toFixed(1).replace('.', ','));

/** 6.04 → «6,0» */
export const position = (p) => (p == null || p === 0 ? '—' : p.toFixed(1).replace('.', ','));
/** 0.0234 → «2,3%» */
export const share = (x) => (x == null ? '—' : `${(x * 100).toFixed(x < 0.1 ? 1 : 0).replace('.', ',')}%`);

/** `2026-11-05` → «5 нояб.» */
const dm = new Intl.DateTimeFormat('ru-RU', { day: 'numeric', month: 'short' });
export const shortDate = (iso) => (iso ? dm.format(new Date(iso + (iso.length === 10 ? 'T12:00:00Z' : ''))).replace('.', '') : '—');

/** Google's indexing states: `[title, what it means and what to do, kind]`. */
const COVERAGE = [
	['submitted and indexed', 'В индексе', '', 'ok'],
	['indexed, not submitted in sitemap', 'В индексе, но нет в карте сайта', 'Страница в поиске, но её нет в sitemap.xml: добавьте её туда, чтобы Google быстрее замечал изменения.', 'ok'],
	[
		'crawled - currently not indexed',
		'Просканирована, но не в индексе',
		'Google открыл страницу и решил её пока не показывать. Чаще всего в ней мало своего текста или она слишком похожа на другие. Сделайте текст полезнее и непохожим на соседние страницы, поставьте на неё ссылки с важных страниц.',
		'warn'
	],
	[
		'discovered - currently not indexed',
		'Найдена, но ещё не просканирована',
		'Google знает адрес, но пока до него не дошёл: так бывает у новых сайтов и страниц, на которые мало ссылок. Поставьте ссылки с главной и популярных страниц; со временем пройдёт.',
		'warn'
	],
	[
		'duplicate, google chose different canonical than user',
		'Дубль: Google выбрал другую страницу главной',
		'Google считает страницу копией другой и показывает ту. У языковых версий так бывает, когда текст не переведён или переведён частично. Проверьте перевод и ссылки hreflang.',
		'danger'
	],
	['duplicate without user-selected canonical', 'Дубль без канонического адреса', 'У страницы нет rel=canonical, и Google нашёл её копию. Укажите канонический адрес.', 'danger'],
	['duplicate, submitted url not selected as canonical', 'Дубль: адрес из карты сайта не выбран главным', 'Google выбрал главной другую страницу. Проверьте канонические адреса и перевод.', 'danger'],
	['alternate page with proper canonical tag', 'Альтернативная страница с верным каноническим адресом', 'Это нормально: страница указывает на главную версию.', 'ok'],
	['page with redirect', 'Перенаправление', 'Адрес перенаправляет на другой: в карте сайта должны быть конечные адреса.', ''],
	['not found (404)', 'Не найдена (404)', 'Страница отвечает 404: верните её или уберите ссылки и адрес из карты сайта.', 'danger'],
	['soft 404', 'Ложная 404', 'Google считает страницу пустой или ошибочной, хотя она отвечает 200. Добавьте содержимое или верните 404.', 'danger'],
	["excluded by 'noindex' tag", 'Закрыта от индекса (noindex)', 'На странице стоит noindex. Если она нужна в поиске — уберите его.', 'warn'],
	['blocked by robots.txt', 'Закрыта в robots.txt', 'robots.txt запрещает Google открывать страницу.', 'warn'],
	['server error (5xx)', 'Ошибка сервера (5xx)', 'Сервер ответил ошибкой, когда Google пришёл. Проверьте журнал сервера.', 'danger'],
	['redirect error', 'Ошибка перенаправления', 'Цепочка перенаправлений слишком длинная или зациклена.', 'danger'],
	['blocked due to unauthorized request (401)', 'Требует входа (401)', '', 'danger'],
	['blocked due to access forbidden (403)', 'Доступ запрещён (403)', '', 'danger'],
	['inspection_error', 'Google не смог проверить страницу', 'Google отказался проверять этот адрес (например, он не входит в ресурс Search Console). Админка спросит снова через неделю.', 'warn'],
	['url is unknown to google', 'Google не знает этот адрес', 'Google ещё не встречал страницу: проверьте, что она есть в карте сайта и на неё есть ссылки.', 'warn']
];

/** A coverage state in Russian: `{ title, help, kind }`. */
export function coverage(state) {
	const s = String(state || '')
		.toLowerCase()
		.replace(/[‘’]/g, "'");
	const hit = COVERAGE.find(([k]) => s === k);
	if (hit) return { title: hit[1], help: hit[2], kind: hit[3] };
	if (s === 'pass') return { title: 'В индексе', help: '', kind: 'ok' };
	if (s === 'neutral') return { title: 'Не в индексе', help: '', kind: 'warn' };
	if (s === 'fail') return { title: 'Ошибка', help: '', kind: 'danger' };
	return { title: state || 'Неизвестно', help: '', kind: '' };
}

export const FIELD = { title: 'Заголовок (title)', description: 'Описание (description)', h1: 'Заголовок H1' };
export const VERDICT = { better: ['Лучше', 'ok'], worse: ['Хуже', 'danger'], same: ['Без заметных изменений', ''], early: ['Рано судить', ''] };
export const REASON = {
	position: 'Упали позиции',
	demand: 'Меньше показов',
	ctr: 'Реже кликают'
};

/** How wide a text is in search results (CJK letters count twice). */
export function width(s) {
	let n = 0;
	for (const ch of s ?? '') {
		const c = ch.codePointAt(0) ?? 0;
		n += (c >= 0x1100 && c <= 0x115f) || (c >= 0x2e80 && c <= 0xa4cf) || (c >= 0xac00 && c <= 0xd7a3) || (c >= 0xf900 && c <= 0xfaff) || (c >= 0xff00 && c <= 0xff60) ? 2 : 1;
	}
	return n;
}
