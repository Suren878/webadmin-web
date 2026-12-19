// The checks against what generated texts get wrong: no way to the site's tool, a description
// copied from the lead, the same block said twice. Run: `node --test` in kit/.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { checkArticle, describe, hasPhrase, phraseCount } from '../src/seo-lint.js';

const NEW = ['tool_link_none', 'description_is_lead', 'paragraph_repeat'];
const found = (text, opts) => checkArticle(text, opts).filter((i) => NEW.includes(i.code));
const codes = (text, opts) => found(text, opts).map((i) => i.code);
const article = (fields) => ({
	title: 'Compress a PDF for email: 3 ways to get under 25 MB',
	description: 'Attachments bounce above 20–25 MB. Shrink a PDF in your browser so it fits Gmail and Outlook, with no upload and no sign-up.',
	h1: 'How to compress a PDF for email',
	lead: 'Open the compressor, pick the recommended level and save the smaller copy: most scans drop below 10 MB in a few seconds.',
	keywords: 'compress pdf for email',
	faq: [{ q: 'Is it free?', a: 'Yes, with no limit on files.' }],
	...fields
});

// paragraphs of real articles in several languages: [opening, two others, and the second one again with one word changed]
const TEXTS = {
	en: [
		'Email services cap the size of attachments. Gmail and Outlook stop at 20–25 MB, and many company servers reject anything above 10 MB. A scanned contract or a brochure full of photos often goes past that.',
		'Compressing the file in the browser keeps it on your device. The tool rewrites the images inside the PDF at a lower resolution and removes data that a reader never sees, such as unused fonts and edit history.',
		'Choose the level that fits the message. Strong compression suits a quick preview for a colleague, while the recommended level keeps text sharp enough for printing and signing.',
		'Compressing the file in the browser keeps it on your device. The tool rewrites the pictures inside the PDF at a lower resolution and removes data that a reader never sees, such as unused fonts and edit history.'
	],
	ru: [
		'Почтовые сервисы ограничивают размер вложений. Gmail и Outlook принимают до 20–25 МБ, а корпоративные серверы часто отклоняют письма тяжелее 10 МБ. Скан договора или буклет с фотографиями легко выходит за этот предел.',
		'Сжатие в браузере оставляет файл на вашем устройстве. Инструмент пересохраняет картинки внутри PDF в меньшем разрешении и убирает то, что читатель никогда не видит: неиспользуемые шрифты и историю правок.',
		'Выберите уровень под задачу. Сильное сжатие подойдёт для быстрого просмотра коллегой, а рекомендуемый уровень сохраняет текст достаточно чётким для печати и подписи.',
		'Сжатие в браузере оставляет файл на вашем устройстве. Инструмент пересохраняет изображения внутри PDF в меньшем разрешении и убирает то, что читатель никогда не видит: неиспользуемые шрифты и историю правок.'
	],
	hi: [
		'ईमेल सेवाएँ अटैचमेंट के आकार को सीमित करती हैं। Gmail और Outlook लगभग 20–25 MB तक की फ़ाइलें लेते हैं, और कई कंपनियों के सर्वर 10 MB से बड़ी फ़ाइल लौटा देते हैं।',
		'ब्राउज़र में कंप्रेस करने से फ़ाइल आपके डिवाइस पर ही रहती है। टूल PDF के अंदर की तस्वीरों को कम रिज़ॉल्यूशन में सहेजता है और वह डेटा हटाता है जो पाठक कभी नहीं देखता।',
		'अपने काम के अनुसार स्तर चुनें। तेज़ कंप्रेशन जल्दी देखने के लिए ठीक है, जबकि सुझाया गया स्तर टेक्स्ट को छपाई और हस्ताक्षर के लिए साफ़ रखता है।',
		'ब्राउज़र में कंप्रेस करने से फ़ाइल आपके डिवाइस पर ही रहती है। टूल PDF के अंदर की इमेज को कम रिज़ॉल्यूशन में सहेजता है और वह डेटा हटाता है जो पाठक कभी नहीं देखता।'
	],
	zh: [
		'电子邮件服务会限制附件的大小。Gmail 和 Outlook 通常只接受 20 到 25 MB 的文件，很多公司的邮件服务器甚至会拒收超过 10 MB 的邮件。扫描的合同或带有大量照片的手册很容易超过这个限制。',
		'在浏览器中压缩文件，文件始终保留在你的设备上。工具会以较低的分辨率重新保存 PDF 中的图片，并删除读者永远看不到的数据，例如未使用的字体和编辑历史。',
		'根据用途选择压缩级别。强力压缩适合发给同事快速预览，而推荐级别能让文字保持清晰，方便打印和签字。',
		'在浏览器中压缩文件，文件始终保留在你的设备上。工具会以较低的分辨率重新保存 PDF 中的照片，并删除读者永远看不到的数据，例如未使用的字体和编辑历史。'
	],
	ja: [
		'メールサービスでは添付ファイルのサイズに上限があります。Gmail や Outlook は 20〜25 MB までで、会社のサーバーでは 10 MB を超えるメールが届かないこともあります。',
		'ブラウザで圧縮すれば、ファイルは端末から出ません。ツールは PDF 内の画像を低い解像度で保存し直し、読み手が目にしないデータを削除します。',
		'用途に合わせて圧縮レベルを選びましょう。強い圧縮は同僚への共有に、推奨レベルは印刷や署名に向いています。',
		'ブラウザで圧縮すれば、ファイルは端末から出ません。ツールは PDF 内の写真を低い解像度で保存し直し、読み手が目にしないデータを削除します。'
	]
};
const body = (paragraphs) => ['{{tool}}', ...paragraphs.flatMap((p, i) => [`## Part ${i + 1}`, p])].join('\n\n');

test('a text that leads to a tool, says each thing once and has its own description passes, in every script', () => {
	for (const [lang, p] of Object.entries(TEXTS)) {
		const text = article({ description: `Description of its own in ${lang}, not a copy of anything on the page itself.`, body: body(p.slice(0, 3)) });
		assert.deepEqual(codes(text), [], lang);
	}
});

test('tool_link_none: no {{tool}}, no tool: link and no tool of its own', () => {
	const text = (b, faq) => article({ body: b, ...(faq ? { faq } : {}) });
	const plain = TEXTS.en.slice(0, 3).join('\n\n');
	assert.deepEqual(codes(text(plain)), ['tool_link_none']);
	// a link to an article is not a way to the tool
	assert.deepEqual(codes(text(`${plain}\n\nSee [the guide](article:merge-pdf).`)), ['tool_link_none']);
	assert.deepEqual(codes(text(`${plain}\n\n{{tool}}`)), []);
	assert.deepEqual(codes(text(`${plain}\n\nTry [the compressor](tool:compress).`)), []);
	assert.deepEqual(codes(text(plain, [{ q: 'Where?', a: 'In [the compressor](tool:compress).' }])), []);
	// the article's own tool is on its page anyway; a site without tools has nothing to lead to
	assert.deepEqual(codes(text(plain), { tool: 'compress' }), []);
	assert.deepEqual(codes(text(plain), { tools: [] }), []);
	assert.deepEqual(codes(text(plain), { tools: ['compress'] }), ['tool_link_none']);
});

test('description_is_lead: the same as the lead, or the start of it or of the opening paragraph', () => {
	const lead = 'Compress a PDF for email in your browser: it stays on your device, takes seconds and keeps the text sharp enough to print.';
	const b = `{{tool}}\n\n${TEXTS.en[0]}\n\n${TEXTS.en[1]}`;
	const issue = (description, l = lead) => found(article({ description, lead: l, body: b })).find((i) => i.code === 'description_is_lead');
	// case, punctuation and Markdown don't make it another text
	assert.deepEqual(issue('compress a PDF for email in your browser — it stays on your device, takes seconds, and keeps the text **sharp** enough to print')?.vars, { what: 'lead' });
	// a copy cut off for length
	assert.deepEqual(issue(`${lead.slice(0, 70)}…`)?.vars, { what: 'lead' });
	assert.deepEqual(issue(TEXTS.en[0].slice(0, 120))?.vars, { what: 'paragraph' });
	assert.equal(issue('Gmail and Outlook bounce big attachments. Three ways to get a PDF under 25 MB without uploading it anywhere.'), undefined);
	// a short description that happens to begin the lead is too short to be a copy (description_short says so)
	assert.equal(issue('Compress a PDF for email'), undefined);
	// the lead the import fills in from the description when there is none
	assert.deepEqual(issue(lead, lead)?.vars, { what: 'lead' });
});

test('description_is_lead in scripts with and without spaces', () => {
	const cases = {
		ru: ['Сожмите PDF для почты прямо в браузере: файл не покидает устройство, а текст остаётся чётким для печати.', 'Почта не принимает вложения больше 25 МБ? Три способа уменьшить PDF без загрузки на сервер.'],
		hi: ['ईमेल के लिए PDF को सीधे ब्राउज़र में कंप्रेस करें: फ़ाइल आपके डिवाइस पर रहती है और टेक्स्ट साफ़ रहता है।', 'Gmail बड़ी फ़ाइलें नहीं लेता? बिना अपलोड किए PDF को 25 MB से छोटा करने के तीन तरीके।'],
		zh: ['在浏览器中压缩 PDF，让文件小到可以作为邮件附件发送，无需上传，免费使用，文字依然清晰。', 'Gmail 和 Outlook 附件太大？三种方法把 PDF 压缩到 10 MB 以内，全部在浏览器中完成。'],
		ja: ['ブラウザで PDF を圧縮して、メールに添付できるサイズにします。アップロード不要で、文字もくっきり残ります。', '添付ファイルが大きすぎて送れない？ PDF をアップロードせずに 10 MB 以下にする三つの方法。']
	};
	for (const [lang, [lead, other]] of Object.entries(cases)) {
		const has = (description) => codes(article({ lead, description, body: `{{tool}}\n\n${TEXTS[lang][0]}` })).includes('description_is_lead');
		assert.equal(has(lead), true, `${lang}: the same`);
		assert.equal(has(`${[...lead].slice(0, Math.ceil([...lead].length * 0.7)).join('')}…`), true, `${lang}: cut off`);
		assert.equal(has(other), false, `${lang}: its own`);
	}
});

test('paragraph_repeat: a paragraph said again with a word changed, in every script', () => {
	for (const [lang, p] of Object.entries(TEXTS)) {
		const issues = found(article({ body: body(p) }));
		assert.deepEqual(issues.map((i) => i.code), ['paragraph_repeat'], lang);
		// both named by their start, cut short
		const { text, other } = issues[0].vars;
		for (const [s, of] of [[text, p[3]], [other, p[1]]]) assert.ok(s.endsWith('…') && s.length < of.length && of.startsWith(s.slice(0, -1)), `${lang}: ${s}`);
	}
});

test('paragraph_repeat: not for distinct paragraphs on one subject, short lines or code', () => {
	// the same subject and words, said differently
	const similar = [
		'Open the compressor and choose your PDF. The file stays on your device while the tool works, and the smaller copy is ready in a few seconds.',
		'Pick a level before you start. The recommended one keeps the text sharp; the strong one makes the file as small as it gets for a quick look.',
		'Save the smaller copy and attach it to the email. If it is still too big, split the PDF into parts and send them one by one.'
	];
	assert.deepEqual(codes(article({ body: `{{tool}}\n\n${similar.join('\n\n')}` })), []);
	// a short line said twice is not a block
	assert.deepEqual(codes(article({ body: `{{tool}}\n\nClick **Compress** and wait.\n\nText.\n\nClick **Compress** and wait.` })), []);
	// code is not text
	const code = '```\nconst a = compress(file, { level: "recommended", keepText: true, keepImages: false });\n```';
	assert.deepEqual(codes(article({ body: `{{tool}}\n\n${code}\n\nSome text.\n\n${code}` })), []);
	// list items and table rows are not paragraphs
	assert.deepEqual(codes(article({ body: `{{tool}}\n\n- ${TEXTS.en[1]}\n\n- ${TEXTS.en[1]}` })), []);
});

test('paragraph_repeat: at most three per text', () => {
	const p = TEXTS.ru[1];
	assert.equal(codes(article({ body: `{{tool}}\n\n${Array(6).fill(p).join('\n\n')}` })).length, 3);
});

test('every new finding has its words in English and Russian', () => {
	const vars = { what: 'lead', text: 'A…', other: 'B…' };
	for (const code of NEW)
		for (const lang of ['en', 'ru']) {
			const s = describe({ code, vars }, lang);
			assert.notEqual(s, code);
			if (code === 'paragraph_repeat') assert.ok(s.includes('A…') && s.includes('B…'), s);
		}
	assert.match(describe({ code: 'description_is_lead', vars: { what: 'paragraph' } }, 'ru'), /первого абзаца/);
	assert.match(describe({ code: 'description_is_lead', vars: { what: 'lead' } }, 'en'), /the lead/);
});

test('a phrase without spaces is found with a particle between its parts', () => {
	assert.ok(hasPhrase('PDFを圧縮する方法', 'PDF 圧縮'));
	assert.ok(hasPhrase('PDFを圧縮する方法', 'PDF圧縮'));
	assert.ok(!hasPhrase('画像を変換する', 'PDF 圧縮'));
	assert.equal(phraseCount('PDFを圧縮する方法。PDFの圧縮は簡単です。', 'PDF 圧縮'), 2);
	assert.equal(phraseCount('pdf圧縮 pdf圧縮', 'PDF圧縮'), 2);
	// in order only, and not across a sentence
	assert.equal(phraseCount('圧縮のPDF', 'PDF 圧縮'), 0);
	assert.equal(phraseCount('PDFファイルを開いたあとで圧縮', 'PDF 圧縮'), 0);
});
