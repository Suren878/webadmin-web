// The SEO checks of an article text: the same rules wherever a text is made or changed — the
// article import (`site-articles import`, `check`), the translation check (`site-translate verify`)
// and the admin's editor. Plain JavaScript without imports, so each of them can take it as it is.
//
// An error is something a page must not have (an image without a description, a skipped heading
// level); a warning is something that costs search traffic (a title cut off in results, a main
// phrase missing from the title). `describe()` says each in English or Russian.

/** Characters of a page title search results show whole (CJK letters count twice). */
export const TITLE_MAX = 60;
export const TITLE_MIN = 15;
export const DESCRIPTION_MIN = 50;
export const DESCRIPTION_MAX = 160;
export const H1_MAX = 90;
export const ALT_MAX = 125;
export const WORDS_MIN = 300;
/** Bytes above which an article image slows the page down. */
export const IMAGE_BYTES_MAX = 300 * 1024;
/** Width the first image needs for large previews in Google Discover and shared links. */
export const COVER_WIDTH_MIN = 1200;
/** Share of the words the main phrase may take before the text reads as stuffed. */
export const DENSITY_MAX = 0.03;
/** Words in a row that make one shingle when paragraphs are compared (letters ×2 in scripts without spaces). */
export const SHINGLE = 5;
/** Share of the shorter paragraph's shingles found in another one before the two read as one block said twice. */
export const REPEAT_MIN = 0.5;

const IMAGE_TYPES = ['webp', 'avif', 'jpg', 'jpeg', 'png', 'svg', 'gif'];

/** How wide a text is in search results (CJK letters count twice). */
export function width(s) {
	let n = 0;
	for (const ch of s ?? '') {
		const c = ch.codePointAt(0) ?? 0;
		n += (c >= 0x1100 && c <= 0x115f) || (c >= 0x2e80 && c <= 0xa4cf) || (c >= 0xac00 && c <= 0xd7a3) || (c >= 0xf900 && c <= 0xfaff) || (c >= 0xfe30 && c <= 0xfe4f) || (c >= 0xff00 && c <= 0xff60) || (c >= 0xffe0 && c <= 0xffe6) ? 2 : 1;
	}
	return n;
}

/** Search phrases of a text: one per comma or line, trimmed, each once; the first is the main one. */
export function keywordList(s) {
	const out = [];
	for (const k of String(s ?? '').split(/[,\n;，、]/)) {
		const t = k.replace(/\s+/g, ' ').trim();
		if (t && !out.some((x) => x.toLowerCase() === t.toLowerCase())) out.push(t);
	}
	return out;
}

// scripts written without spaces between words: a phrase is looked for as it is
const UNSPACED = /[฀-๿぀-ヿ㐀-䶿一-鿿豈-﫿]/;
const CJK = /[぀-ヿ㐀-䶿一-鿿豈-﫿\u{20000}-\u{2ffff}]/u;

// a word's combining marks are part of it (Hindi "कंप्रेस" is one word, not three)
const tokens = (s) => (String(s ?? '').toLowerCase().match(/[\p{L}\p{N}][\p{L}\p{M}\p{N}]*/gu) ?? []);

/** Words of a text (a CJK character counts as half a word, as the site server counts). */
export function countWords(s) {
	let n = 0;
	for (const t of tokens(s)) {
		const cjk = [...t].filter((c) => CJK.test(c)).length;
		n += cjk ? cjk / 2 + (t.replace(new RegExp(CJK.source, 'gu'), '').length ? 1 : 0) : 1;
	}
	return n;
}

// a word of a phrase matches the words that start like it, so the other forms of a word count
// too: "сжать" finds "сжатие", "compress" finds "compression", "PDF" finds "PDF를"
const stem = (w) => (w.length <= 4 ? w : w.slice(0, Math.max(4, Math.ceil(w.length * 0.6))));
// little words a phrase may lose in a natural sentence ("for", "для", "pour"): not required
const STOP = new Set(
	('a an the for to of in on at by with from and or how what is are your my ' +
		'для как в во на с со из по и или без что это к о об от ' +
		'de la le les des du en et pour un une au aux el los las del para con y o ' +
		'der die das und für mit von zu im ein eine il lo di da per e do dos em um uma com ' +
		'w z na i dla do ve ile için bir van het een voor met op')
		.split(' ')
);
const significant = (words) => {
	const long = words.filter((w) => w.length > 1 && !STOP.has(w));
	return long.length ? long : words;
};

// a phrase of a script without spaces in its pieces, cut where it has spaces or changes script
// ("PDF 圧縮", "PDF圧縮" → "pdf", "圧縮"): in a sentence a particle comes between them ("PDFを圧縮")
const RUN = new RegExp(`${UNSPACED.source}+|(?:(?!${UNSPACED.source})\\S)+`, 'g');
const pieces = (phrase) => phrase.toLowerCase().match(RUN) ?? [];
const unspaced = (text) => String(text ?? '').toLowerCase().replace(/\s+/g, '');
// at most this many characters between two pieces: a particle or two (を, の, する)
const GAP = 3;

/** Whether `text` has every word of `phrase` (in any order and form). */
export function hasPhrase(text, phrase) {
	if (UNSPACED.test(phrase)) {
		const hay = unspaced(text);
		const want = pieces(phrase);
		return want.length > 0 && want.every((p) => hay.includes(p));
	}
	const have = tokens(text);
	return significant(tokens(phrase)).every((w) => have.some((t) => t.startsWith(stem(w))));
}

/** How many times the phrase stands in the text, its words in order with at most one word between. */
export function phraseCount(text, phrase) {
	if (UNSPACED.test(phrase)) {
		// the pieces in order, each starting at most GAP characters after the one before
		const hay = unspaced(text);
		const want = pieces(phrase);
		if (!want.length) return 0;
		let n = 0;
		for (let i = hay.indexOf(want[0]); i >= 0; ) {
			let end = i + want[0].length;
			const ok = want.slice(1).every((p) => {
				const at = hay.indexOf(p, end);
				if (at < 0 || at - end > GAP) return false;
				end = at + p.length;
				return true;
			});
			if (ok) n++;
			i = hay.indexOf(want[0], ok ? end : i + 1);
		}
		return n;
	}
	const have = tokens(text);
	const want = significant(tokens(phrase)).map(stem);
	if (!want.length) return 0;
	let n = 0;
	for (let i = 0; i < have.length; i++) {
		if (!have[i].startsWith(want[0])) continue;
		let at = i;
		let ok = true;
		for (const w of want.slice(1)) {
			const next = [at + 1, at + 2].find((j) => j < have.length && have[j].startsWith(w));
			if (next === undefined) {
				ok = false;
				break;
			}
			at = next;
		}
		if (ok) {
			n++;
			i = at;
		}
	}
	return n;
}

/**
 * The parts of an article's Markdown the checks look at: headings (outside code), images,
 * links, the first paragraph and the plain text.
 */
export function parseBody(md) {
	const headings = [];
	const images = [];
	const links = [];
	const paragraphs = [];
	let tools = 0;
	let fence = null;
	let para = [];
	const flush = () => {
		if (para.length) paragraphs.push(para.join(' '));
		para = [];
	};
	for (const line of String(md ?? '').split(/\r?\n/)) {
		const f = /^\s{0,3}(`{3,}|~{3,})/.exec(line);
		if (fence) {
			if (f && f[1][0] === fence[0] && f[1].length >= fence.length) fence = null;
			continue;
		}
		if (f) {
			flush();
			fence = f[1];
			continue;
		}
		const h = /^\s{0,3}(#{1,6})\s+(.*?)\s*$/.exec(line);
		if (h) {
			flush();
			let text = h[2].replace(/\s#+$/, '');
			let id = null;
			const m = /\s*\{#([^}\s]+)\}$/.exec(text);
			if (m) {
				id = m[1];
				text = text.slice(0, m.index);
			}
			headings.push({ level: h[1].length, text: plain(text).trim(), id });
			continue;
		}
		if (!line.trim()) {
			flush();
			continue;
		}
		if (line.trim() === '{{tool}}') {
			flush();
			tools++;
			continue;
		}
		for (const m of line.matchAll(/!\[([^\]]*)\]\(\s*<?([^\s)>]+)>?(?:\s+(?:"([^"]*)"|'([^']*)'))?\s*\)/g)) images.push({ alt: plain(m[1]).trim(), src: m[2], title: m[3] ?? m[4] ?? '' });
		for (const m of line.matchAll(/(?<!!)\[([^\]]*)\]\(\s*<?([^\s)>]+)>?(?:\s+(?:"[^"]*"|'[^']*'))?\s*\)/g)) links.push({ text: plain(m[1]).trim(), href: m[2] });
		// a line that is only an image (or a list item, a table row, a quote) is not the opening paragraph
		if (/^\s*(!\[[^\]]*\]\([^)]*\)\s*)+$/.test(line) || /^\s*([-*+]|\d+[.)]|\||>)\s/.test(line)) flush();
		else para.push(line.trim());
	}
	flush();
	return { headings, images, links, paragraphs, tools, text: plain(String(md ?? '').replace(/^\s*(`{3,}|~{3,})[\s\S]*?^\s*\1\s*$/gm, '')) };
}

/** Markdown → its words: links and images keep their text, marks go away. */
function plain(s) {
	return String(s ?? '')
		.replace(/!\[([^\]]*)\]\([^)]*\)/g, ' ')
		.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/\{#[^}]*\}|\{\{tool\}\}/g, ' ')
		.replace(/[*_`~>#|]/g, ' ');
}

/** A text as one line of its words: case, punctuation and Markdown marks don't count. */
const flat = (s) => tokens(plain(s)).join(' ');

/** The start of a text, at most `max` wide, for a message. */
function excerpt(s, max = 40) {
	const t = plain(s).replace(/\s+/g, ' ').trim();
	let out = '';
	for (const ch of t) {
		if (width(out + ch) > max) return `${out.trimEnd()}…`;
		out += ch;
	}
	return out;
}

/**
 * The shingles of a paragraph: every run of SHINGLE words, or of twice as many letters where
 * the script has no spaces between words (CJK, Thai). Null when the paragraph is too short to
 * be a block worth comparing (fewer than two shingles' worth).
 */
function shingles(s) {
	const units = tokens(plain(s)).flatMap((t) => (UNSPACED.test(t) ? [...t] : [t]));
	const letters = units.filter((u) => u.length === 1 && UNSPACED.test(u)).length;
	const k = letters * 2 > units.length ? SHINGLE * 2 : SHINGLE;
	if (units.length < k * 2) return null;
	const out = new Set();
	for (let i = 0; i + k <= units.length; i++) out.add(units.slice(i, i + k).join(' '));
	return out;
}

/** Pairs of paragraphs that say nearly the same: `[later, earlier]`, each later one once. */
function repeats(paragraphs) {
	const sets = paragraphs.map(shingles);
	const out = [];
	for (let j = 1; j < sets.length; j++) {
		const b = sets[j];
		if (!b) continue;
		for (let i = 0; i < j; i++) {
			const a = sets[i];
			if (!a) continue;
			const [small, big] = a.size <= b.size ? [a, b] : [b, a];
			let shared = 0;
			for (const s of small) if (big.has(s)) shared++;
			if (shared / small.size >= REPEAT_MIN) {
				out.push([j, i]);
				break;
			}
		}
	}
	return out;
}

const own = (href, origin) => href.startsWith('/') && !href.startsWith('//') ? true : !!origin && (href === origin || href.startsWith(`${origin.replace(/\/$/, '')}/`));
const internal = (href, origin) => /^(tool|article):/.test(href) || href.startsWith('#') || own(href, origin) || (!/^[a-z][a-z0-9+.-]*:/i.test(href) && !href.startsWith('//'));

/**
 * The checks of one text of an article.
 * @param {{ title?: string, description?: string, h1?: string, lead?: string, body?: string, faq?: { q?: string, a?: string }[] | string, keywords?: string }} text
 * @param {{
 *   slug?: string,
 *   source?: boolean,
 *   origin?: string,
 *   image?: (src: string) => { bytes?: number, width?: number, height?: number } | null | undefined,
 *   tool?: string | null,
 *   tools?: string[]
 * }} [opts] `slug`: the article's address word (checked for the main phrase in the source
 *   language); `source`: this is the source-language text; `origin`: the site's address, whose
 *   absolute links are its own; `image`: what is known about an image file (null: there is none;
 *   undefined: unknown, not checked); `tool`: the article's own tool, which its page shows even
 *   where the text has no `{{tool}}`; `tools`: the site's tools (an empty list: the site has none,
 *   so no text is asked to lead to one; undefined: unknown).
 * @returns {{ level: 'error' | 'warning', code: string, vars?: Record<string, string | number> }[]}
 */
export function checkArticle(text, opts = {}) {
	const out = [];
	const error = (code, vars) => out.push({ level: 'error', code, ...(vars ? { vars } : {}) });
	const warn = (code, vars) => out.push({ level: 'warning', code, ...(vars ? { vars } : {}) });
	const t = (k) => String(text?.[k] ?? '').trim();
	const title = t('title');
	const description = t('description');
	const h1 = t('h1');
	const lead = t('lead');
	const body = String(text?.body ?? '');
	const origin = (opts.origin ?? '').replace(/\/$/, '');
	let faq = text?.faq ?? [];
	if (typeof faq === 'string') {
		try {
			faq = JSON.parse(faq);
		} catch {
			faq = [];
		}
	}

	// title, description, H1, lead
	if (!title) error('title_missing');
	else if (width(title) > TITLE_MAX) warn('title_long', { n: width(title), max: TITLE_MAX });
	else if (width(title) < TITLE_MIN) warn('title_short', { n: width(title), min: TITLE_MIN });
	if (!description) error('description_missing');
	else if (width(description) > DESCRIPTION_MAX) warn('description_long', { n: width(description), max: DESCRIPTION_MAX });
	else if (width(description) < DESCRIPTION_MIN) warn('description_short', { n: width(description), min: DESCRIPTION_MIN });
	if (!h1) error('h1_missing');
	else if (width(h1) > H1_MAX) warn('h1_long', { n: width(h1), max: H1_MAX });
	if (!lead) warn('lead_missing');
	// the description is the snippet under the result: one copied from the lead or the opening
	// says nothing the page doesn't, and a cut-off copy ends mid-word
	const d = flat(description);
	const copies = (src) => !!d && (d === src || (width(d) >= DESCRIPTION_MIN * 0.6 && src.startsWith(d)));
	const leadCopied = copies(flat(lead));
	if (leadCopied) warn('description_is_lead', { what: 'lead' });

	// the text and its headings
	if (!body.trim()) {
		error('body_missing');
		return out;
	}
	const b = parseBody(body);
	if (!leadCopied && b.paragraphs.length && copies(flat(b.paragraphs[0]))) warn('description_is_lead', { what: 'paragraph' });
	const words = Math.round(countWords(b.text));
	if (words < WORDS_MIN) warn('words_few', { n: words, min: WORDS_MIN });
	let prev = 1;
	const seenText = new Set();
	const seenId = new Set();
	for (const h of b.headings) {
		if (h.level === 1) error('body_h1', { text: h.text });
		else if (h.level > prev + 1) error('heading_skip', { from: prev, to: h.level, text: h.text });
		prev = h.level;
		const key = h.text.toLowerCase();
		if (key && seenText.has(key)) warn('heading_duplicate', { text: h.text });
		seenText.add(key);
		if (h.id) {
			if (seenId.has(h.id)) error('heading_id_duplicate', { id: h.id });
			seenId.add(h.id);
		}
	}
	const h2 = b.headings.filter((h) => h.level === 2);
	if (h2.length < 2 && words >= WORDS_MIN) warn('h2_few', { n: h2.length });
	if (b.tools > 1) warn('tool_twice', { n: b.tools });
	// a block said twice: what generated texts do to fill a length
	for (const [j, i] of repeats(b.paragraphs).slice(0, 3)) warn('paragraph_repeat', { text: excerpt(b.paragraphs[j]), other: excerpt(b.paragraphs[i]) });

	// images
	if (!b.images.length) warn('img_none');
	b.images.forEach((img, k) => {
		const src = img.src;
		if (/^http:\/\//i.test(src)) error('img_http', { src });
		else if (!own(src, origin) && /^(https?:)?\/\//i.test(src)) error('img_external', { src });
		if (!img.alt) error('img_alt_missing', { src });
		else {
			if (width(img.alt) > ALT_MAX) warn('img_alt_long', { src, n: width(img.alt), max: ALT_MAX });
			const file = src.split(/[?#]/)[0].split('/').pop() ?? '';
			if (/\.(webp|avif|jpe?g|png|svg|gif|bmp|tiff?)$/i.test(img.alt) || img.alt.toLowerCase() === file.toLowerCase().replace(/\.[^.]+$/, '')) warn('img_alt_filename', { src });
		}
		const ext = (/\.([a-z0-9]+)$/i.exec(src.split(/[?#]/)[0])?.[1] ?? '').toLowerCase();
		if (ext && !IMAGE_TYPES.includes(ext)) warn('img_format', { src, ext });
		if (opts.image && own(src, origin)) {
			const info = opts.image(src);
			if (info === null) error('img_not_found', { src });
			else if (info) {
				if (info.bytes && info.bytes > IMAGE_BYTES_MAX) warn('img_heavy', { src, kb: Math.round(info.bytes / 1024), max: IMAGE_BYTES_MAX / 1024 });
				if (k === 0 && info.width && info.width < COVER_WIDTH_MIN && ext !== 'svg') warn('img_cover_small', { src, w: info.width, min: COVER_WIDTH_MIN });
			}
		}
	});

	// links
	for (const l of b.links) if (/^http:\/\//i.test(l.href)) warn('link_http', { href: l.href });
	if (!b.links.some((l) => internal(l.href, origin))) warn('links_internal_none');

	// questions
	const items = Array.isArray(faq) ? faq : [];
	if (items.some((f) => !String(f?.q ?? '').trim() !== !String(f?.a ?? '').trim())) error('faq_incomplete');
	if (!items.some((f) => String(f?.q ?? '').trim())) warn('faq_none');

	// the way to what the site offers: its tool in the text ({{tool}}), a link to a tool (in the
	// text or an answer), or the article's own tool, which the page shows after the lead
	const toTool =
		b.tools > 0 ||
		b.links.some((l) => l.href.startsWith('tool:')) ||
		items.some((f) => /\]\(\s*<?tool:/.test(String(f?.a ?? ''))) ||
		!!opts.tool ||
		(Array.isArray(opts.tools) && !opts.tools.length);
	if (!toTool) warn('tool_link_none');

	// the search phrases: the main one belongs in the title, H1, description, the opening, a
	// heading, an image's description and the address, without filling the text with it
	const keys = keywordList(text?.keywords);
	if (!keys.length) {
		warn('keywords_missing');
		return out;
	}
	const k = keys[0];
	if (!hasPhrase(title, k)) warn('kw_title', { k });
	if (!hasPhrase(h1, k)) warn('kw_h1', { k });
	if (!hasPhrase(description, k)) warn('kw_description', { k });
	if (!hasPhrase(`${lead} ${b.paragraphs[0] ?? ''}`, k)) warn('kw_intro', { k });
	if (h2.length && !h2.some((h) => hasPhrase(h.text, k))) warn('kw_heading', { k });
	if (b.images.length && !b.images.some((i) => hasPhrase(i.alt, k))) warn('kw_alt', { k });
	if (opts.source && opts.slug && !UNSPACED.test(k) && /^[\x00-\x7f]+$/.test(k) && !hasPhrase(opts.slug.replace(/-/g, ' '), k)) warn('kw_slug', { k, slug: opts.slug });
	const times = phraseCount(b.text, k);
	if (!times) warn('kw_body', { k });
	else if (words >= 100 && (times * Math.max(1, significant(tokens(k)).length)) / words > DENSITY_MAX) warn('kw_stuffing', { k, n: times });
	return out;
}

const RU = {
	title_missing: () => 'Нет заголовка (title).',
	title_long: (v) => `Заголовок ${v.n} симв.: в поиске его обрежут после ${v.max}.`,
	title_short: (v) => `Заголовок короткий (${v.n} симв.): от ${v.min} — так он лучше объясняет страницу.`,
	description_missing: () => 'Нет описания (description).',
	description_long: (v) => `Описание ${v.n} симв.: в поиске его обрежут после ${v.max}.`,
	description_short: (v) => `Описание короткое (${v.n} симв.): от ${v.min}, иначе поисковик возьмёт кусок текста.`,
	h1_missing: () => 'Нет H1.',
	h1_long: (v) => `H1 длинный: ${v.n} симв., лучше до ${v.max}.`,
	lead_missing: () => 'Нет вводного абзаца (lead): короткий ответ в начале чаще попадает в ответы поиска и ИИ.',
	description_is_lead: (v) =>
		`Описание (description) повторяет ${v.what === 'paragraph' ? 'начало первого абзаца' : 'вводный абзац (lead)'}: напишите его отдельно — что человек найдёт на странице и почему стоит открыть её.`,
	body_missing: () => 'Нет текста статьи.',
	words_few: (v) => `В тексте ${v.n} слов: от ${v.min} статья обычно ранжируется лучше.`,
	body_h1: (v) => `В тексте заголовок первого уровня «${v.text}»: H1 на странице один — заголовок статьи. Начинайте разделы с ##.`,
	heading_skip: (v) => `Пропущен уровень заголовка: после H${v.from} идёт H${v.to} «${v.text}».`,
	heading_duplicate: (v) => `Два одинаковых заголовка «${v.text}».`,
	heading_id_duplicate: (v) => `Якорь {#${v.id}} у двух заголовков.`,
	h2_few: (v) => `Разделов (##) ${v.n}: длинный текст без подзаголовков хуже читается и хуже попадает в ответы поиска.`,
	tool_twice: (v) => `{{tool}} стоит ${v.n} раза: инструмент встанет только на первое место.`,
	paragraph_repeat: (v) => `Абзац «${v.text}» почти повторяет абзац «${v.other}»: повторы поисковики считают водой. Оставьте один.`,
	tool_link_none: () => 'Статья никуда не ведёт: нет {{tool}}, ссылки на инструмент (tool:id) и инструмента статьи. Покажите, где сделать то, о чём текст.',
	img_none: () => 'В статье нет картинки: она не попадёт в поиск по картинкам, а в соцсетях покажется общая картинка сайта.',
	img_http: (v) => `Картинка по http: ${v.src} — браузер её не покажет на https-странице.`,
	img_external: (v) => `Картинка с чужого сайта: ${v.src} — сайт показывает только свои картинки. Положите файл в static/.`,
	img_alt_missing: (v) => `У картинки ${v.src} нет описания (alt): ![что на картинке](${v.src}).`,
	img_alt_long: (v) => `Описание картинки ${v.src} длинное: ${v.n} симв., лучше до ${v.max}.`,
	img_alt_filename: (v) => `Описание картинки ${v.src} — имя файла: напишите, что на ней.`,
	img_format: (v) => `Картинка ${v.src} в формате ${v.ext}: используйте WebP, AVIF, JPG или PNG.`,
	img_not_found: (v) => `Нет файла картинки ${v.src} в static/ сайта.`,
	img_heavy: (v) => `Картинка ${v.src} весит ${v.kb} КБ: сожмите до ${v.max} КБ (WebP).`,
	img_cover_small: (v) => `Первая картинка ${v.src} шириной ${v.w} px: для крупного превью в Google Discover и соцсетях нужно от ${v.min} px.`,
	link_http: (v) => `Ссылка по http: ${v.href} — лучше https.`,
	links_internal_none: () => 'Нет ссылок на другие страницы сайта (инструмент — tool:id, статья — article:slug).',
	faq_incomplete: () => 'В FAQ вопрос без ответа или ответ без вопроса.',
	faq_none: () => 'Нет вопросов и ответов (FAQ): они попадают в ответы поиска и ИИ.',
	keywords_missing: () => 'Не задана ключевая фраза: то, что люди ищут, — по ней проверяются заголовки и текст.',
	kw_title: (v) => `Ключевой фразы «${v.k}» нет в заголовке (title).`,
	kw_h1: (v) => `Ключевой фразы «${v.k}» нет в H1.`,
	kw_description: (v) => `Ключевой фразы «${v.k}» нет в описании.`,
	kw_intro: (v) => `Ключевой фразы «${v.k}» нет в начале статьи (lead или первый абзац).`,
	kw_heading: (v) => `Ключевой фразы «${v.k}» нет ни в одном подзаголовке (##).`,
	kw_alt: (v) => `Ключевой фразы «${v.k}» нет в описании ни одной картинки.`,
	kw_slug: (v) => `Ключевой фразы «${v.k}» нет в адресе (${v.slug}).`,
	kw_body: (v) => `Ключевой фразы «${v.k}» нет в тексте.`,
	kw_stuffing: (v) => `Ключевая фраза «${v.k}» встречается ${v.n} раз: текст выглядит переспамленным.`
};

const EN = {
	title_missing: () => 'No title.',
	title_long: (v) => `The title is ${v.n} characters: search results cut it after ${v.max}.`,
	title_short: (v) => `The title is short (${v.n} characters): at least ${v.min} explain the page better.`,
	description_missing: () => 'No description.',
	description_long: (v) => `The description is ${v.n} characters: search results cut it after ${v.max}.`,
	description_short: (v) => `The description is short (${v.n} characters): at least ${v.min}, or the search engine takes a piece of the text.`,
	h1_missing: () => 'No H1.',
	h1_long: (v) => `The H1 is long: ${v.n} characters, keep it under ${v.max}.`,
	lead_missing: () => 'No lead: a short answer at the top gets into search and AI answers more often.',
	description_is_lead: (v) =>
		`The description repeats ${v.what === 'paragraph' ? 'the start of the first paragraph' : 'the lead'}: write it on its own — what the page gives and why open it.`,
	body_missing: () => 'No body text.',
	words_few: (v) => `The text has ${v.n} words: from ${v.min} an article usually ranks better.`,
	body_h1: (v) => `The text has a first-level heading "${v.text}": the page has one H1, the article's. Start sections with ##.`,
	heading_skip: (v) => `A heading level is skipped: H${v.from} is followed by H${v.to} "${v.text}".`,
	heading_duplicate: (v) => `Two headings read "${v.text}".`,
	heading_id_duplicate: (v) => `Two headings have the anchor {#${v.id}}.`,
	h2_few: (v) => `${v.n} sections (##): a long text without subheadings reads worse and gets into search answers less.`,
	tool_twice: (v) => `{{tool}} is there ${v.n} times: the tool goes to the first one only.`,
	paragraph_repeat: (v) => `The paragraph "${v.text}" nearly repeats "${v.other}": search engines read repeats as filler. Keep one.`,
	tool_link_none: () => 'The article leads nowhere: no {{tool}}, no link to a tool (tool:id) and no tool of its own. Show where to do what the text is about.',
	img_none: () => 'The article has no image: it won\'t show in image search, and shared links show the site\'s picture.',
	img_http: (v) => `An image over http: ${v.src} — browsers don't show it on an https page.`,
	img_external: (v) => `An image from another site: ${v.src} — the site shows only its own images. Put the file in static/.`,
	img_alt_missing: (v) => `The image ${v.src} has no description (alt): ![what it shows](${v.src}).`,
	img_alt_long: (v) => `The description of ${v.src} is long: ${v.n} characters, keep it under ${v.max}.`,
	img_alt_filename: (v) => `The description of ${v.src} is a file name: say what the image shows.`,
	img_format: (v) => `The image ${v.src} is ${v.ext}: use WebP, AVIF, JPG or PNG.`,
	img_not_found: (v) => `No image file ${v.src} in the site's static/.`,
	img_heavy: (v) => `The image ${v.src} is ${v.kb} KB: compress it under ${v.max} KB (WebP).`,
	img_cover_small: (v) => `The first image ${v.src} is ${v.w} px wide: large previews in Google Discover and shared links need ${v.min} px.`,
	link_http: (v) => `A link over http: ${v.href} — use https.`,
	links_internal_none: () => 'No links to other pages of the site (a tool: tool:id, an article: article:slug).',
	faq_incomplete: () => 'The FAQ has a question without an answer or an answer without a question.',
	faq_none: () => 'No questions and answers (FAQ): they get into search and AI answers.',
	keywords_missing: () => 'No keywords: the phrase people search for, which the title and text are checked against.',
	kw_title: (v) => `The main phrase "${v.k}" is not in the title.`,
	kw_h1: (v) => `The main phrase "${v.k}" is not in the H1.`,
	kw_description: (v) => `The main phrase "${v.k}" is not in the description.`,
	kw_intro: (v) => `The main phrase "${v.k}" is not at the start (lead or first paragraph).`,
	kw_heading: (v) => `The main phrase "${v.k}" is in no subheading (##).`,
	kw_alt: (v) => `The main phrase "${v.k}" is in no image description.`,
	kw_slug: (v) => `The main phrase "${v.k}" is not in the address (${v.slug}).`,
	kw_body: (v) => `The main phrase "${v.k}" is not in the text.`,
	kw_stuffing: (v) => `The main phrase "${v.k}" stands ${v.n} times: the text reads as stuffed.`
};

/** One finding in words, in English (`en`) or Russian (`ru`). */
export function describe(issue, lang = 'en') {
	const f = (lang === 'ru' ? RU : EN)[issue.code];
	return f ? f(issue.vars ?? {}) : issue.code;
}
