// Stroke icons (24×24) the shared parts use; a site adds its own: { ...ICONS, mine: '…' }.
export const ICONS = {
	check: 'M5 12.5l4.5 4.5L19 7.5',
	lock: 'M7 11h10v9H7z M9 11V8a3 3 0 0 1 6 0v3',
	upload: 'M12 16V4 M7 9l5-5 5 5 M5 15v4a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-4',
	download: 'M12 4v12 M7 11l5 5 5-5 M5 20h14',
	globe: 'M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0z M3 12h18 M12 3c2.5 2.7 3.8 5.7 3.8 9s-1.3 6.3-3.8 9 M12 3c-2.5 2.7-3.8 5.7-3.8 9s1.3 6.3 3.8 9',
	chevronDown: 'M6 9l6 6 6-6',
	arrow: 'M5 12h14 M13 6l6 6-6 6',
	plus: 'M12 5v14 M5 12h14',
	close: 'M6 6l12 12 M18 6L6 18',
	search: 'M11 18a7 7 0 1 0 0-14a7 7 0 0 0 0 14z M20 20l-4-4',
	sun: 'M12 16a4 4 0 1 0 0-8a4 4 0 0 0 0 8z M12 2v2 M12 20v2 M4.9 4.9l1.4 1.4 M17.7 17.7l1.4 1.4 M2 12h2 M20 12h2 M4.9 19.1l1.4-1.4 M17.7 6.3l1.4-1.4',
	moon: 'M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z',
	cpu: 'M7 7h10v10H7z M10 3v4 M14 3v4 M10 17v4 M14 17v4 M3 10h4 M3 14h4 M17 10h4 M17 14h4',
	code: 'M8 8l-4 4 4 4 M16 8l4 4-4 4 M13.5 5l-3 14',
	offline: 'M3 3l18 18 M8.5 16.5a5 5 0 0 1 7 0 M5 12.5a10 10 0 0 1 4.2-2.4 M19 12.5a10 10 0 0 0-2.7-1.9 M12 20h.01',
	doc: 'M7 3h7l5 5v13H7z M14 3v5h5 M10 12h6 M10 16h4',
	calendar: 'M5 6h14v14H5z M5 10h14 M9 3.5v4 M15 3.5v4',
	clock: 'M21 12a9 9 0 1 1-18 0a9 9 0 0 1 18 0z M12 7.5V12l3 2',
	user: 'M12 12a4 4 0 1 0 0-8a4 4 0 0 0 0 8z M4.5 20.5a7.5 7.5 0 0 1 15 0',
	sparkles: 'M10 3l1.6 4.8L16.5 9.5l-4.9 1.7L10 16l-1.6-4.8L3.5 9.5l4.9-1.7z M18 14l.8 2.2L21 17l-2.2.8L18 20l-.8-2.2L15 17l2.2-.8z'
};

/** An icon as HTML, for the pages built as strings (the article shells). */
export const iconHtml = (d, size = 22, stroke = 1.8) =>
	`<svg aria-hidden="true" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="${stroke}" stroke-linecap="round" stroke-linejoin="round"><path d="${d}" /></svg>`;
