"""Verify the fixed pilot paths from the operator configuration on the public site."""

import argparse
import time
from html.parser import HTMLParser
from pathlib import Path
from urllib.request import HTTPRedirectHandler, Request, build_opener

from planner import read, save


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


class Page(HTMLParser):
    def __init__(self):
        super().__init__()
        self.article = False
        self.found = False
        self.links = []
        self.canonicals = []
        self.noindex = False

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if tag == "article":
            self.found = self.article = True
        if tag == "a" and self.article:
            self.links.append(a.get("href"))
        if tag == "link" and a.get("rel") == "canonical":
            self.canonicals.append(a.get("href"))
        if tag == "meta" and a.get("name") in ("robots", "googlebot") and "noindex" in a.get("content", "").lower():
            self.noindex = True

    def handle_endtag(self, tag):
        if tag == "article":
            self.article = False


def verify(cfg, after):
    origin = cfg["origin"]
    fetch = build_opener(NoRedirect)
    results = {}
    for pair in cfg["pairs"]:
        for role, path in pair.items():
            url = origin + path
            with fetch.open(Request(url, headers={"User-Agent": "WebAdmin-Editorial/1.0"}), timeout=15) as response:
                parsed = Page()
                parsed.feed(response.read(2_000_000).decode())
                ok = (
                    response.status == 200
                    and parsed.found
                    and not parsed.noindex
                    and parsed.canonicals == [url]
                    and "noindex" not in response.headers.get("X-Robots-Tag", "").lower()
                )
            count = parsed.links.count(pair["target"]) + parsed.links.count(origin + pair["target"])
            if role == "src":
                ok = (
                    ok
                    and count == int(after)
                    and not {pair["control"], origin + pair["control"]}.intersection(parsed.links)
                )
            results[path] = {"ok": ok, "articleLinks": parsed.links, "checked": int(time.time())}
            time.sleep(0.15)
    return results


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("config", type=Path)
    p.add_argument("--after", action="store_true")
    args = p.parse_args()
    cfg = read(args.config)
    results = verify(cfg, args.after)
    errors = [path for path, v in results.items() if not v["ok"]]
    save(Path(cfg["state"]) / ("public-after.json" if args.after else "public-before.json"), results)
    print("Public HTML", len(results), "checked, failed", errors)
    raise SystemExit(bool(errors))
