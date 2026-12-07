// GET for the site's src/routes/[key=indexnow].txt/+server.js: the IndexNow key file. Search
// engines fetch it to check that `site-indexnow` speaks for this site.
import { SITE } from '../site.js';

export function GET() {
	return new Response(SITE.indexNowKey ?? '', { headers: { 'Content-Type': 'text/plain; charset=utf-8' } });
}
