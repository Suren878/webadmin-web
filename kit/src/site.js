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
