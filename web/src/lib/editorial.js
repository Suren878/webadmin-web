import { api } from './api.js';

export const planPath = (site) => `/editorial/${site.serverId}/${encodeURIComponent(site.id)}`;

export async function readIdea(site, id, signal) {
	if (!/^[\w-]+$/.test(id)) throw new Error('Неверный адрес темы.');
	const idea = await api(`${planPath(site)}/draft/${id}`, { signal });
	if (!idea?.title || !Number.isInteger(idea.revision) || !idea.date) throw new Error('Не удалось загрузить задание.');
	return idea;
}

// The site has already created the draft. Only the decision may be retried.
export async function linkDraft(site, id, idea, article) {
	const link = ({ revision, date, reason }) => api(planPath(site), {
		method: 'POST', body: { id, revision, date, reason: reason ?? '', status: 'drafted', article }
	});
	try {
		await link(idea);
	} catch (e) {
		if (e.status !== 409) throw e;
		await link(await readIdea(site, id));
	}
}
