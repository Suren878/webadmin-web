// Numbers, times and words the Russian way.

const nf = new Intl.NumberFormat('ru-RU');
const cf = new Intl.NumberFormat('ru-RU', { notation: 'compact', maximumFractionDigits: 1 });

export const num = (n) => (n == null ? '—' : nf.format(n));
export const compact = (n) => (n == null ? '—' : n < 10000 ? nf.format(n) : cf.format(n));
export const pct = (x, digits = 0) => (x == null ? '—' : `${(x * 100).toFixed(digits).replace('.', ',')}%`);

/** 0 → «0 с», 65 → «1 мин 5 с», 3700 → «1 ч 1 мин» */
export function dur(s) {
	if (s == null) return '—';
	s = Math.round(s);
	if (s < 60) return `${s} с`;
	const m = Math.floor(s / 60);
	if (m < 60) return `${m} мин ${s % 60} с`;
	return `${Math.floor(m / 60)} ч ${m % 60} мин`;
}

/** For tables: 45 → «45 с», 135 → «2:15», 3700 → «1:01:40» */
export function durShort(s) {
	if (s == null) return '—';
	s = Math.round(s);
	if (s < 60) return `${s} с`;
	const m = Math.floor(s / 60);
	const ss = String(s % 60).padStart(2, '0');
	if (m < 60) return `${m}:${ss}`;
	return `${Math.floor(m / 60)}:${String(m % 60).padStart(2, '0')}:${ss}`;
}

/**
 * The change from `prev` to `cur`: text and whether it is good. `inverse`: less is better.
 * `points`: the two are shares (0.42 for 42%), and the change is their difference in percentage
 * points («+3,5 п.п.»), not how many percent one is of the other.
 */
export function delta(cur, prev, inverse = false, points = false) {
	if (cur == null || prev == null || (!points && prev === 0)) return null;
	const d = points ? cur - prev : (cur - prev) / prev;
	if (!isFinite(d)) return null;
	const a = Math.abs(d * 100);
	const shown = a >= 10 ? String(Math.round(a)) : a.toFixed(1).replace('.', ',');
	const unit = points ? ' п.п.' : '%';
	// a change too small to show is no change: «0%», not «−0,0%»
	if (shown === '0,0') return { text: `0${unit}`, good: 'flat' };
	const up = d > 0;
	const good = !points && Math.abs(d) < 0.005 ? 'flat' : up !== inverse ? 'up' : 'down';
	return { text: `${up ? '+' : '−'}${shown}${unit}`, good };
}

/** «1 статья», «2 статьи», «5 статей» */
export function plural(n, one, few, many) {
	const a = Math.abs(n) % 100;
	const b = a % 10;
	if (a > 10 && a < 20) return many;
	if (b > 1 && b < 5) return few;
	if (b === 1) return one;
	return many;
}

const df = new Intl.DateTimeFormat('ru-RU', { day: 'numeric', month: 'short', year: 'numeric' });
const dtf = new Intl.DateTimeFormat('ru-RU', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });

export const date = (iso) => (iso ? df.format(new Date(iso)) : '—');
export const dateTime = (iso) => (iso ? dtf.format(new Date(iso)) : '—');

/** «только что», «5 мин назад», «вчера», «3 дн. назад», then the date */
export function ago(iso) {
	if (!iso) return '—';
	const s = (Date.now() - new Date(iso).getTime()) / 1000;
	if (s < 60) return 'только что';
	if (s < 3600) return `${Math.floor(s / 60)} мин назад`;
	if (s < 86400) return `${Math.floor(s / 3600)} ч назад`;
	if (s < 172800) return 'вчера';
	if (s < 7 * 86400) return `${Math.floor(s / 86400)} дн. назад`;
	return date(iso);
}

const regions = (() => {
	try {
		return new Intl.DisplayNames(['ru'], { type: 'region' });
	} catch {
		return null;
	}
})();

export function country(code) {
	if (!code) return 'Неизвестно';
	try {
		return regions?.of(code) ?? code;
	} catch {
		return code;
	}
}

export function flag(code) {
	if (!code || code.length !== 2) return '🌐';
	return String.fromCodePoint(...[...code.toUpperCase()].map((c) => 0x1f1a5 + c.charCodeAt(0)));
}

const langNames = (() => {
	try {
		return new Intl.DisplayNames(['ru'], { type: 'language' });
	} catch {
		return null;
	}
})();

/** A language code in Russian: ru → «русский». */
export function langName(code) {
	if (!code) return '—';
	try {
		const n = langNames?.of(code);
		return n ? n[0].toUpperCase() + n.slice(1) : code;
	} catch {
		return code;
	}
}

export const DEVICE = { desktop: 'Компьютер', phone: 'Телефон', tablet: 'Планшет' };
export const CHANNEL = { direct: 'Прямые заходы', search: 'Поиск', paid: 'Реклама', social: 'Соцсети', ai: 'ИИ-ассистенты', email: 'Почта', referral: 'Ссылки с сайтов' };
export const EVENT = { file: 'Выбрали файл', tool_run: 'Запустили инструмент', download: 'Скачали файл', language: 'Сменили язык', outbound: 'Перешли на другой сайт' };
