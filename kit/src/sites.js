// Public footer links belong to the site being built. An unconfigured site has none.
import { SITE } from './site.js';

/** @type {{ id: string, name: string, url: string }[]} */
export const PLATFORM_SITES = SITE.relatedSites ?? [];
