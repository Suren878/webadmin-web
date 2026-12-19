import os
import subprocess
import tempfile
import unittest
from datetime import date, timedelta
from pathlib import Path
from unittest.mock import patch

import planner
import reviewers
import strategy as s


class StrategyTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cfg = {
            "admin": tmp.name,
            "state": tmp.name,
            "server": 1,
            "site": "demo",
            "type": "tips",
            "language": "en",
            "origin": "https://example.org",
            "profile": {"goal": "done"},
            "agents": True,
            "strategy": True,
        }
        self.cfg = s.settings(self.cfg, {})
        self.today = date.today()
        self.data = {"titles": {}, "pages": {}, "links": {}, "strategy": {"opportunities": []}}
        self.idea = {
            "title": "How to verify a portrait",
            "keyword": "verify portrait",
            "detail": "Check the author",
            "evidence": ["https://docs.example.com/photo"],
        }
        self.result = {"name": "Editor", "items": [self.idea]}
        self.id = s.keyword_id(self.idea["keyword"])
        self.edits = {self.id: {"status": "approved", "date": str(self.today), "ticket": 2}}
        self.path = s.in_admin(self.cfg, ".state.json")
        self.save(self.edits)

    def save(self, edits, **fields):
        planner.save(self.path, dict(site="demo", server=1, decisions=edits, **fields))

    def queue(self, previous=None, edits=None):
        return s.queue(self.cfg, self.data, set(), self.today, previous or [], [self.result], edits or {})

    def test_calendar_retains_brief_and_date_across_refresh(self):
        old, tasks = self.queue()
        self.assertEqual(tasks[0]["id"], self.id)
        self.assertNotIn("impressions", tasks[0])
        self.idea["title"] = "Changed by another run"
        self.edits[self.id]["date"] = str(self.today + timedelta(days=9))
        entries, tasks = self.queue(old, self.edits)
        self.assertEqual(len(entries), 1)
        self.assertEqual(tasks[0]["date"], self.edits[self.id]["date"])
        self.assertEqual(tasks[0]["title"], "How to verify a portrait")
        self.assertEqual(tasks[0]["draftTicket"], 2)
        self.data["titles"]["/tips/portrait/"] = tasks[0]["title"]
        self.assertFalse(self.queue(entries, self.edits)[1])

    def test_permanent_decline_and_scope(self):
        self.assertFalse(self.queue(edits={self.id: {"status": "declined"}})[1])
        self.cfg["server"] = 2
        self.assertEqual(s.decisions(self.cfg), {})
        self.path.replace(s.in_admin(self.cfg, ".state.json"))
        with self.assertRaises(ValueError):
            s.decisions(self.cfg)

    def test_closed_state_file(self):
        self.path.unlink()
        self.path.symlink_to(self.root / "missing")
        with self.assertRaises(OSError):
            s.decisions(self.cfg)
        self.path.unlink()
        os.mkfifo(self.path)
        with self.assertRaises(ValueError):
            s.decisions(self.cfg)

    def test_pause_no_calls_and_server_config_is_never_overridden(self):
        cfg = s.settings(self.cfg, {"profile": {"paused": True, "state": "/somewhere", "goal": "other"}})
        self.assertEqual(cfg["state"], str(self.root))
        self.assertEqual(cfg["profile"]["goal"], "other")
        with (
            patch("discovery.discover") as discover,
            patch("strategy.prepare") as prepare,
            patch(
                "signals.collect",
                return_value={"adjustments": [], "clusters": [], "overlap": [], "impact": [], "opportunities": []},
            ),
        ):
            for role in ("keyword", "writer"):
                s.build(cfg, role, self.data, set(), self.today, {"agents": []}, [], True)
            discover.assert_not_called()
            prepare.assert_not_called()

    def test_writer_requires_approval_and_single_attempt(self):
        _, pending = self.queue()
        _old, tasks = self.queue(self.queue()[0], self.edits)
        with patch("strategy.compose", return_value={"body": "Approved text"}) as compose:
            self.assertTrue(s.prepare(self.cfg, pending, self.today, self.data, True))
            self.assertTrue(s.prepare(self.cfg, tasks, self.today, self.data, False))
            compose.assert_not_called()
            for day in (self.today, self.today, self.today + timedelta(days=1)):
                self.assertTrue(s.prepare(self.cfg, tasks, day, self.data, True))
            self.assertEqual(compose.call_count, 1)
        draft = planner.read(self.root / "drafts" / (self.id + ".json"))
        self.assertEqual((draft["body"], draft["ticket"]), ("Approved text", 2))

    def test_withdrawn_while_writing(self):
        _, tasks = self.queue(self.queue()[0], self.edits)

        def cancel(*_):
            self.save({})
            return {"body": "Cancelled text"}

        with patch("strategy.compose", side_effect=cancel):
            self.assertTrue(s.prepare(self.cfg, tasks, self.today, self.data, True))
        self.assertFalse((self.root / "drafts").exists())

    def test_failure_before_the_model_does_not_spend_the_day(self):
        _, tasks = self.queue(self.queue()[0], self.edits)
        marker = self.root / "history" / f"{self.today}-writer.json"
        draft = self.root / "drafts" / (self.id + ".json")
        failed = subprocess.CompletedProcess([], 1, stderr="")
        with patch("reviewers.subprocess.run", return_value=failed) as run:
            # An invalid language stops compose() before it asks a model.
            self.assertFalse(s.prepare(dict(self.cfg, language="?"), tasks, self.today, self.data, True))
            run.assert_not_called()
            self.assertFalse(marker.exists())
            self.assertTrue(planner.read(draft)["error"])
            # The model was asked and failed: that is the day's attempt.
            self.assertFalse(s.prepare(self.cfg, tasks, self.today, self.data, True))
            run.assert_called_once()
            self.assertEqual(planner.read(marker)["status"], "error")
            self.assertTrue(s.prepare(self.cfg, tasks, self.today, self.data, True))
            run.assert_called_once()

    def test_review_blocks_and_invalid_slugs(self):
        _, tasks = self.queue(self.queue()[0], self.edits)
        draft = {
            "slug": "valid-path",
            "description": "About a file",
            "h1": "Portrait",
            "lead": "Look",
            "body": "word " * 100,
            "faq": [],
        }
        with (
            patch("reviewers.invoke", side_effect=[draft, {"accept": False}]),
            self.assertRaisesRegex(ValueError, "review failed"),
        ):
            s.compose(self.cfg, tasks[0], self.data)
        for change in ({"slug": "../bad"}, {"body": "<script>" * 100}, {"slug": "live"}):
            self.data["pages"]["/tips/live/"] = {}
            with patch("reviewers.invoke", return_value=dict(draft, **change)), self.assertRaises(ValueError):
                s.compose(self.cfg, tasks[0], self.data)

    def test_writer_and_proofreader_get_the_facts_and_a_contradiction_rejects_the_draft(self):
        _, tasks = self.queue(self.queue()[0], self.edits)
        self.cfg["profile"]["facts"] = ["Files up to 200 MB", "Nothing is uploaded", 7, "  "]
        draft = {"slug": "valid-path", "description": "About a file", "h1": "Portrait", "lead": "Look", "body": "word " * 100, "faq": []}
        for verdict, error in (
            ({"accept": True, "contradictions": []}, None),
            # one contradiction named is a rejection, even with accept=true
            ({"accept": True, "contradictions": ["The text says 500 MB; the facts say up to 200 MB"]}, "contradicts"),
            ({"accept": False, "contradictions": []}, "review failed"),
        ):
            with self.subTest(verdict=verdict), patch("reviewers.invoke", side_effect=[draft, verdict]) as invoke:
                if error:
                    with self.assertRaisesRegex(ValueError, error):
                        s.compose(self.cfg, tasks[0], self.data)
                else:
                    self.assertEqual(s.compose(self.cfg, tasks[0], self.data)["slug"], "valid-path")
                (writer, wctx), wkw = invoke.call_args_list[0]
                (proof, pctx), pkw = invoke.call_args_list[1]
                self.assertEqual((writer, proof), ("writer", "proofreader"))
                # the facts on their own, once: only the strings, not again in the profile
                facts = ["Files up to 200 MB", "Nothing is uploaded"]
                self.assertEqual((wctx["facts"], pctx["facts"]), (facts, facts))
                self.assertNotIn("facts", wctx["profile"])
                self.assertEqual(pctx["draft"], draft)
                self.assertIn("facts", wkw["instructions"])
                self.assertIn("contradictions", pkw["instructions"])
                self.assertIn("accept=false", pkw["instructions"])
                self.assertEqual(pkw["schema"]["required"], ["accept", "contradictions"])

    def test_facts_from_a_list_or_lines(self):
        self.assertEqual(reviewers.facts({"facts": " A \n\nB\n"}), ["A", "B"])
        self.assertEqual(reviewers.facts({"facts": ["A", None, "", "B"]}), ["A", "B"])
        self.assertEqual(reviewers.facts({"facts": {"a": 1}}), [])
        self.assertEqual(reviewers.facts(None), [])
        with patch("reviewers.invoke", return_value={"accept": True}) as invoke:
            # an answer without the list is no contradiction; facts are taken from the profile when not given
            self.assertEqual(reviewers.proofread({"profile": {"facts": "X"}}, {"body": "b"}), {"accept": True, "contradictions": []})
            self.assertEqual(invoke.call_args.args[1]["facts"], ["X"])

    def test_model_cannot_choose_foreign_pages_or_invent_numbers(self):
        self.data["titles"] = {"/tips/a/": "A"}
        r = {"summary": "status", "items": [{"path": "/tips/a/", "detail": "Evidence"}]}
        choices = [{"id": 8, "why": "No"}, {"id": -1, "why": "No"}, {"id": 0, "why": "Useful"}]
        with patch("signals.analyze", return_value=r), patch("reviewers.invoke", return_value={"choices": choices}):
            result = s.prioritize(self.cfg, "architect", self.data, set(), self.today)
            self.assertEqual(result["items"], [{"path": "/tips/a/", "detail": "Evidence Useful"}])

    def test_capacity_and_canonicalization(self):
        self.result["items"] = [dict(self.idea, title=f"Reader {n}", keyword=f"Question {n}") for n in range(50)]
        _entries, tasks = self.queue()
        self.assertEqual(len(tasks), 30)
        self.assertEqual(len({t["date"] for t in tasks}), 30)
        self.assertEqual(s.keyword_id(" How to Verify PORTRAIT? "), self.id)

    def test_discovery_before_first_gsc_sync_without_advancing_pilot(self):
        self.cfg["goalEvent"] = "done"
        self.save({})
        import sqlite3

        connection = sqlite3.connect(self.root / "search.sqlite")
        with connection:
            connection.executescript("""
                CREATE TABLE sites (site TEXT,origin TEXT,final INTEGER,pages TEXT);
                INSERT INTO sites VALUES ('1/demo','https://example.org',NULL,'[]');
            """)
        connection.close()
        result = dict(self.result, status="ok", model="test", effort="", summary="ok", at=int(s.time.time()))
        with (
            patch("planner.corpus", return_value=({}, {}, [])),
            patch("discovery.discover", return_value=result) as run,
        ):
            self.assertEqual(planner.run(self.cfg, "keyword", publish=False), 0)
            run.assert_called_once()
            plan = planner.read(self.root / "latest.json")
            self.assertFalse(plan["period"])
            self.assertIsNone(plan["metrics"]["impressions"])
            self.assertEqual([r["action"] for r in plan["tasks"]], ["write"])
            with self.assertRaises(ValueError):
                planner.snapshot(dict(self.cfg, pairs=[{"src": "sample"}]))
            with self.assertRaises(ValueError):
                planner.snapshot(dict(self.cfg, origin="https://other.example.org"))
