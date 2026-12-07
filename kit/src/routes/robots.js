// GET for the site's src/routes/robots.txt/+server.js. Every crawler is welcome, AI search and
// answer engines included; the named groups make that explicit (a crawler follows only the most
// specific group that names it, so each group repeats the rules).
import { SITE } from '../site.js';

const BOTS = [
	'Googlebot', 'Google-Extended', 'Bingbot', 'YandexBot', 'YandexAdditional', 'Baiduspider', 'Yeti', 'DuckDuckBot', 'DuckAssistBot', 'Applebot', 'Applebot-Extended',
	'OAI-SearchBot', 'ChatGPT-User', 'GPTBot', 'Claude-SearchBot', 'Claude-User', 'ClaudeBot', 'PerplexityBot', 'Perplexity-User', 'Amazonbot', 'CCBot', 'meta-externalagent', 'MistralAI-User', 'cohere-ai'
];
// tracking parameters that don't change the page: Yandex indexes the address without them
const CLEAN_PARAMS = 'utm_source&utm_medium&utm_campaign&utm_content&utm_term&ref&fbclid&gclid&yclid';

export function GET() {
	const rules = 'Allow: /\nDisallow: /admin\n';
	const body = [
		`# ${SITE.name}: everyone may read and cite this site.\nUser-agent: *\n${rules}`,
		`${BOTS.map((b) => `User-agent: ${b}`).join('\n')}\n${rules}`,
		`User-agent: Yandex\n${rules}Clean-param: ${CLEAN_PARAMS}\n`,
		`Sitemap: ${SITE.origin}/sitemap.xml\n`
	].join('\n');
	return new Response(body, { headers: { 'Content-Type': 'text/plain' } });
}
