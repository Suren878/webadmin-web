// The settings of the site being built (its site.config.js), for shared and site code alike.
import SITE from '#site';

export { SITE };

/** A page title with the site name after it, when the whole still fits in search results. */
export const withBrand = (title) => (title.length + SITE.name.length + 3 <= 70 ? `${title} | ${SITE.name}` : title);
