// Reading .txt files people bring: today's are UTF-8, older ones (Notepad, old Windows) are in
// the 8-bit code page of their language, which the file itself does not name.

/** The usual older Windows code page for each site language. */
const LEGACY = {
	ru: 'windows-1251',
	uk: 'windows-1251',
	pl: 'windows-1250',
	cs: 'windows-1250',
	hu: 'windows-1250',
	ro: 'windows-1250',
	el: 'windows-1253',
	tr: 'windows-1254',
	he: 'windows-1255',
	ar: 'windows-1256',
	vi: 'windows-1258',
	th: 'windows-874',
	ja: 'shift_jis',
	ko: 'euc-kr',
	zh: 'gbk',
	'zh-tw': 'big5'
};

/** The text of a file: UTF-8 or UTF-16 when it is that, otherwise the language's older code page. */
export async function readTextFile(file, lang = 'en') {
	const b = new Uint8Array(await file.arrayBuffer());
	if (b[0] === 0xff && b[1] === 0xfe) return new TextDecoder('utf-16le').decode(b);
	if (b[0] === 0xfe && b[1] === 0xff) return new TextDecoder('utf-16be').decode(b);
	try {
		return new TextDecoder('utf-8', { fatal: true }).decode(b);
	} catch {
		/* not UTF-8 */
	}
	let enc = LEGACY[lang];
	if (!enc) {
		// Western text has a few accented letters among plain ones; Cyrillic in 1251 is mostly high bytes
		let high = 0;
		let letters = 0;
		for (const x of b) {
			if (x >= 0xc0) high++;
			if (x >= 0xc0 || (x | 32) >= 97 && (x | 32) <= 122) letters++;
		}
		enc = letters && high / letters > 0.3 ? 'windows-1251' : 'windows-1252';
	}
	return new TextDecoder(enc).decode(b);
}
