// What a site's funnel says, in words a site owner can act on: how many visits reach the goal and
// how that changed, where most people leave, and which entry pages, languages, sources and
// devices do notably worse or better than the rest of the site, with what that costs.
//
// A difference is named only when it is unlikely to be chance (a two-proportion z-test), and
// more strictly when many rows are compared at once, so that among a hundred rows one is not
// flagged only by luck.

/** |z| for one comparison (95 %) */
export const SURE = 1.96;
/** |z| when many rows are compared at once (99.7 %) */
export const SURE_MANY = 3;
/** fewer visits than this in a row (or in the rest of the site) tell nothing */
export const MIN_VISITS = 30;

/** how far apart two shares are, in standard errors (0 when it cannot be told) */
export function z(x1, n1, x2, n2) {
	if (!n1 || !n2) return 0;
	const p = (x1 + x2) / (n1 + n2);
	const se = Math.sqrt(p * (1 - p) * (1 / n1 + 1 / n2));
	return se ? (x1 / n1 - x2 / n2) / se : 0;
}

/** of those at step k − 1, the share that got to step k (`steps[k].i` indexes `n`) */
export const pass = (n, steps, k) => (k > 0 && n[steps[k - 1].i] ? n[steps[k].i] / n[steps[k - 1].i] : 0);

/**
 * The funnel in all: the goal (its last step), how many reach it, where most people leave and how
 * it changed against the period before.
 * @param {number[]} total `[came, step 1, …]`
 * @param {number[] | null | undefined} prev the same for the period before
 * @param {{ i: number, name: string }[]} steps `steps[0]` is "came"
 */
export function summary(total, prev, steps) {
	const last = steps[steps.length - 1];
	const came = total[0] || 0;
	const goals = total[last.i] || 0;
	// where the most people leave
	let leak = null;
	for (let k = 1; k < steps.length; k++) {
		const from = total[steps[k - 1].i] || 0;
		const lost = from - (total[steps[k].i] || 0);
		if (from && (!leak || lost > leak.lost)) leak = { k, lost, from, share: lost / from };
	}
	// of those who began, the step fewest get through
	let hard = null;
	for (let k = 2; k < steps.length; k++) {
		if ((total[steps[k - 1].i] || 0) < MIN_VISITS) continue;
		const p = pass(total, steps, k);
		if (!hard || p < hard.pass) hard = { k, pass: p };
	}
	if (hard && leak && hard.k === leak.k) hard = null;
	// against the period before
	let before = null;
	const changed = [];
	if (prev && prev.length === total.length && prev[0]) {
		before = { came: prev[0], conv: prev[last.i] / prev[0], z: z(goals, came, prev[last.i], prev[0]) };
		for (let k = 1; k < steps.length; k++) {
			const [a, b] = [steps[k - 1].i, steps[k].i];
			if (total[a] < MIN_VISITS || prev[a] < MIN_VISITS) continue;
			const d = z(total[b], total[a], prev[b], prev[a]);
			if (Math.abs(d) >= SURE) changed.push({ k, now: total[b] / total[a], was: prev[b] / prev[a], z: d });
		}
		changed.sort((x, y) => x.z - y.z);
	}
	return { last, came, goals, conv: came ? goals / came : 0, leak, hard, before, changed };
}

/**
 * Rows that reach the goal notably less or more often than the rest of the site.
 * `effect`: the goals a row would have had at the rest's rate, minus those it had — what it costs
 * (above 0) or brings (below 0). `step`: the step where it differs most, when that is sure.
 * @param {{ kind: string, rows: { key: string, n: number[] }[] }[]} slices
 * @param {number[]} total
 * @param {{ i: number, name: string }[]} steps
 */
export function standouts(slices, total, steps) {
	const last = steps[steps.length - 1].i;
	/** @type {any[]} */
	const all = [];
	for (const { kind, rows } of slices) {
		for (const r of rows ?? []) {
			const n = r.n;
			const rest = total.map((t, i) => t - (n[i] || 0));
			if ((n[0] || 0) < MIN_VISITS || rest[0] < MIN_VISITS) continue;
			const d = z(n[last] || 0, n[0], rest[last], rest[0]);
			if (Math.abs(d) < SURE_MANY) continue;
			const rate = (n[last] || 0) / n[0];
			const restRate = rest[last] / rest[0];
			let step = -1;
			let best = 0;
			for (let k = 1; k < steps.length; k++) {
				const [a, b] = [steps[k - 1].i, steps[k].i];
				const s = z(n[b] || 0, n[a] || 0, rest[b], rest[a]);
				if (Math.abs(s) >= SURE && Math.sign(s) === Math.sign(d) && Math.abs(s) > Math.abs(best)) {
					best = s;
					step = k;
				}
			}
			all.push({
				kind,
				key: r.key,
				visits: n[0],
				rate,
				restRate,
				effect: Math.round(n[0] * (restRate - rate)),
				z: d,
				step,
				stepPass: step > 0 ? pass(n, steps, step) : 0,
				restPass: step > 0 ? pass(rest, steps, step) : 0
			});
		}
	}
	return {
		worse: all.filter((o) => o.z < 0 && o.effect >= 1).sort((a, b) => b.effect - a.effect),
		// what works: pages and sources, which can be copied or brought more of (a device or a
		// language doing better is only the other side of another doing worse)
		better: all.filter((o) => o.z > 0 && o.effect <= -1 && (o.kind === 'page' || o.kind === 'source')).sort((a, b) => a.effect - b.effect)
	};
}

/** what to look at for a row that does worse (or better) */
export function advice(o, steps) {
	const step = o.step > 0 ? steps[o.step].name : '';
	if (o.z > 0) {
		if (o.kind === 'source') return 'Отсюда приходят те, кому сайт подходит: такого трафика стоит добавить.';
		if (o.kind === 'page') return 'Удачная страница: посмотрите, что в ней работает, и перенесите это на похожие.';
		return '';
	}
	if (o.kind === 'device')
		return o.key === 'desktop'
			? 'Проверьте инструмент на компьютере: большие файлы, разные браузеры, подсказки.'
			: 'Проверьте инструмент на телефоне: видна ли кнопка, удаётся ли выбрать файл, не слишком ли долго.';
	if (o.kind === 'lang') return 'Проверьте перевод страницы и инструмента на этом языке: понятно ли, что делать.';
	if (o.kind === 'source') return 'Люди отсюда ждут другого: сравните, что обещают ссылка или сниппет, с тем, что на странице.';
	if (o.kind === 'page') {
		if (o.step === 1) return 'Мало кто начинает: виден ли инструмент без прокрутки и понятно ли, что делать?';
		if (step) return `Начинают, но бросают перед шагом «${step}»: проверьте этот шаг на ошибки и задержки.`;
	}
	return '';
}
