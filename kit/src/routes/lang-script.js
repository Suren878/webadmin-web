// GET for the site's src/routes/lang.js/+server.js: a tiny script loaded first in <head>. On a page
// in the default language it moves a visitor to the version in their language (the one they chose
// on the site before, else their browser's), when that version exists. Search engines and other
// bots, and visitors already walking around the site, are left where they are.
import { SITE } from '../site.js';
import { LOCALE_BY_CODE, DEFAULT_LOCALE } from '../locales.js';

/** Browser language tag → our hreflang, lower case: zh-TW → zh-hant, pt-BR → pt, no → nb. */
export const NORMALIZE = `function(l){l=String(l).toLowerCase();if(/^zh-(tw|hk|mo|hant)/.test(l))return'zh-hant';if(/^zh/.test(l))return'zh-hans';if(/^(no|nn|nb)(-|$)/.test(l))return'nb';return l.split('-')[0]}`;

export function GET() {
	const key = `${SITE.id}.lang`;
	const def = LOCALE_BY_CODE[DEFAULT_LOCALE].hreflang.toLowerCase();
	const js = `(function(){try{var d=document,n=navigator,norm=${NORMALIZE};
if(/bot|crawl|spider|slurp|yeti|lighthouse|inspectiontool|headless|preview/i.test(n.userAgent))return;
if((d.documentElement.lang||'').toLowerCase()!=='${def}')return;
if(d.referrer&&new URL(d.referrer).origin===location.origin)return;
var a={};d.querySelectorAll('link[rel=alternate][hreflang]').forEach(function(l){var c=l.hreflang.toLowerCase();if(c!=='x-default'&&!a[c])a[c]=new URL(l.href).pathname});
var w=[];try{var s=localStorage.getItem('${key}');if(s)w.push(s)}catch(e){}
(n.languages||[n.language]).forEach(function(l){if(l)w.push(norm(l))});
for(var i=0;i<w.length;i++){if(w[i]==='${def}')return;if(a[w[i]]&&a[w[i]]!==location.pathname){location.replace(a[w[i]]+location.search+location.hash);return}}
}catch(e){}})();
`;
	return new Response(js, { headers: { 'Content-Type': 'text/javascript; charset=utf-8' } });
}
