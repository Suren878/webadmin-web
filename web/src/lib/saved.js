// What the admin remembers in this browser (the theme, the open project, the menu's width…).
// Its keys start with `webadmin:`: under a site's domain (tools.example.com/webadmin) the site keeps its
// own keys, its theme among them, in the same storage. A browser that keeps nothing still works.
const P = 'webadmin:';

export const saved = {
	/** @param {string} k */
	get(k) {
		try {
			return localStorage.getItem(P + k);
		} catch {
			return null;
		}
	},
	/** @param {string} k @param {string} v */
	set(k, v) {
		try {
			localStorage.setItem(P + k, v);
		} catch {
			// private mode, storage full: forgotten next time
		}
	},
	/** @param {string} k */
	remove(k) {
		try {
			localStorage.removeItem(P + k);
		} catch {
			// as above
		}
	}
};
