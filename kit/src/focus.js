// Keyboard focus for full-screen dialogs (the editor, the scanner and the dialogs inside them):
// focus moves in when one opens, Tab stays inside the topmost one, and comes back when it closes.

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"]), [contenteditable="true"]';

/**
 * Svelte action for a dialog's root: takes the focus on open (the element matching `first`, or the
 * dialog itself), gives it back on close.
 */
export function modalFocus(node, first = '') {
	const before = document.activeElement;
	if (!node.hasAttribute('tabindex')) node.setAttribute('tabindex', '-1');
	queueMicrotask(() => {
		if (!node.contains(document.activeElement)) ((first && node.querySelector(first)) || node).focus({ preventScroll: true });
	});
	return {
		destroy() {
			if (before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
		}
	};
}

/** Keydown handler: Tab and Shift+Tab go round the controls of the topmost open dialog. */
export function trapTab(e) {
	if (e.key !== 'Tab') return;
	const top = [...document.querySelectorAll('[aria-modal="true"]')].at(-1);
	if (!top) return;
	const items = [...top.querySelectorAll(FOCUSABLE)].filter((el) => !el.closest('[hidden], [inert]') && el.getClientRects().length);
	if (!items.length) return;
	const first = items[0];
	const last = items.at(-1);
	const at = document.activeElement;
	if (!top.contains(at)) {
		e.preventDefault();
		(e.shiftKey ? last : first).focus();
	} else if (e.shiftKey && (at === first || at === top)) {
		e.preventDefault();
		last.focus();
	} else if (!e.shiftKey && at === last) {
		e.preventDefault();
		first.focus();
	}
}
