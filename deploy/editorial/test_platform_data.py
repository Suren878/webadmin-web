import os
import tempfile
import unittest
from datetime import date
from pathlib import Path
from unittest.mock import patch

import platform_data


class PlatformTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cfg = dict(admin=tmp.name, state=tmp.name, server=1, site="demo", profile={"paused": False},
                        automation={"enabled": True, "questions": ["Where can I create an icon?"]})

    def test_hash_observes_only_own_settings_and_metrics(self):
        fingerprint = lambda: platform_data.inputs_hash(self.cfg)
        before = fingerprint()
        directory = self.root / "editorial"
        directory.mkdir()
        (directory / "2-demo.state.json").write_text("1")
        (directory / "1-demo.json").write_text("2")
        self.assertEqual(before, fingerprint())
        (directory / "1-demo.keywords.json").write_text("3")
        updated = fingerprint()
        self.assertNotEqual(before, updated)
        state = directory / "1-demo.state.json"
        state.write_text("4")
        self.assertNotEqual(updated, fingerprint())
        state.unlink()
        state.symlink_to(directory / "1-demo.json")
        with self.assertRaises(OSError):
            fingerprint()
        state.unlink()
        os.mkfifo(state)
        with self.assertRaises(ValueError):
            fingerprint()

    @patch("reviewers.invoke")
    def test_probe_only_sends_questions_and_preserves_history(self, invoke):
        today = date.today()
        plan = {"private": "metrics"}
        self.cfg.update(competitors=["sensitive.example"], origin="https://demo.example")
        invoke.return_value = {"answers": [{"number": 1, "answer": "Example answer"}]}
        self.assertFalse(platform_data.mentions(self.cfg, "mentions", today, plan))
        self.assertEqual(invoke.call_args.args, ("mentions", {"questions": self.cfg["automation"]["questions"]}))
        self.assertTrue(invoke.call_args.kwargs["web_search"])
        self.assertEqual(plan["mentions"]["answers"][0]["answer"], "Example answer")
        result = {}
        self.assertFalse(platform_data.mentions(self.cfg, "mentions", today, result))
        self.assertEqual(plan["mentions"], result["mentions"])
        invoke.assert_called_once()

    @patch("reviewers.invoke")
    def test_pause_no_answers_and_partial_reply(self, invoke):
        today = date.today()
        self.cfg["profile"]["paused"] = True
        self.assertFalse(platform_data.mentions(self.cfg, "mentions", today, {}))
        self.cfg["profile"]["paused"] = False
        self.cfg["automation"]["enabled"] = False
        self.assertFalse(platform_data.mentions(self.cfg, "mentions", today, {}))
        self.cfg["automation"]["enabled"] = True
        self.assertFalse(platform_data.mentions(self.cfg, None, today, {}))
        self.cfg["automation"]["questions"] = ["What does /etc/example mean?"]
        self.assertTrue(platform_data.mentions(self.cfg, "mentions", today, {}))
        invoke.assert_not_called()
        self.cfg["automation"]["questions"] = [f"Question {i}?" for i in range(10)]
        invoke.return_value = {"answers": [{"number": 1, "answer": "Only one out of three"}]}
        plan = {}
        self.assertTrue(platform_data.mentions(self.cfg, "mentions", today, plan))
        self.assertEqual(len(invoke.call_args.args[1]["questions"]), 3)
        self.assertEqual(plan["mentions"]["status"], "error")
        self.assertEqual(plan["mentions"]["answers"], [])
