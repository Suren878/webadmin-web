import json
import sqlite3
import tempfile
import unittest
from datetime import date, timedelta
from pathlib import Path

import insights as i
import signals


class InsightTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cfg = dict(admin=tmp.name, state=tmp.name, server=1, site="demo", origin="https://example.org",
                        automation=dict(keywords=["Фраза", "No history"], competitors=["example.net"]))
        self.today = date(2026, 11, 12)
        self.end = (self.today - signals.EPOCH).days - 3
        self.data = dict(period={}, titles={}, links={}, search={})
        self.c = sqlite3.connect(self.root / "search.sqlite")
        self.addCleanup(self.c.close)
        self.c.executescript("""
            CREATE TABLE sites(site,origin,first,final);
            CREATE TABLE queries(site,day,page,country,query,impressions,clicks,pos);
        """)
        self.c.execute("INSERT INTO sites VALUES ('1/demo','https://example.org/',?,?)", (self.end-100, self.end))
        self.import_file = self.root / "editorial" / "1-demo.keywords.json"
        self.import_file.parent.mkdir()
        self.metrics = dict(server=1, site="demo", date=str(self.today), source="Sample", market="US",
                            rows=[dict(query="ФРАЗА", volume=0, difficulty=None)])

    def google(self):
        self.data["period"]["to"] = str(signals.EPOCH + timedelta(days=self.end))
        self.c.commit()
        return self.collect()["queries"]

    def collect(self, locked=()):
        result = i.collect(self.cfg, self.data, set(locked), self.today)
        self.assertLess(i.size(result), 200 * 1024)
        return result

    def test_weighted_search_all_languages_and_days(self):
        self.c.executemany("INSERT INTO queries VALUES (?,?,?,?,?,?,?,?)", [
            ("1/demo", self.end-55, "/", "US", "Фраза", 10, 0, 100),
            ("1/demo", self.end-28, "/", "US", "Фраза", 90, 8, 450),
            ("1/demo", self.end-1, "/", "US", "фраза", 10, 0, 10),
            ("1/demo", self.end, "/de/", "DE", "фраза", 5, 1, 25),
            ("1/demo", self.end, "/de/", "AT", "ФРАЗА", 15, 2, 45),
            ("1/demo", self.end+1, "/", "ES", "фраза", 40, 4, 280),
            ("1/demo", self.end-56, "/", "ES", "фраза", 40, 4, 280),
            ("2/demo", self.end, "/", "ES", "фраза", 40, 4, 280),
            ("1/demo", self.end, "https://other.example/x", "ES", "фраза", 40, 4, 280),
        ])
        result = self.google()
        self.assertEqual(result["coverage"], 56)
        row, missing = result["rows"]
        self.assertEqual(missing, {"query": "No history"})
        self.assertEqual(row["query"], "Фраза")
        self.assertEqual(row["previous"]["position"], 5.5)
        self.assertEqual(row["current"], dict(impressions=30, clicks=3, position=2.7, ctr=0.1, days=2))
        self.assertEqual(row["weeks"], [[10, 0, 10.0], None, None, [90, 8, 5.0], None, None, None, [30, 3, 2.7]])
        self.assertEqual(row["days"], [None]*26 + [[10, 0, 1.0], [20, 3, 3.5]])
        self.assertEqual(row["pages"], [["/de/", 20, 3, 3.5], ["/", 10, 0, 1.0]])
        self.assertNotIn("volume", row)
        self.c.execute("UPDATE sites SET first=?", (self.end - 30,))
        self.assertNotIn("previous", self.google()["rows"][0])

    def test_wrong_project_and_incomplete_day(self):
        for sql in ("UPDATE sites SET final=0", "UPDATE sites SET origin='https://other.example'"):
            self.c.execute(sql)
            with self.assertRaises(ValueError):
                self.google()
        self.data["period"]["to"] = str(self.today)
        with self.assertRaisesRegex(ValueError, "Incomplete"):
            self.collect()

    def test_import_precedence_and_no_gsc(self):
        (self.root / "keyword-metrics.json").write_text(json.dumps(self.metrics))
        result = self.collect()["queries"]
        self.assertEqual(result["coverage"], 0)
        self.assertEqual(result["external"]["market"], "US")
        self.assertEqual(result["rows"][0], dict(query="Фраза", volume=0, difficulty=None))
        self.import_file.write_text(json.dumps(dict(self.metrics, market="GLOBAL")))
        self.assertEqual(self.collect()["queries"]["external"]["market"], "GLOBAL")
        self.import_file.write_text("{}")
        self.assertTrue(self.collect()["queries"]["external"]["error"])

    def test_strict_import_do_not_leak_invalid_data(self):
        row = self.metrics["rows"][0]
        bad = [
            dict(site="other"), dict(server=True), dict(secret="hidden"), dict(source="\x00"), dict(market="xx"),
            dict(date="2026-11-13"), dict(date="20261101"), dict(rows=[]), dict(rows=[row] * 201),
            dict(rows=[row, dict(row, query="фраза")]), dict(rows=[42]), dict(market=1),
        ]
        for change in (dict(volume=None), dict(volume=True), dict(volume=1.5), dict(volume=-1), dict(extra=0),
                       dict(volume=10**10+1), dict(difficulty=101), dict(query="x"*121), dict(query=" ")):
            bad.append(dict(rows=[dict(row, **change)]))
        for change in bad:
            self.import_file.write_text(json.dumps(dict(self.metrics, **change)))
            self.assertEqual(self.collect()["queries"]["external"], {"error": True})
        for raw in ('{"duplicate":true,"duplicate":false}', '[' * 2000, ' ' * (i.MAX_FILE + 1), '"bad"'):
            self.import_file.write_text(raw)
            self.assertEqual(self.collect()["queries"]["external"], {"error": True})
        local = self.root / "keyword-metrics.json"
        local.write_text(json.dumps(self.metrics))
        self.import_file.unlink()
        self.import_file.symlink_to(local)
        self.assertEqual(self.collect()["queries"]["external"], {"error": True})

    def test_graph_groups_and_isolation(self):
        self.data.update(titles={"/a/": "Export images", "/b/": "Export images quickly",
                                 "/c/": "Export images now", "/d/": "PDF guide"},
                         links={"/a/": ["/c/", "/c/", "/de/", "/a/"], "/b/": [], "/c/": ["/a/"], "/d/": []})
        graph = self.collect(["/c/"])["map"]
        self.assertEqual((graph["edges"], graph["total"], graph["isolated"]), (2, 4, 2))
        nodes = graph["nodes"]
        self.assertTrue(nodes[0]["locked"])
        group, = graph["groups"]
        self.assertEqual(group["topic"], "export images")
        self.assertEqual([nodes[j]["path"] for j in group["members"]], ["/a/", "/b/"])
        self.assertEqual(nodes[group["hub"]]["links"], [0])
        self.assertEqual(group["missing"], [2])

    def history(self, ago, items, status="ok"):
        path = self.root / "history" / f"{self.today - timedelta(days=ago)}-competitor.json"
        path.parent.mkdir(exist_ok=True)
        path.write_text(json.dumps(dict(status=status, items=items)))

    def test_competitor_history_repeated_sources_and_untrusted_urls(self):
        self.data["titles"] = {"/a/": "Export images safely"}
        row = dict(keyword="export images", title="How to export images", detail="Details",
                   evidence=["https://www.example.net/export"])
        self.history(90, [row])
        self.history(30, [row, row])
        self.history(21, [row], "error")
        self.history(12, [
            dict(row, evidence=["https://example.org/export"]),
            dict(row, evidence=["https://foo.local/export"]),
            dict(row, evidence=["javascript:alert(1)"]),
        ])
        self.history(0, [dict(row, signal="Observation", angle="Approach"), dict(row, evidence=["https://new.org/a"])])
        self.history(-1, [row])
        result = self.collect(["/a/"])["competitors"]
        self.assertEqual([r.get("fresh") for r in result["runs"]], [1, 0, None, 1])
        new, repeat, first = result["items"]
        self.assertNotIn("previous", first)
        self.assertNotIn("previous", new)
        self.assertEqual(repeat["previous"], first["date"])
        self.assertEqual(repeat["host"], "example.net")
        self.assertTrue(repeat["similar"]["locked"])
        self.assertEqual(repeat["angle"], "Approach")
        self.assertEqual(first["detail"], "Details")

    def test_large_report_retains_tracked_phrases_and_real_link_counts(self):
        self.cfg["automation"]["keywords"] = [f"tracked {n}" for n in range(50)]
        queries = self.cfg["automation"]["keywords"] + [f"popular {n}" for n in range(90)]
        self.c.executemany("INSERT INTO queries VALUES ('1/demo',?,?,'US',?,10000,500,111200)", [
            (self.end-n, "/" + "z"*250, q) for q in queries for n in range(56)
        ])
        self.data["titles"] = {f"/{n}/": "Page " + str(n) for n in range(800)}
        self.data["links"] = {p: list(self.data["titles"])[:60] for p in self.data["titles"]}
        for ago in range(90):
            self.history(ago, [dict(keyword="export", title="Export", detail="Repeat " * 70,
                                    evidence=[f"https://example.net/{n}"]) for n in range(3)])
        rows = self.google()["rows"]
        self.assertEqual([r["query"] for r in rows[:50]], self.cfg["automation"]["keywords"])
        result = self.collect()
        self.assertTrue(result["competitors"]["partial"])
        self.assertEqual(result["map"]["nodes"][0]["incoming"], 799)
        self.assertLess(len(result["map"]["nodes"]), result["map"]["total"])


if __name__ == "__main__":
    unittest.main()
