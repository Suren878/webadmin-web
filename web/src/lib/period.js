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
 * @param {string} id
 * @returns {{ from: number, to: number, step: 'hour' | 'day' | 'month', live: boolean, compare: string }}
 */
export function range(id, now = new Date()) {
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
			return { from: s(midnight), to: end, step: 'hour', live: true, compare: 'вчера' };
		case 'yesterday':
			return { from: s(daysBack(1)), to: s(midnight), step: 'hour', live: false, compare: 'позавчера' };
		case '30d':
			return { from: s(daysBack(29)), to: end, step: 'day', live: true, compare: 'прошлые 30 дней' };
		case '90d':
			return { from: s(daysBack(89)), to: end, step: 'day', live: true, compare: 'прошлые 3 месяца' };
		case '12m': {
			const d = new Date(midnight);
			d.setDate(1);
			d.setMonth(d.getMonth() - 11);
			return { from: s(d), to: end, step: 'month', live: true, compare: 'прошлый год' };
		}
		default:
			return { from: s(daysBack(6)), to: end, step: 'day', live: true, compare: 'прошлые 7 дней' };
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
