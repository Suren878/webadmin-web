// Motion shared by the whole page: the sliding marks of tabs and switches, opening and closing,
// the soft change of theme. Everything is still for people who ask their system for less motion.
import { cubicOut } from 'svelte/easing';

const media = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : null;
export const reduced = () => !!media?.matches;

/** For `transition:slide` of a block that opens and closes. */
export const opening = () => ({ duration: reduced() ? 0 : 220, easing: cubicOut });
/** For blocks that fade in when their data arrives. */
export const appear = () => ({ duration: reduced() ? 0 : 180 });

// ---------------------------------------------------------------- sliding marks
// Every `.tabs` gets a line under its chosen tab and every `.seg` a plate under its chosen
// button; they slide to the new choice instead of jumping. Found and followed by themselves.

const tracked = new Set();
let frame = 0;

function place(el, instant) {
	const mark = el.__mark;
	if (!mark.isConnected) el.prepend(mark);
	const on = el.querySelector(':scope > button.on, :scope > a.on');
	if (!on || !on.offsetWidth) {
		mark.style.opacity = '0';
		return;
	}
	if (instant || mark.style.opacity === '0') mark.style.transition = 'none';
	mark.style.opacity = '1';
	mark.style.width = `${on.offsetWidth}px`;
	mark.style.transform = `translateX(${on.offsetLeft}px)`;
	if (el.classList.contains('seg')) {
		mark.style.top = `${on.offsetTop}px`;
		mark.style.height = `${on.offsetHeight}px`;
	}
	if (mark.style.transition === 'none') {
		// the first place is taken at once, the next ones slide
		mark.getBoundingClientRect();
		requestAnimationFrame(() => (mark.style.transition = ''));
	}
}

const resized = typeof ResizeObserver === 'function' ? new ResizeObserver(() => schedule()) : null;

function attach(el) {
	const mark = document.createElement('span');
	mark.className = el.classList.contains('seg') ? 'mark mark-plate' : 'mark mark-line';
	mark.setAttribute('aria-hidden', 'true');
	el.__mark = mark;
	el.prepend(mark);
	el.classList.add('marked');
	tracked.add(el);
	resized?.observe(el);
	place(el, true);
}

function scan() {
	for (const el of document.querySelectorAll('.tabs, .seg')) if (!el.__mark) attach(el);
	for (const el of tracked) {
		if (!el.isConnected) {
			tracked.delete(el);
			resized?.unobserve(el);
		} else place(el, false);
	}
}

function schedule() {
	if (!frame) frame = requestAnimationFrame(() => ((frame = 0), scan()));
}

const SEL = '.tabs, .seg';
const element = (n) => n.nodeType === 1;
/** whether a change of the page concerns a mark: a class inside a tab bar or a switch, or one added or gone */
function concerns(records) {
	for (const r of records) {
		if (r.type === 'attributes' ? r.target.parentElement?.closest(SEL) || r.target.matches?.(SEL) : false) return true;
		for (const n of r.addedNodes) if (element(n) && (n.matches(SEL) || n.querySelector(SEL) || n.parentElement?.closest(SEL))) return true;
		for (const n of r.removedNodes) if (element(n) && (n.matches(SEL) || n.querySelector(SEL))) return true;
	}
	return false;
}

/** Starts the marks for the whole page (once). */
export function startMarks() {
	new MutationObserver((records) => concerns(records) && schedule()).observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['class'] });
	addEventListener('resize', schedule);
	document.fonts?.ready.then(schedule);
	scan();
}

// ---------------------------------------------------------------- theme

/** Colours change softly for a moment while the theme switches. */
export function softly(change) {
	const root = document.documentElement;
	if (!reduced()) root.classList.add('theming');
	change();
	setTimeout(() => root.classList.remove('theming'), 420);
}
