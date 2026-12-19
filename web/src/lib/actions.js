// What each site counts as its actions: the goal, the funnel's steps and their names. A site
// says it itself — in its entry of `/admin/api/sites` (`stats`, or `manifest.stats`):
//
//   { "goal": "save_initiated",
//     "funnel": ["files_selected", "clean_started", "save_initiated"],
//     "events": { "files_selected": { "ru": "Выбрали файлы", "en": "Files selected" }, … } }
//
// and its reports (`/admin/api/stats`) may carry `labels` of the same shape as `events`. A site
// that says nothing is the older kind: the goal is "download" and the steps are the ones its
// report lists (file → tool_run → download). Every screen takes the goal from here, so a new
// site needs no change in the page.
import { saved } from './saved.js';
import { EVENT } from './format.js';

/** the site's own word on its actions, wherever its server puts it */
const own = (site) => site?.raw?.stats ?? site?.manifest?.stats ?? null;

/** the goal the site names as its main one ('' when it names none) */
export const siteGoal = (site) => (typeof own(site)?.goal === 'string' ? own(site).goal : '');

/** what a person chose for this site in this browser ('' when nothing) */
export const chosenGoal = (site) => saved.get('goal:' + site.key) || '';

/**
 * The goal to ask a site's report for: the person's choice, else the site's own; '' leaves it
 * to the site's server (an older one counts "download"), and the report says which it used.
 */
export const goalParam = (site) => chosenGoal(site) || siteGoal(site);

/** the goal a report was made for: what was asked, else what the server says it used */
export const goalOf = (site, report) => goalParam(site) || report?.goal || 'download';

/** remembers a person's choice for the site; the site's own goal chosen again is no choice */
export function chooseGoal(site, goal) {
	if (!goal || goal === siteGoal(site)) saved.remove('goal:' + site.key);
	else saved.set('goal:' + site.key, goal);
}

/** `goal` into the query of a report, when there is one to ask for */
export function withGoal(params, site) {
	const g = goalParam(site);
	if (g) params.set('goal', g);
	return params;
}

const text = (v) => (typeof v === 'string' ? v : v && typeof v === 'object' ? v.ru || v.en || Object.values(v).find((x) => typeof x === 'string') : '') || '';

/**
 * An action's name: as the report gives it, else as the site does, else the admin's own word
 * for the common ones, else its id.
 * @param {any} site @param {string} id @param {any} [report]
 */
export function actionName(site, id, report) {
	return text(report?.labels?.[id]) || text(own(site)?.events?.[id]) || EVENT[id] || id;
}

/** the steps of a site that says nothing: their detail is the tool they happened in */
const TOOL_STEPS = ['file', 'tool_run', 'download'];

/**
 * Whether an action's detail is a tool (`word-online`, or `word-online:pdf` with a format): the
 * funnel's steps are — the site's own, the report's, else the common ones.
 * @param {any} site @param {string} id @param {any} [report]
 */
export function isToolStep(site, id, report) {
	const s = own(site);
	const steps = s ? (Array.isArray(s.funnel) ? s.funnel : []) : TOOL_STEPS;
	return steps.includes(id) || !!report?.funnel?.steps?.includes(id);
}

/** names of the common steps short enough for a table's column */
const SHORT = { file: 'Файл', tool_run: 'Запуск', download: 'Скачали' };
const FUNNEL = { file: 'Выбрали файл', tool_run: 'Запустили', download: 'Скачали' };

/**
 * The funnel's steps after "came", in the order the report counts them (`funnel.steps`), with
 * their names; a step the site never saw is left out.
 * @returns {{ i: number, id: string, name: string, short: string }[]}
 */
export function funnelSteps(site, report) {
	const f = report?.funnel;
	const named = (id) => text(report?.labels?.[id]) || text(own(site)?.events?.[id]);
	return (f?.steps ?? [])
		.map((id, k) => ({ i: k + 1, id, name: named(id) || FUNNEL[id] || EVENT[id] || id, short: named(id) || SHORT[id] || EVENT[id] || id, seen: f.seen?.[k] !== false }))
		.filter((s) => s.seen);
}

/** the goals a person may choose from: the site's own, the common ones, what the report saw */
export function goalChoices(site, report) {
	const s = own(site);
	return [...new Set([siteGoal(site), ...(s?.funnel ?? []), goalOf(site, report), ...(report?.funnel?.steps ?? []), ...(report?.events ?? []).map((e) => e.name), ...(s ? [] : ['download', 'tool_run'])].filter(Boolean))];
}
