// Keyboard help: a dialog keeps Tab inside itself and gives the focus back when it closes.

/** `use:trap` on a dialog. */
export function trap(node) {
	const before = /** @type {HTMLElement | null} */ (document.activeElement);
	const key = (e) => {
		if (e.key !== 'Tab') return;
		const list = [...node.querySelectorAll('button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])')].filter((el) => !el.disabled && el.offsetParent !== null);
		if (!list.length) return;
		const [first, last] = [list[0], list[list.length - 1]];
		if (e.shiftKey && document.activeElement === first) {
			e.preventDefault();
			last.focus();
		} else if (!e.shiftKey && document.activeElement === last) {
			e.preventDefault();
			first.focus();
		}
	};
	node.addEventListener('keydown', key);
	return {
		destroy() {
			node.removeEventListener('keydown', key);
			if (before?.isConnected) before.focus();
		}
	};
}
