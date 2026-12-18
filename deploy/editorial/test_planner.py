import os
import tempfile
import time
import unittest
from datetime import date, timedelta
from pathlib import Path
from unittest.mock import patch

import planner as p
import reviewers
from checkpoints import due
from public_check import Page
from reviewers import validate


class EditorialTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.pairs = [{"src": "/guides/a/", "target": "/guides/b/", "control": "/guides/c/"}]
        self.cfg = {"state": str(self.folder), "pairs": self.pairs}
        self.src, self.target, self.control = self.pairs[0].values()
        self.today = date.today()
        self.data = {
            "pages": {u: {"version": 1} for u in self.pairs[0].values()},
            "inspections": {u: {"checked": int(time.time())} for u in self.pairs[0].values()},
            "states": {self.src: "indexed", self.target: "unknown", self.control: "unknown"},
            "search": {},
            "outcomes": {},
            "period": {},
            "links": {self.src: [], self.target: [], self.control: []},
        }

    def test_graph(self):
        text = "[x](article:b) [z](/guides/b/#c) ![image](/guides/c/) [wrong](https://other.example/guides/c/)"
        pages = {self.src: {"body": text}, self.target: {"body": "a" * 170}, self.control: {"body": "a" * 170}}
        links, repeated = p.graph(pages, "https://example.org")
        self.assertEqual(links[self.src], [self.target])
        self.assertEqual(repeated, [[self.target, self.control]])

    def test_labels(self):
        self.assertEqual(p.status(None), "unchecked")
        self.assertEqual(p.status({"verdict": "ERROR"}), "errors")
        self.assertEqual(p.status({"verdict": "NEUTRAL", "coverage": "URL is unknown to Google"}), "unknown")
        self.assertEqual(p.status({"verdict": "NEUTRAL", "coverage": "Crawled - currently not indexed"}), "crawled")

    def test_checkpoints(self):
        path = self.folder / "baseline.json"
        p.capture_baseline(self.pairs, self.data, path, self.today)
        with self.assertRaises(ValueError):
            p.capture_baseline(self.pairs, self.data, path, self.today)
        self.assertFalse(p.pilot(self.cfg, self.data, self.folder, self.today)["start"])
        self.data["links"][self.src].append(self.target)
        pilot = p.pilot(self.cfg, self.data, self.folder, self.today)
        self.assertEqual(pilot["start"], str(self.today))
        self.assertEqual([x["day"] for x in pilot["checks"]], [14, 28, 56, 90])
        self.assertFalse(due(self.cfg, self.today))
        later = self.today + timedelta(days=14)
        self.assertEqual(len(due(self.cfg, later)), 3)
        self.assertFalse(p.pilot(self.cfg, self.data, self.folder, later)["checks"][0]["done"])
        for val in self.data["inspections"].values():
            val["checked"] += 14 * 86400
        self.data["states"][self.target] = "indexed"
        latest = p.pilot(self.cfg, self.data, self.folder, later)
        self.assertTrue(latest["checks"][0]["done"])
        self.assertEqual(latest["pairs"][0]["targetBefore"], "Неизвестен")
        self.assertEqual(latest["pairs"][0]["targetNow"], "В индексе")
        self.assertFalse(due(self.cfg, later))
        self.data["pages"][self.target]["version"] += 1
        self.data["links"][self.target] = [self.control]
        changed = p.pilot(self.cfg, self.data, self.folder, later)["pairs"][0]
        self.assertEqual(changed["changed"], [self.target])
        self.assertEqual(changed["additional"], [self.target])

    def test_bad_pair(self):
        for state in ("errors", "indexed", "discovered"):
            self.data["states"][self.control] = state
            with self.assertRaises(ValueError):
                p.capture_baseline(self.pairs, self.data, self.folder / "baseline.json", self.today)
        self.data["states"][self.control] = "unknown"
        self.data["links"][self.src].append(self.control)
        with self.assertRaises(ValueError):
            p.capture_baseline(self.pairs, self.data, self.folder / "baseline.json", self.today)

    def test_review_validation(self):
        def item(p, o):
            return {"path": p, "related": o, "title": "Title", "detail": "Details"}

        items = [
            item("//bad.host/a", ""),
            item(self.src, "https://bad.host/"),
            item(self.src, self.src),
            item(self.src, self.target),
            item(self.src, self.target),
        ]
        for batch, expected in [(items[:3], 0), (items[3:], 1)]:
            v = validate("editor", {"items": batch, "summary": ""}, self.data["pages"], self.data["links"])
            self.assertEqual(len(v["items"]), expected)

    def test_review_sends_only_the_public_profile(self):
        cfg = {"origin": "https://example.org", "profile": {
            "facts": ["Works offline", "api_key: abc"], "goal": "Bearer abcdef", "audience": "Editors",
            "voice": "Calm", "avoid": ["10.0.0.7 staging"], "paused": False, "notes": "private",
        }}
        data = dict(self.data, titles={self.src: "A"}, samples={self.src: "Text"}, metrics={})
        with patch("reviewers.invoke", return_value={"summary": "", "items": []}) as invoke:
            for role in ("research", "editor"):
                reviewers.review(cfg, role, data, set(), self.today)
                self.assertEqual(invoke.call_args.args[1]["profile"],
                                 {"facts": ["Works offline"], "audience": "Editors", "voice": "Calm", "avoid": []})

    def test_admin_folder_is_written_without_following_links(self):
        cfg = {"admin": str(self.folder), "server": 1, "site": "demo"}
        folder = self.folder / "editorial"
        plan = folder / "1-demo.json"
        self.assertFalse(p.save_admin(cfg, ".json", {"a": 1}))
        self.assertFalse(folder.exists())
        self.assertTrue(p.save_admin(cfg, ".json", {"a": 1}, create=True))
        self.assertEqual(p.read(plan), {"a": 1})
        outside = self.folder / "outside"
        outside.mkdir()
        (outside / "kept").write_text("root's file")
        plan.unlink()
        plan.symlink_to(outside / "kept")
        self.assertTrue(p.save_admin(cfg, ".json", {"b": 2}))
        self.assertFalse(plan.is_symlink())
        self.assertEqual(p.read(plan), {"b": 2})
        self.assertEqual(os.listdir(folder), ["1-demo.json"])
        # The web process swaps its folder for a link: nothing is written through it.
        folder.rename(self.folder / "moved")
        folder.symlink_to(outside)
        for create in (False, True):
            with self.assertRaises(OSError):
                p.save_admin(cfg, ".json", {"c": 3}, create=create)
        self.assertEqual(os.listdir(outside), ["kept"])
        self.assertEqual((outside / "kept").read_text(), "root's file")

    def test_html_outside_article_is_not_a_pilot_link(self):
        page = Page()
        page.feed(
            '<link rel="canonical" href="https://example.org/"><article><a href="/in/">In</a></article><a href="/out/">Out</a>'
        )
        self.assertEqual(page.links, ["/in/"])
        self.assertEqual(page.canonicals, ["https://example.org/"])


if __name__ == "__main__":
    unittest.main()
