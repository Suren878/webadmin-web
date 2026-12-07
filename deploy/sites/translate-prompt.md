Translate the websites. Follow the translating section of AGENTS.md ("Translating the site" or "Translating the sites") exactly:
run `npm run translate:plan`, write every job in .translate/queue.json in queue order,
run `npm run translate:verify` after each language and fix what it reports, and stop when
the queue is done and verify passes. Write only files under sites/*/messages/, sites/*/content/
and .translate/articles/.
