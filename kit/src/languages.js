// Every language the sites can be published in. A site picks its own in site.config.js
// (`languages`); this file has no site settings, so Node scripts can import it as well.

/** @type {{ code: string, name: string, english: string, hreflang: string, dir: 'ltr' | 'rtl' }[]} */
export const LANGUAGES = [
	{ code: 'en', name: 'English', english: 'English', hreflang: 'en', dir: 'ltr' },
	{ code: 'es', name: 'Español', english: 'Spanish', hreflang: 'es', dir: 'ltr' },
	{ code: 'pt', name: 'Português', english: 'Portuguese (Brazil)', hreflang: 'pt', dir: 'ltr' },
	{ code: 'fr', name: 'Français', english: 'French', hreflang: 'fr', dir: 'ltr' },
	{ code: 'de', name: 'Deutsch', english: 'German', hreflang: 'de', dir: 'ltr' },
	{ code: 'it', name: 'Italiano', english: 'Italian', hreflang: 'it', dir: 'ltr' },
	{ code: 'nl', name: 'Nederlands', english: 'Dutch', hreflang: 'nl', dir: 'ltr' },
	{ code: 'pl', name: 'Polski', english: 'Polish', hreflang: 'pl', dir: 'ltr' },
	{ code: 'ru', name: 'Русский', english: 'Russian', hreflang: 'ru', dir: 'ltr' },
	{ code: 'uk', name: 'Українська', english: 'Ukrainian', hreflang: 'uk', dir: 'ltr' },
	{ code: 'tr', name: 'Türkçe', english: 'Turkish', hreflang: 'tr', dir: 'ltr' },
	{ code: 'ar', name: 'العربية', english: 'Arabic', hreflang: 'ar', dir: 'rtl' },
	{ code: 'he', name: 'עברית', english: 'Hebrew', hreflang: 'he', dir: 'rtl' },
	{ code: 'hi', name: 'हिन्दी', english: 'Hindi', hreflang: 'hi', dir: 'ltr' },
	{ code: 'id', name: 'Bahasa Indonesia', english: 'Indonesian', hreflang: 'id', dir: 'ltr' },
	{ code: 'ms', name: 'Bahasa Melayu', english: 'Malay', hreflang: 'ms', dir: 'ltr' },
	{ code: 'vi', name: 'Tiếng Việt', english: 'Vietnamese', hreflang: 'vi', dir: 'ltr' },
	{ code: 'th', name: 'ไทย', english: 'Thai', hreflang: 'th', dir: 'ltr' },
	{ code: 'ja', name: '日本語', english: 'Japanese', hreflang: 'ja', dir: 'ltr' },
	{ code: 'ko', name: '한국어', english: 'Korean', hreflang: 'ko', dir: 'ltr' },
	{ code: 'zh', name: '简体中文', english: 'Chinese (Simplified)', hreflang: 'zh-Hans', dir: 'ltr' },
	{ code: 'zh-tw', name: '繁體中文', english: 'Chinese (Traditional)', hreflang: 'zh-Hant', dir: 'ltr' },
	{ code: 'cs', name: 'Čeština', english: 'Czech', hreflang: 'cs', dir: 'ltr' },
	{ code: 'ro', name: 'Română', english: 'Romanian', hreflang: 'ro', dir: 'ltr' },
	{ code: 'hu', name: 'Magyar', english: 'Hungarian', hreflang: 'hu', dir: 'ltr' },
	{ code: 'el', name: 'Ελληνικά', english: 'Greek', hreflang: 'el', dir: 'ltr' },
	{ code: 'sv', name: 'Svenska', english: 'Swedish', hreflang: 'sv', dir: 'ltr' },
	{ code: 'da', name: 'Dansk', english: 'Danish', hreflang: 'da', dir: 'ltr' },
	{ code: 'fi', name: 'Suomi', english: 'Finnish', hreflang: 'fi', dir: 'ltr' },
	{ code: 'nb', name: 'Norsk bokmål', english: 'Norwegian Bokmål', hreflang: 'nb', dir: 'ltr' }
];

export const LANGUAGE_BY_CODE = Object.fromEntries(LANGUAGES.map((l) => [l.code, l]));
