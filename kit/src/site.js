// The settings of the site being built (its site.config.js), for shared and site code alike.
import SITE from '#site';
import { TITLE_MAX } from './seo-lint.js';

export { SITE, TITLE_MAX };

/** A page title with the site name after it, when the whole still fits in search results. */
export const withBrand = (title) => (title.length + SITE.name.length + 3 <= TITLE_MAX ? `${title} | ${SITE.name}` : title);

/** The site's type of articles (the one in the admin's "articles" section), with its id; null when it has none. */
export function articleType() {
	const e = Object.entries(SITE.types ?? {}).find(([, t]) => t.section === 'articles');
	return e ? { id: e[0], ...e[1] } : null;
}

/**
 * The picture shared links show for a page in `lang` (1200×630, absolute URL): the site's
 * `ogImage` ('/og.jpg', or '/og/{lang}.png' for one per language); null when it has none.
 */
export const ogImage = (lang) => (SITE.ogImage ? `${SITE.origin}${SITE.ogImage.replace('{lang}', lang)}` : null);

/**
 * The person who writes the site's articles: `author` in its site.config.js, a name alone or
 * `{ name, url, description, image, sameAs }` — `url` their page (`https://…`, or one the site
 * builds, `/about/`: the byline links to it, so a missing one fails the build like any broken link),
 * `description` who they are (one text, or `{ en, ru, … }`), `image` their photo, `sameAs` their
 * profiles elsewhere. The article pages show the name under the title, and their structured data
 * name the person as the author instead of the site; `reviewer`, of the same shape, is who checks
 * the texts (`reviewedBy`). Null when the site names no one: the site is the author.
 * @param {'author' | 'reviewer'} [role]
 * @returns {{ name: string, url: string } | null}
 */
export function person(role = 'author') {
	const p = SITE[role];
	const name = String((typeof p === 'string' ? p : p?.name) ?? '').trim();
	if (!name) return null;
	const url = String((typeof p === 'object' && p?.url) || '').trim();
	return { name, url: /^(\/(?!\/)|https?:\/\/)/.test(url) ? url : '' };
}
