// Every language the sites can be published in. A site picks its own in site.config.js
// (`languages`); this file has no site settings, so Node scripts can import it as well.

/** @type {{ code: string, name: string, english: string, hreflang: string, dir: 'ltr' | 'rtl', og: string }[]} */
export const LANGUAGES = [
	{ code: 'en', name: 'English', english: 'English', hreflang: 'en', dir: 'ltr', og: 'en_US' },
	{ code: 'es', name: 'Español', english: 'Spanish', hreflang: 'es', dir: 'ltr', og: 'es_ES' },
	{ code: 'pt', name: 'Português', english: 'Portuguese (Brazil)', hreflang: 'pt', dir: 'ltr', og: 'pt_BR' },
	{ code: 'fr', name: 'Français', english: 'French', hreflang: 'fr', dir: 'ltr', og: 'fr_FR' },
	{ code: 'de', name: 'Deutsch', english: 'German', hreflang: 'de', dir: 'ltr', og: 'de_DE' },
	{ code: 'it', name: 'Italiano', english: 'Italian', hreflang: 'it', dir: 'ltr', og: 'it_IT' },
	{ code: 'nl', name: 'Nederlands', english: 'Dutch', hreflang: 'nl', dir: 'ltr', og: 'nl_NL' },
	{ code: 'pl', name: 'Polski', english: 'Polish', hreflang: 'pl', dir: 'ltr', og: 'pl_PL' },
	{ code: 'ru', name: 'Русский', english: 'Russian', hreflang: 'ru', dir: 'ltr', og: 'ru_RU' },
	{ code: 'uk', name: 'Українська', english: 'Ukrainian', hreflang: 'uk', dir: 'ltr', og: 'uk_UA' },
	{ code: 'tr', name: 'Türkçe', english: 'Turkish', hreflang: 'tr', dir: 'ltr', og: 'tr_TR' },
	{ code: 'ar', name: 'العربية', english: 'Arabic', hreflang: 'ar', dir: 'rtl', og: 'ar_AR' },
	{ code: 'he', name: 'עברית', english: 'Hebrew', hreflang: 'he', dir: 'rtl', og: 'he_IL' },
	{ code: 'hi', name: 'हिन्दी', english: 'Hindi', hreflang: 'hi', dir: 'ltr', og: 'hi_IN' },
	{ code: 'id', name: 'Bahasa Indonesia', english: 'Indonesian', hreflang: 'id', dir: 'ltr', og: 'id_ID' },
	{ code: 'ms', name: 'Bahasa Melayu', english: 'Malay', hreflang: 'ms', dir: 'ltr', og: 'ms_MY' },
	{ code: 'vi', name: 'Tiếng Việt', english: 'Vietnamese', hreflang: 'vi', dir: 'ltr', og: 'vi_VN' },
	{ code: 'th', name: 'ไทย', english: 'Thai', hreflang: 'th', dir: 'ltr', og: 'th_TH' },
	{ code: 'ja', name: '日本語', english: 'Japanese', hreflang: 'ja', dir: 'ltr', og: 'ja_JP' },
	{ code: 'ko', name: '한국어', english: 'Korean', hreflang: 'ko', dir: 'ltr', og: 'ko_KR' },
	{ code: 'zh', name: '简体中文', english: 'Chinese (Simplified)', hreflang: 'zh-Hans', dir: 'ltr', og: 'zh_CN' },
	{ code: 'zh-tw', name: '繁體中文', english: 'Chinese (Traditional)', hreflang: 'zh-Hant', dir: 'ltr', og: 'zh_TW' },
	{ code: 'cs', name: 'Čeština', english: 'Czech', hreflang: 'cs', dir: 'ltr', og: 'cs_CZ' },
	{ code: 'ro', name: 'Română', english: 'Romanian', hreflang: 'ro', dir: 'ltr', og: 'ro_RO' },
	{ code: 'hu', name: 'Magyar', english: 'Hungarian', hreflang: 'hu', dir: 'ltr', og: 'hu_HU' },
	{ code: 'el', name: 'Ελληνικά', english: 'Greek', hreflang: 'el', dir: 'ltr', og: 'el_GR' },
	{ code: 'sv', name: 'Svenska', english: 'Swedish', hreflang: 'sv', dir: 'ltr', og: 'sv_SE' },
	{ code: 'da', name: 'Dansk', english: 'Danish', hreflang: 'da', dir: 'ltr', og: 'da_DK' },
	{ code: 'fi', name: 'Suomi', english: 'Finnish', hreflang: 'fi', dir: 'ltr', og: 'fi_FI' },
	{ code: 'nb', name: 'Norsk bokmål', english: 'Norwegian Bokmål', hreflang: 'nb', dir: 'ltr', og: 'nb_NO' }
];

export const LANGUAGE_BY_CODE = Object.fromEntries(LANGUAGES.map((l) => [l.code, l]));
