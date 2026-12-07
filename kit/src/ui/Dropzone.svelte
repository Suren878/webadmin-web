<script>
	// Where files are dropped or chosen. `children`: more buttons beside the main one.
	import Icon from './Icon.svelte';
	import { ICONS } from './icons.js';

	/** @type {{ accept: string, multiple?: boolean, title: string, hint: string, button: string, formats: string, onfiles: (files: File[]) => void, children?: import('svelte').Snippet }} */
	let { accept, multiple = false, title, hint, button, formats, onfiles, children } = $props();

	let over = $state(false);
	/** @type {HTMLInputElement} */
	let input;

	function take(list) {
		const files = [...(list ?? [])];
		if (files.length) onfiles(multiple ? files : files.slice(0, 1));
	}
</script>

<div
	class="drop"
	class:over
	role="region"
	aria-label={title}
	ondragenter={(e) => {
		e.preventDefault();
		over = true;
	}}
	ondragover={(e) => {
		e.preventDefault();
		over = true;
	}}
	ondragleave={(e) => {
		if (!e.currentTarget.contains(/** @type {Node} */ (e.relatedTarget))) over = false;
	}}
	ondrop={(e) => {
		e.preventDefault();
		over = false;
		take(e.dataTransfer?.files);
	}}
>
	<div class="drop-icon"><Icon d={ICONS.upload} size={34} stroke={2} color="#fff" /></div>
	<div class="drop-title">{title}</div>
	<div class="muted">{hint}</div>
	<div class="row drop-buttons">
		<button type="button" class="btn btn-primary btn-big" onclick={() => input.click()}>{button}</button>
		{@render children?.()}
	</div>
	<div class="muted drop-formats">{formats}</div>
	<input
		bind:this={input}
		type="file"
		{accept}
		{multiple}
		hidden
		onchange={(e) => {
			take(e.currentTarget.files);
			e.currentTarget.value = '';
		}}
	/>
</div>
