// Periods for the visits page, in the reader's own time zone.

export const PERIODS = [
	{ id: 'today', label: 'Сегодня' },
	{ id: 'yesterday', label: 'Вчера' },
	{ id: '7d', label: '7 дней' },
	{ id: '30d', label: '30 дней' },
	{ id: '90d', label: '3 месяца' },
	{ id: '12m', label: 'Год' }
];

/** Minutes east of UTC, as the server wants it. */
export const tz = () => -new Date().getTimezoneOffset();

/**
 * The reader's time zone for a visits report: its name (`Europe/Berlin`), so that days stay
 * theirs across summer time, and the offset now, which an older site server reads instead.
 */
export function timeZone() {
	let zone = '';
	try {
		zone = Intl.DateTimeFormat().resolvedOptions().timeZone || '';
	} catch {
		/* an old browser: the offset only */
	}
	return zone ? { tz: String(tz()), zone } : { tz: String(tz()) };
}

/**
 * The period and the one it is compared with: `prevFrom` is where that one starts (as long as
 * this one); for a period that runs until now, the same hours of the period before — "today
 * until 10:00" against yesterday until 10:00, not against yesterday's last ten hours.
 * @param {string} id
 * @returns {{ from: number, to: number, step: 'hour' | 'day' | 'month', live: boolean, compare: string, prevFrom?: number }}
 */
export function range(id, now = new Date()) {
	const r = period(id, now);
	if (r.before == null) return r;
	const { before, ...rest } = r;
	// never past `from` (a day of 23 hours when the clocks go forward)
	return { ...rest, prevFrom: Math.min(before, rest.from - (rest.to - rest.from)) };
}

/** @returns {{ from: number, to: number, step: 'hour' | 'day' | 'month', live: boolean, compare: string, before?: number }} */
function period(id, now) {
	const midnight = new Date(now);
	midnight.setHours(0, 0, 0, 0);
	const daysBack = (n) => {
		const d = new Date(midnight);
		d.setDate(d.getDate() - n);
		return d;
	};
	const s = (d) => Math.floor(d.getTime() / 1000);
	const end = s(now) + 60;
	switch (id) {
		case 'today':
			return { from: s(midnight), to: end, step: 'hour', live: true, compare: 'вчера', before: s(daysBack(1)) };
		case 'yesterday':
			return { from: s(daysBack(1)), to: s(midnight), step: 'hour', live: false, compare: 'позавчера' };
		case '30d':
			return { from: s(daysBack(29)), to: end, step: 'day', live: true, compare: 'прошлые 30 дней', before: s(daysBack(59)) };
		case '90d':
			return { from: s(daysBack(89)), to: end, step: 'day', live: true, compare: 'прошлые 3 месяца', before: s(daysBack(179)) };
		case '12m': {
			const d = new Date(midnight);
			d.setDate(1);
			d.setMonth(d.getMonth() - 11);
			const b = new Date(d);
			b.setMonth(b.getMonth() - 12);
			return { from: s(d), to: end, step: 'month', live: true, compare: 'прошлый год', before: s(b) };
		}
		default:
			return { from: s(daysBack(6)), to: end, step: 'day', live: true, compare: 'прошлые 7 дней', before: s(daysBack(13)) };
	}
}

const hour = new Intl.DateTimeFormat('ru-RU', { hour: '2-digit', minute: '2-digit' });
const day = new Intl.DateTimeFormat('ru-RU', { day: 'numeric', month: 'short' });
const dayLong = new Intl.DateTimeFormat('ru-RU', { weekday: 'short', day: 'numeric', month: 'long' });
const month = new Intl.DateTimeFormat('ru-RU', { month: 'short' });
const monthLong = new Intl.DateTimeFormat('ru-RU', { month: 'long', year: 'numeric' });

/** An axis label and a tooltip title for a bucket starting at `t` (unix seconds). */
export function bucketLabel(t, step, long = false) {
	const d = new Date(t * 1000);
	if (step === 'hour') return long ? `${dayLong.format(d)}, ${hour.format(d)}` : hour.format(d);
	if (step === 'month') return long ? monthLong.format(d) : month.format(d).replace('.', '');
	return long ? dayLong.format(d) : day.format(d).replace('.', '');
}
