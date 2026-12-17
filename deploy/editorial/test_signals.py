import json
import sqlite3
import tempfile
import unittest
from datetime import date, timedelta
from pathlib import Path

import signals


class SignalTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        db = self.root / "search.sqlite"
        self.cfg = dict(
            admin=self.root, visits=db, content=db, state=self.root, site="demo", server=1,
            origin="https://example.org", type="guides", language="en", goalEvent="success",
        )
        self.today = date(2026, 12, 1)
        self.end = (self.today - signals.EPOCH).days - 2
        self.a, self.b, self.locked = "/guides/a/", "/guides/b/", "/guides/c/"
        self.translation = "/de/guides/a/"
        self.data = {
            "period": {"to": self.iso(self.end)}, "search": {}, "outcomes": {},
            "titles": {self.a: "Export images", self.b: "Export images for print", self.locked: "Export images online"},
            "pages": {p: dict(article=i, version=1) for i, p in enumerate((self.a, self.b, self.locked))},
            "links": {p: [] for p in (self.a, self.b, self.locked)},
        }
        self.c = sqlite3.connect(db)
        self.addCleanup(self.c.close)
        self.c.executescript("""
            CREATE TABLE sites(site,origin,first,final);
            CREATE TABLE pages(site,day,page,impressions,clicks);
            CREATE TABLE queries(site,day,page,country,query,impressions,clicks,pos);
            CREATE TABLE sessions(site,started INTEGER,id,entry,entry_lang);
            CREATE TABLE hits(site,ts INTEGER,session,kind,name);
            CREATE TABLE articles(id,published,site,type,status);
        """)
        self.c.execute("INSERT INTO sites VALUES (?,?,?,?)", ("1/demo", self.cfg["origin"], self.end-300, self.end))

    def iso(self, day):
        return str(signals.EPOCH + timedelta(days=day))

    def collect(self):
        self.c.commit()
        self.data["strategy"] = signals.collect(self.cfg, self.data, {self.locked}, self.today)
        json.dumps(self.data["strategy"], allow_nan=False)
        return self.data["strategy"]

    def analyze(self, role):
        return signals.analyze(self.cfg, role, self.data, {self.locked}, self.today)

    def test_locked_or_no_data(self):
        locked = set(self.data["titles"])
        self.data["strategy"] = signals.collect({}, self.data, locked, self.today)
        self.assertFalse(any(self.data["strategy"].values()))
        for role in signals.ROLES:
            result = signals.analyze({}, role, self.data, locked, self.today)
            self.assertEqual(result["items"], [])
        self.data["period"] = {}
        self.assertTrue(self.collect()["clusters"])
        self.assertEqual(self.analyze("strategist")["items"], [])

    def test_clusters_and_empty_search(self):
        evidence = self.collect()
        self.assertEqual(evidence["clusters"], [
            dict(topic="export images", size=2, path=self.a, related=self.b, missing=1)
        ])
        self.assertEqual(self.analyze("architect")["items"][0]["related"], self.b)
        self.assertEqual(self.analyze("overlap")["items"], [])
        self.assertEqual(self.analyze("strategist")["items"], [])
        self.data["links"][self.a] = [self.b]
        self.collect()
        self.assertEqual(self.analyze("architect")["items"], [])

    def test_actual_query_and_country_overlap_only(self):
        for day in (self.end-27, self.end):
            for p in (self.a, self.b, self.locked, self.translation):
                self.c.execute("INSERT INTO queries VALUES ('1/demo',?,?,'us','private phrase',2,1,6)", (day, p))
        self.c.executemany("INSERT INTO queries VALUES (?,?,?,?,?,6,0,66)", [
            ("1/demo", self.end, self.a, "de", "private phrase"),
            ("1/demo", self.end, self.a, "uk", "different markets"),
            ("1/demo", self.end, self.b, "ca", "different markets"),
            ("1/demo", self.end-28, self.b, "de", "private phrase"),
            ("1/demo", self.end+1, self.b, "de", "private phrase"),
            ("2/demo", self.end, self.b, "de", "private phrase"),
        ])
        evidence = self.collect()
        self.assertEqual(evidence["opportunities"][0], dict(
            path=self.a, query="private phrase", clicks=2, impressions=10, days=2, position=7.8,
        ))
        self.assertEqual(evidence["overlap"], [
            dict(path=self.a, related=self.b, shared=1, impressions=4, otherImpressions=4, days=2)
        ])
        for role in signals.ROLES:
            self.assertNotIn("private phrase", json.dumps(self.analyze(role)))
        self.assertEqual(self.analyze("overlap")["items"][0]["priority"], 2)

    def test_overlap_does_not_depend_on_top_queries(self):
        self.c.executemany("INSERT INTO queries VALUES ('1/demo',?,?,'us',?,6,0,66)", [
            (self.end, self.a, f"unique phrase {i}") for i in range(120)
        ])
        for path in (self.a, self.b):
            self.c.execute("INSERT INTO queries VALUES ('1/demo',?,?,'us','rare',1,0,4)", (self.end, path))
        evidence = self.collect()
        self.assertEqual(len(evidence["opportunities"]), 100)
        self.assertEqual(evidence["overlap"][0]["shared"], 1)
        self.assertEqual(self.analyze("overlap")["items"][0]["priority"], 3)

    def measure(self, day, impressions, clicks):
        self.c.execute("INSERT INTO pages VALUES ('1/demo',?,?,?,?)", (day, self.a, impressions, clicks))

    def test_impact_excludes_day_of_edit_and_matches_prior_version(self):
        edit = self.end - 90
        self.data["pages"][self.a].update(version=2, updated=self.iso(edit) + "T12:00:00Z")
        self.c.execute("INSERT INTO articles VALUES (0,?,'demo','guides','published')", (self.iso(edit-100),))
        for day in range(edit-90, self.end + 1):
            self.measure(day, 1000 if day == edit else (10 if day < edit else 5), 1)
        prior = {"pages": {self.a: {"article": 0, "version": 1}}, "tasks": [{"id": "suggestion", "path": self.a}]}
        (self.root / "daily").mkdir()
        snapshot = self.root / "daily" / (self.iso(edit-1) + ".json")
        snapshot.write_text(json.dumps(prior))
        evidence = self.collect()
        self.assertEqual([r["days"] for r in evidence["impact"]], [7, 14, 30, 90])
        for r in evidence["impact"]:
            self.assertEqual(r["tasks"], ["suggestion"])
            self.assertEqual(r["before"]["impressions"], 10 * r["days"])
            self.assertEqual(r["after"]["impressions"], 5 * r["days"])
            self.assertIsNone(r["after"]["goals"])
        self.assertIn("90", self.analyze("strategist")["items"][0]["title"])
        prior["pages"][self.a]["article"] = 42
        snapshot.write_text(json.dumps(prior))
        self.assertFalse(self.collect()["impact"][0]["tasks"])
        self.c.execute("UPDATE sites SET first=?", (edit-20,))
        self.assertEqual([r["days"] for r in self.collect()["impact"]], [7, 14])
        self.c.execute("UPDATE articles SET published=?", (self.iso(edit-6),))
        self.assertFalse(self.collect()["impact"])

    def test_session_goals_independent_from_search(self):
        for day in range(self.end-55, self.end+1):
            t = day * 86400
            self.c.execute("INSERT INTO sessions VALUES ('demo',?,?,?,'en')", (t, day, self.a))
            self.c.execute("INSERT INTO sessions VALUES ('demo',?,?,?,'de')", (t, -day, self.a))
            if day < self.end-27:
                for _ in range(2):
                    self.c.execute("INSERT INTO hits VALUES ('demo',?,?,1,'success')", (t, day))
            self.c.execute("INSERT INTO hits VALUES ('demo',?,?,1,'wrong')", (t, day))
            self.c.execute("INSERT INTO hits VALUES ('other',?,?,1,'success')", (t, day))
        evidence = self.collect()
        trend = evidence["trends"][0]
        self.assertEqual(trend["before"], dict(impressions=0, clicks=0, sessions=28, goals=28))
        self.assertEqual(trend["after"], dict(impressions=0, clicks=0, sessions=28, goals=0))
        self.assertEqual(evidence["adjustments"][0]["priority"], 1)
        self.assertIn("всем источникам", self.analyze("strategist")["items"][0]["detail"])
        self.c.execute("DELETE FROM sessions WHERE started=?", (self.end*86400,))
        self.assertFalse(self.collect()["trends"])

    def test_complete_comparison_and_priority(self):
        for day in range(self.end-55, self.end+1):
            self.measure(day, 5 if day < self.end-27 else 2, 0)
        evidence = self.collect()
        self.assertEqual(evidence["adjustments"][0]["priority"], 1)
        self.assertEqual(self.analyze("strategist")["items"][0]["path"], self.a)
        self.c.execute("UPDATE pages SET impressions=8 WHERE day>=?", (self.end-27,))
        self.assertEqual(self.collect()["adjustments"][0]["priority"], 2)
        self.c.execute("UPDATE pages SET impressions=1")
        self.assertFalse(self.collect()["adjustments"])

    def test_priority_conflicting_sources_and_rate_threshold(self):
        a = dict(impressions=100, clicks=3, sessions=20, goals=3)
        b = dict(impressions=200, clicks=3, sessions=20, goals=2)
        row = dict(path=self.a, days=28, before=a, after=b)
        result = signals.adjustment(row)
        self.assertEqual((result["metric"], result["priority"]), ("goals", 1))
        b["sessions"] = 19
        self.assertEqual(signals.adjustment(row)["metric"], "impressions")


if __name__ == "__main__":
    unittest.main()
