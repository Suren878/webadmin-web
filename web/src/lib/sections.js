// A site's sections, in the menu's order: the menu, the addresses (/<section>/<server>/<site>),
// the crumbs, the project switcher and the search all take them from here. `icon` is a key of
// the icons in components/Icon.svelte.

export const SECTIONS = [
	{ id: 'traffic', label: 'Посещаемость', icon: 'chart' },
	{ id: 'retention', label: 'Удержание', icon: 'repeat' },
	{ id: 'articles', label: 'Статьи', icon: 'doc' },
	{ id: 'seo', label: 'Поиск Google', icon: 'growth' },
	{ id: 'editorial', label: 'План работ', icon: 'calendar' },
	{ id: 'ai', label: 'ИИ-ассистенты', icon: 'spark' },
	{ id: 'helper', label: 'Помощник', icon: 'edit' },
	{ id: 'audit', label: 'Аудит', icon: 'check' }
];

export const SECTION_IDS = SECTIONS.map((s) => s.id);

/** a section's name ('' for one that is not a site's) */
export const sectionName = (id) => SECTIONS.find((s) => s.id === id)?.label ?? '';

/** SEO's tabs that became sections: an old address (/seo/1/tools?tab=ai) leads to the new one */
export const MOVED_TABS = ['ai', 'helper', 'audit'];
