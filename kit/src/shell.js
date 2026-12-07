// Shell pages: a site prerenders, per language, one article page and one article list page whose
// changing parts are tokens; the Rust server fills them for every article (articles live in SQLite).
//   @@name@@                 the value, HTML-escaped (text or attribute)
//   <!--@@name@@-->          the value as HTML
//   <!--@@if:name-->…<!--@@end:name-->      kept when the value is not empty
//   <!--@@each:list-->…<!--@@end:list-->    repeated per item; inside, @@list.field@@
//   <!--@@cut:name-->…<!--@@end:name-->     taken out and placed by the server (the tool slot)
// Tokens sit inside {@html} blocks: Svelte keeps whatever the server put there when it hydrates.

export const val = (name) => `@@${name}@@`;
export const raw = (name) => `<!--@@${name}@@-->`;
export const when = (name, html) => `<!--@@if:${name}-->${html}<!--@@end:${name}-->`;
export const each = (name, html) => `<!--@@each:${name}-->${html}<!--@@end:${name}-->`;
export const cut = (name, html) => `<!--@@cut:${name}-->${html}<!--@@end:${name}-->`;

export const esc = (s) => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/** A message as HTML with one placeholder filled with HTML: tHtml(t('guides.updated'), 'date', '<time …>'). */
export const fillHtml = (message, name, html) => esc(message).replaceAll(`{${name}}`, html);

/**
 * After a filled shell has loaded: dates shown in the reader's language and every tool slot
 * (`[data-tool]`) handed to the site, which mounts its tool there.
 */
export function enhanceShell(root, { lang, mountTool }) {
	// dates are days ('2026-11-14' is midnight UTC): shown in UTC, so no time zone moves them a day back
	const fmt = new Intl.DateTimeFormat(lang, { dateStyle: 'long', timeZone: 'UTC' });
	for (const el of root.querySelectorAll('time[data-format]')) {
		const d = new Date(/** @type {HTMLTimeElement} */ (el).dateTime);
		if (!Number.isNaN(d.getTime())) el.textContent = fmt.format(d);
	}
	for (const el of root.querySelectorAll('[data-tool]')) {
		const id = /** @type {HTMLElement} */ (el).dataset.tool;
		if (id) mountTool(el, id);
	}
}
