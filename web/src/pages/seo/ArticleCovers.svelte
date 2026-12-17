<script>
	import { untrack } from 'svelte';
	import { query } from '../../lib/router.svelte.js';
	import { toast } from '../../lib/state.svelte.js';
	import { ALT_MAX, IMAGE_BYTES_MAX, COVER_WIDTH_MIN } from '../../../../kit/src/seo-lint.js';

	let { plan } = $props();
	const host = $derived(new URL(plan.origin).hostname.replace(/^www\./,''));
	const ideas = $derived(plan.tasks.filter(t=>t.action==='write'));
	const pages = $derived((plan.insights?.map?.nodes ?? []).filter(n=>n.title));
	const palettes = [
		['Глубокий синий','#101e41','#ffffff','#76e5de'],
		['Бумага','#f3eee6','#2b2432','#d34c2d'],
		['Хвоя','#103e38','#f4fbd9','#cbec73'],
		['Лаванда','#ebe5fd','#241948','#7552c7']
	];
	const layouts = ['Документы','Орбиты','Связи'];
	const width=Math.max(COVER_WIDTH_MIN,1200);
	let canvas=$state();
	let url=$state('');
	let error=$state('');
	let bytes=$state(0);
	let title=$state('');
	let description=$state('');
	let key=$state('');
	let theme=$state(0);
	let layout=$state(0);
	const slug=$derived(title.toLowerCase().replace(/[^a-z0-9]+/g,'-').slice(0,55).replace(/^-|-$/g,'') || 'cover');
	const filename=$derived(slug+'-'+hash(title+theme+layout).toString(36)+'.webp');
	const alt=$derived((description.trim() || title.trim()).replace(/[\[\]\\]/g,'').replace(/\s+/g,' ').trim().slice(0,ALT_MAX));
	const markdown=$derived('!['+alt+'](/images/'+filename+')');
	function hash(text){
		let n=0;
		for(const s of text) n=(Math.imul(n,31)+s.codePointAt(0))>>>0;
		return n;
	}
	function select(id){
		key=id;
		title=(ideas.find(t=>t.id===id) ?? pages.find(n=>n.path===id))?.title?.slice(0,160) ?? '';
		description='';
		const pattern=hash(title);
		theme=pattern%palettes.length;
		layout=pattern%layouts.length;
	}
	$effect.pre(()=>{
		// Only navigation sets the initial article. Edits and refreshed plans keep the user's selection.
		const id=query().get('idea');
		untrack(()=>select(ideas.find(t=>t.id===id)?.id ?? ideas[0]?.id ?? pages[0]?.path ?? ''));
	});
	function draw(ctx,text,brand,style,variant){
		const [,bg,ink,accent]=style;
		ctx.fillStyle=bg;
		ctx.fillRect(0,0,width,630);
		ctx.lineWidth=4;
		ctx.lineCap='round';
		function disk(x,y,r,fill){
			ctx.beginPath();ctx.arc(x,y,r,0,Math.PI*2);
			ctx.fillStyle=fill;ctx.fill();
		}
		function box(x,y,w,h,r,fill){
			ctx.beginPath();ctx.roundRect(x,y,w,h,r);
			ctx.fillStyle=fill;ctx.fill();
		}
		box(65,65,13,35,6,accent);
		box(84,74,13,26,6,accent);
		ctx.fillStyle=ink;
		ctx.font='bold 30px sans-serif';
		ctx.fillText(brand,115,94,550);
		const lines=[];
		let size=68;
		for(;size>=24;size-=2){
			lines.length=0;
			ctx.font='bold '+size+'px sans-serif';
			let line='';
			for(const word of text.split(/\s+/)){
				const test=line?line+' '+word:word;
				if(ctx.measureText(test).width<=625){line=test;continue}
				if(line)lines.push(line);
				line='';
				for(const c of word){
					if(ctx.measureText(line+c).width>625){lines.push(line);line=''}
					line+=c;
				}
			}
			if(line)lines.push(line);
			if(lines.length*size*1.14<=392)break;
		}
		lines.forEach((s,i)=>ctx.fillText(s,63,343+size*.35+(i-(lines.length-1)/2)*size*1.14,625));
		box(65,555,122,7,3,accent);
		ctx.save();
		ctx.translate(930,315);
		for(let y=-10;y<=10;y++)for(let x=-7;x<=7;x++)disk(x*30,y*30,2,ink+'30');
		ctx.strokeStyle=accent;
		if(variant===0){
			ctx.rotate(-.25);
			box(-143,-151,244,308,22,accent);
			ctx.rotate(.38);
			box(-106,-160,246,308,22,bg);
			box(-96,-151,226,290,15,ink);
			box(-67,-110,65,55,9,accent);
			for(let i=0;i<5;i++)box(-67,-22+i*28,i===4?106:164,9,5,bg);
		}else if(variant===1){
			disk(0,0,104,accent);
			for(let i=0;i<4;i++){
				ctx.beginPath();ctx.ellipse(0,0,192,105,i*Math.PI/4,0,Math.PI*2);ctx.strokeStyle=ink;ctx.stroke();
			}
			disk(-136,-136,16,ink);disk(0,191,12,accent);
		}else{
			for(let i=0;i<6;i++){
				ctx.rotate(Math.PI/3);
				box(-3,0,6,158,3,ink);
				disk(0,161,39,bg);disk(0,161,33,i%2?ink:accent);
			}
			disk(0,0,84,bg);disk(0,0,72,accent);disk(0,0,26,bg);
		}
		ctx.restore();
	}
	$effect(()=>{
		const target=canvas;
		if(!target)return;
		const text=title.trim();
		draw(target.getContext('2d'),text,host,palettes[theme],layout);
		url='';error='';bytes=0;
		if(!text)return;
		let disposed=false, objectUrl='';
		target.toBlob(blob=>{
			if(disposed)return;
			if(blob?.type!=='image/webp'){error='Для экспорта WebP откройте страницу в Chrome или Firefox.';return}
			if(blob.size>IMAGE_BYTES_MAX){error='Изображение слишком большое. Попробуйте другой макет.';return}
			bytes=blob.size;
			url=objectUrl=URL.createObjectURL(blob);
		},'image/webp',.9);
		return ()=>{disposed=true;if(objectUrl)URL.revokeObjectURL(objectUrl)};
	});
	async function copy(){
		try{await navigator.clipboard.writeText(markdown);toast('Разметка скопирована')}
		catch{toast('Выделите и скопируйте разметку вручную','error')}
	}
</script>

<section class="panel">
	<div class="panel-head"><h2>Обложка статьи</h2><span class="muted">{width} × 630 · WebP</span></div>
	<div class="panel-body grid">
		<div class="stack">
			<label class="field"><span class="label">Тема или статья</span>
				<select class="select" value={key} onchange={e=>select(e.currentTarget.value)}>
					<option value="">Свой заголовок</option>
					<optgroup label="Редакционный план">{#each ideas as t}<option value={t.id}>{t.title}</option>{/each}</optgroup>
					<optgroup label="Опубликованные статьи">{#each pages as p}<option value={p.path}>{p.title}</option>{/each}</optgroup>
				</select>
			</label>
			<label class="field"><span class="label">Надпись</span><textarea rows="4" class="textarea" bind:value={title} maxlength="160"></textarea></label>
			<label class="field"><span class="label">Макет</span>
				<select class="select" bind:value={layout}>{#each layouts as label,i}<option value={i}>{label}</option>{/each}</select>
			</label>
			<div class="swatches">
				{#each palettes as [name,bg,ink,accent],i}
					<button title={name} aria-label={name} aria-pressed={i===theme} onclick={()=>theme=i} style:background={bg} style:color={ink}>
						<span style:background={accent}></span>Aa
					</button>
				{/each}
			</div>
			<label class="field"><span class="label">Описание изображения</span>
				<input class="input" placeholder="По умолчанию — надпись" bind:value={description} maxlength={ALT_MAX}/>
			</label>
		</div>
		<div class="stack">
			<canvas bind:this={canvas} {width} height="630" aria-label="Предпросмотр обложки"></canvas>
			{#if error}<div class="error-box">{error}</div>{/if}
			{#if url}
				<div class="line"><a class="btn primary" href={url} download={filename}>Скачать WebP · {Math.ceil(bytes/1024)} КБ</a>
					<button class="btn" disabled={!alt} onclick={copy}>Скопировать Markdown</button>
				</div>
				<code>{markdown}</code>
			{/if}
			<div class="muted">Обложка создаётся в браузере. Положите файл в каталог сайта <code>static/images/</code> и вставьте разметку в редактор статьи. Проверьте описание перед публикацией.</div>
		</div>
	</div>
</section>
<style>
	.panel {container-type:inline-size}
	.grid {display:grid;grid-template-columns:minmax(0,1fr) minmax(0,2fr);gap:24px;font-size:13px}
	.stack {display:flex;flex-direction:column;gap:14px;min-width:0}
	.field {grid-template-columns:minmax(0,1fr);overflow:clip}
	.field,.select,.input,.textarea {max-width:100%;min-width:0}
	canvas {width:100%;height:auto;border-radius:12px}
	.line,.swatches {display:flex;align-items:center;gap:10px;flex-wrap:wrap}
	.swatches button {padding:8px 10px;border-radius:8px;font-weight:650;border:1px solid var(--hairline)}
	.swatches span {display:inline-block;width:10px;height:10px;margin-right:5px;border-radius:50%}
	.swatches button[aria-pressed=true] {outline:2px solid var(--accent);outline-offset:2px}
	code {overflow-wrap:anywhere;user-select:all}
	.stack > code {display:block;border-radius:9px;padding:12px;background:var(--card-2)}
	@container (max-width:780px){.grid {grid-template-columns:minmax(0,1fr)}}
</style>
