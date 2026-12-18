"""Synthetic operator folders only. No site databases, CLI calls or network access."""

import fcntl
import json
import os
import subprocess
import tempfile
import unittest
from datetime import datetime
from pathlib import Path
from unittest.mock import patch

import dispatcher as d
import planner
import platform_data
import reviewers
import strategy


def stamp(local, fold=0):
    return int(datetime.fromisoformat(local).replace(tzinfo=d.ZONE, fold=fold).timestamp())


def timer(time, days=None):
    return {"enabled": True, "time": time, "days": days or list(range(1, 8))}


class DispatcherTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.now = stamp("2026-12-17 10:00")
        self.enterContext(patch("time.time", side_effect=lambda: self.now))
        self.config = self.site("alpha")
        self.settings = self.config["automation"]
        self.folder = Path(self.config["state"])
        self.calls = []
        self.planner_run = planner.run
        self.runner = self.enterContext(patch("planner.run", side_effect=self.run_plan))

    def site(self, name):
        settings = dict(
            enabled=True, timezone="Europe/Berlin", dailyLimit=10, draftLimit=1,
            costPerRun=0.1, monthlyBudget=0, roles={}, keywords=[], competitors=[], questions=[]
        )
        cfg = {
            "site": name, "server": 1, "state": str(self.root / name), "admin": str(self.root / "admin"),
            "agents": True, "strategy": True, "profile": {}, "automation": settings,
        }
        planner.save(self.root / "configs" / (name + ".json"), cfg)
        return cfg

    def edits(self, cfg=None, **fields):
        cfg = cfg or self.config
        state = {"server": 1, "site": cfg["site"], "decisions": {}, **fields}
        planner.save(strategy.in_admin(cfg, ".state.json"), state)

    def request(self, role, ident, **fields):
        self.edits(requests={role: {"id": ident, "at": self.now}}, **fields)

    def run_plan(self, cfg, role=None):
        self.calls.append((cfg["site"], role))
        runs = d.report(cfg)
        marker = Path(cfg["state"]) / "history" / f"{d.day(self.now)}-writer.json"
        if role:
            self.assertEqual(runs["history"][0]["status"], "running")
            if role == "writer":
                planner.save(marker, {"id": "f" * 20, "status": "started"})
            # Like a real run, the role asks its model.
            reviewers.BEFORE_CALL.get()(role)
        if role == "writer":
            planner.save(marker, {"id": "f" * 20, "status": "ok"})
        plan = dict(site=cfg["site"], server=cfg["server"], runs=runs, inputsHash=platform_data.inputs_hash(cfg))
        planner.save(Path(cfg["state"]) / "latest.json", plan)
        planner.save(strategy.in_admin(cfg, ".json"), plan)
        return 0

    def tick(self, expected=0, advance=300):
        planner.save(self.root / "configs/alpha.json", self.config)
        self.assertEqual(d.tick(self.root), expected)
        self.now += advance

    def roles(self):
        return [(site, role) for site, role in self.calls if role]

    def test_schedule_activation_contention_and_seconds(self):
        self.settings["roles"] = {
            "research": timer("08:00"), "index": timer("09:58", [4]), "editor": timer("10:03"),
            "strategist": timer("10:00", [3]),
        }
        self.tick(advance=900)
        self.tick()
        self.settings["roles"]["keyword"] = timer("10:07")
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index"), ("alpha", "editor")])
        self.assertEqual(d.report(self.config)["today"], 2)

    def test_site_fairness_and_persistent_queue(self):
        cfg = self.site("beta")
        cfg["automation"]["roles"] = self.settings["roles"] = {"index": timer("10:00"), "editor": timer("10:00")}
        planner.save(self.root / "configs/beta.json", cfg)
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index")])
        self.assertEqual(d.report(self.config)["pending"], ["editor"])
        self.assertEqual(d.report(cfg)["pending"], ["index", "editor"])
        for _ in range(3):
            self.tick()
        self.assertEqual(self.roles(), [("alpha", "index"), ("beta", "index"), ("alpha", "editor"), ("beta", "editor")])

    def test_midnight_and_clock_transitions(self):
        self.settings["roles"] = {"index": timer("23:59", [4])}
        self.now = stamp("2026-12-18 00:00")
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index")])
        fall = stamp("2026-10-25 02:30")
        repeated = stamp("2026-10-25 02:30", 1)
        spring = stamp("2026-03-29 03:30")
        self.assertEqual(d.slot(timer("02:30"), fall, fall - 300), fall)
        for t in (repeated, spring):
            self.assertIsNone(d.slot(timer("02:30"), t, t - 300))

    def test_manual_once_and_no_duplicate_after_scheduled_success(self):
        self.settings["roles"] = {"research": timer("10:00")}
        self.tick()
        self.request("research", 1)
        self.tick()
        self.tick()
        self.request("index", 2)
        self.tick()
        self.tick()
        self.request("index", 1)
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "research"), ("alpha", "index")])
        runs = d.report(self.config)
        self.assertEqual(runs["lastRequests"], {"research": 1, "index": 2})
        self.assertEqual([e["status"] for e in runs["history"]], ["ok", "skipped", "ok"])
        self.assertEqual((runs["today"], runs["month"], runs["spent"]), (2, 2, 0.2))

    def test_spoofed_state_and_stale_requests_never_launch(self):
        self.edits(
            requests={
                "../editor": {"id": 3, "at": self.now}, "writer": {"id": 4, "at": self.now - 86400},
                "index": {"id": 4, "at": self.now + 1800}, "editor": {"id": True, "at": self.now},
                "keyword": {"id": "1", "at": self.now},
            },
            automation=dict(self.settings, roles={"../editor": timer("10:00")}),
            profile={"state": "/tmp/not-operator", "admin": "bad"},
        )
        self.tick()
        self.assertFalse(d.report(self.config)["history"])
        for invalid in ({"timezone": "../bad"}, {"dailyLimit": 99}, {"costPerRun": -1}, {"draftLimit": True}):
            self.request("index", 9, automation=dict(self.settings, **invalid))
            self.tick(expected=1)
        self.assertFalse(self.roles())
        self.assertEqual(self.runner.call_args.args[0]["state"], str(self.folder))

    def test_profile_pause_and_manual_disabled_calendar(self):
        self.edits(
            requests={k: {"id": 1, "at": self.now} for k in ("keyword", "competitor", "writer", "mentions", "index")},
            profile={"paused": True},
        )
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index")])
        self.assertEqual(d.report(self.config)["today"], 1)
        self.request("editor", 2, automation=dict(self.settings, enabled=False))
        self.tick()
        self.request("editor", 3, automation=dict(self.settings, dailyLimit=0))
        self.tick()
        self.request("mentions", 4)
        self.tick()
        self.request("mentions", 5, automation=dict(self.settings, questions=["Which tools?"]))
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index"), ("alpha", "mentions")])

    def test_writer_requires_due_local_approval_and_unfinished_task(self):
        brief = "a" * 20
        decision = {"status": "approved", "ticket": 1, "date": "2026-12-18"}
        planner.save(self.folder / "ideas.json", [{"id": brief}])
        self.request("writer", 1, decisions={"../other": decision})
        self.tick()
        self.request("writer", 2, decisions={brief: decision})
        self.tick()
        decision["date"] = "2026-12-17"
        self.request("writer", 3, decisions={brief: decision}, automation=dict(self.settings, draftLimit=0))
        self.tick()
        draft = self.folder / "drafts" / (brief + ".json")
        planner.save(draft, {"ticket": 1})
        self.request("writer", 4, decisions={brief: decision})
        self.tick()
        self.assertFalse(self.roles())
        planner.save(draft, {"ticket": 1, "error": True})
        self.request("writer", 5, decisions={brief: decision})
        self.tick()
        self.request("writer", 6, decisions={brief: decision})
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "writer")])
        self.assertEqual(d.report(self.config)["draftsToday"], 1)

    def test_budget_counts_attempts_at_the_original_price(self):
        self.settings.update(dailyLimit=1, monthlyBudget=0.3)
        self.request("editor", 1)
        self.tick()
        self.request("research", 2)
        self.tick()
        self.assertIn("дневной", d.report(self.config)["history"][0]["reason"])
        self.now += 86400
        self.settings.update(dailyLimit=3, costPerRun=0.2)
        self.request("research", 3)
        self.tick()
        self.request("index", 4)
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "editor"), ("alpha", "research")])
        runs = d.report(self.config)
        self.assertIn("бюджет", runs["history"][0]["reason"])
        self.assertEqual((runs["today"], runs["month"], runs["spent"]), (1, 2, 0.3))
        self.now = stamp("2027-01-01 00:00")
        self.assertEqual(d.report(self.config)["spent"], 0)
        self.request("index", 5)
        self.tick()
        self.assertEqual(d.report(self.config)["spent"], 0.2)

    def test_cache_and_skip_history_cannot_reset_limits(self):
        planner.save(self.folder / "keyword.json", {"status": "ok", "at": self.now})
        self.request("keyword", 1)
        self.tick()
        self.assertFalse(self.roles())
        self.settings["dailyLimit"] = 1
        self.request("editor", 2)
        self.tick()
        for ident in range(3, 10):
            self.edits(requests={role: {"id": ident, "at": self.now} for role in d.ROLES})
            self.tick()
        runs = d.report(self.config)
        self.assertEqual(len(runs["history"]), d.RECENT)
        self.assertTrue(all(e["status"] == "skipped" for e in runs["history"]))
        self.assertEqual((runs["today"], runs["spent"]), (1, 0.1))
        self.assertEqual(self.roles(), [("alpha", "editor")])

    def test_active_status_comes_from_private_plan(self):
        self.tick()
        path = strategy.in_admin(self.config, ".json")
        planner.save(path, {"untrusted": True})
        self.request("research", 1)
        active = []

        def observe(cfg, role=None):
            active.append(planner.read(path))
            return self.run_plan(cfg, role)

        self.runner.side_effect = observe
        self.tick()
        self.assertNotIn("untrusted", active[0])
        self.assertEqual(active[0]["runs"]["history"][0]["status"], "running")
        self.assertEqual(planner.read(path)["runs"]["history"][0]["status"], "ok")

    def test_interruption_is_consumed_before_run(self):
        self.request("index", 1)
        self.runner.side_effect = KeyboardInterrupt
        with self.assertRaises(KeyboardInterrupt):
            d.tick(self.root)
        self.assertEqual(d.report(self.config)["history"][0]["status"], "running")
        self.runner.side_effect = self.run_plan
        self.tick()
        self.assertFalse(self.roles())
        runs = d.report(self.config)
        self.assertEqual(runs["history"][0]["status"], "error")
        self.assertIn("до обращения к модели", runs["history"][0]["reason"])
        self.assertEqual(runs["lastRequests"], {"index": 1})
        self.assertEqual(runs["spent"], 0)

    def test_interruption_during_the_model_call_is_charged(self):
        self.request("editor", 1)

        def interrupted(cfg, role=None):
            if role:
                reviewers.BEFORE_CALL.get()(role)
                raise KeyboardInterrupt
            return self.run_plan(cfg)

        self.runner.side_effect = interrupted
        with self.assertRaises(KeyboardInterrupt):
            d.tick(self.root)
        self.assertTrue(planner.read(self.folder / "dispatcher.json")["history"][0]["started"])
        self.runner.side_effect = self.run_plan
        self.tick()
        runs = d.report(self.config)
        self.assertEqual((runs["history"][0]["status"], runs["history"][0]["reason"]), ("error", "Предыдущий запуск прерван."))
        self.assertEqual((runs["lastRequests"], runs["spent"]), ({"editor": 1}, 0.1))

    def test_failures_before_the_model_cost_nothing_and_keep_the_draft(self):
        brief = "a" * 20
        planner.save(self.folder / "ideas.json", [{"id": brief}])
        decisions = {brief: {"status": "approved", "ticket": 1, "date": "2026-12-17"}}
        marker = self.folder / "history" / f"{d.day(self.now)}-writer.json"
        attempts = []

        def broken(cfg, role=None):
            if role:
                attempts.append(role)
                if len(attempts) == 1:
                    raise ValueError("signals")  # an exception out of the run
                if len(attempts) == 2:
                    return 1  # a failure the run caught itself
                planner.save(marker, {"id": "f" * 20, "status": "started"})
                reviewers.BEFORE_CALL.get()(role)
                marker.unlink()  # only the journal is left to count the day's draft
                return 1  # a failure after the model was asked
            return self.run_plan(cfg, role)

        self.runner.side_effect = broken
        for ident in (1, 2, 3):
            self.request("writer", ident, decisions=decisions)
            self.tick(expected=1)
        self.assertEqual(attempts, ["writer", "writer", "writer"])
        history = d.report(self.config)["history"]
        self.assertEqual([(e["status"], e["cost"], e["started"]) for e in history],
                         [("error", 0.1, True), ("error", 0, False), ("error", 0, False)])
        self.assertEqual({e["reason"] for e in history[1:]}, {d.PRECALL})
        runs = d.report(self.config)
        self.assertEqual((runs["today"], runs["draftsToday"], runs["spent"]), (3, 1, 0.1))
        # The attempt that reached the model is the day's draft.
        self.request("writer", 4, decisions=decisions)
        self.tick()
        self.assertEqual(len(attempts), 3)
        self.assertIn("черновиков", d.report(self.config)["history"][0]["reason"])

    def test_unsafe_questions_are_an_error_without_a_launch(self):
        self.settings["questions"] = ["Which tool reads 1.2.3.4?"]
        self.settings["roles"] = {"mentions": timer("10:00")}
        self.tick()
        self.assertFalse(self.roles())
        event = d.report(self.config)["history"][0]
        self.assertEqual((event["role"], event["status"], event["cost"], event["reason"]),
                         ("mentions", "error", 0, d.UNSAFE_QUESTIONS))
        self.settings["questions"] = ["Which tool reads scans?"]
        self.request("mentions", 1)
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "mentions")])

    def test_new_and_changed_schedules_catch_up_once(self):
        self.now = stamp("2026-12-17 09:57")
        self.tick(advance=0)
        # Saved at 09:58 for 10:00; the 10:00 tick finds the lock busy and does not run.
        self.settings["roles"] = {"index": timer("10:00")}
        self.now = stamp("2026-12-17 10:05") + 2
        self.tick()
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index")])
        # A changed timer never takes a slot the last scan already saw.
        self.settings["roles"] = {"index": timer("10:00", [3, 4])}
        self.settings["roles"]["editor"] = timer("10:12")
        events = len(d.report(self.config)["history"])
        self.now = stamp("2026-12-17 10:20") + 2
        self.tick()
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "index"), ("alpha", "editor")])
        self.assertEqual(len(d.report(self.config)["history"]), events + 1)
        # Never more than half an hour back.
        self.settings["roles"]["research"] = timer("10:30")
        self.now = stamp("2026-12-17 11:05")
        self.tick()
        self.assertNotIn(("alpha", "research"), self.roles())

    def test_failure_does_not_expose_exception_or_repeat(self):
        self.request("editor", 1)

        def fail(cfg, role=None):
            if role:
                self.calls.append((cfg["site"], role))
                raise RuntimeError("private credentials")
            return self.run_plan(cfg)

        self.runner.side_effect = fail
        self.tick(expected=1)
        self.tick()
        self.assertEqual(self.roles(), [("alpha", "editor")])
        plan = planner.read(strategy.in_admin(self.config, ".json"))
        self.assertNotIn("private credentials", json.dumps(plan))
        self.assertEqual(plan["runs"]["history"][0]["status"], "error")
        self.assertEqual(plan["runs"]["today"], 1)

    def test_changed_files_trigger_one_snapshot_and_role_reports_are_final(self):
        self.tick()
        self.tick()
        planner.save(strategy.in_admin(self.config, ".keywords.json"), {"rows": []})
        self.tick()
        self.tick()
        self.request("keyword", 1)
        self.tick()
        self.assertEqual(self.calls, [("alpha", None), ("alpha", None), ("alpha", "keyword")])
        plan = planner.read(strategy.in_admin(self.config, ".json"))
        self.assertEqual(plan["runs"], d.report(self.config))
        self.assertEqual(plan["runs"]["history"][0]["status"], "ok")

    def use_planner(self, *answers):
        # Exercise the real BEFORE_CALL hook. Only the external process and the site corpus are fake.
        replies = iter(answers)

        def reply(cmd, **kwargs):
            path = Path(cmd[cmd.index("--output-last-message") + 1])
            path.write_text(json.dumps(next(replies)))
            stderr = f"model: {reviewers.MODEL}\nreasoning effort: {reviewers.EFFORT}"
            return subprocess.CompletedProcess(cmd, 0, stderr=stderr)

        self.runner.side_effect = self.planner_run
        self.config.update(origin="https://example.org", language="en", type="tips", goalEvent="done")
        self.settings["questions"] = ["What works?"]
        self.enterContext(patch("planner.corpus", return_value=({}, {}, [])))
        return self.enterContext(patch("reviewers.subprocess.run", side_effect=reply))

    def test_planner_integration_mentions_and_missing_gsc(self):
        invoke = self.use_planner({"answers": [{"number": 1, "answer": "A test."}]})
        self.request("mentions", 1)
        self.tick()
        self.request("index", 2)
        self.tick()
        invoke.assert_called_once()
        plan = planner.read(strategy.in_admin(self.config, ".json"))
        self.assertEqual(plan["mentions"]["answers"][0]["answer"], "A test.")
        self.assertEqual(plan["runs"]["today"], 1)
        self.assertEqual(plan["runs"]["history"][0]["status"], "skipped")
        self.assertEqual(plan["runs"]["history"][1]["status"], "ok")

    def test_pause_after_reservation_allows_new_request_after_resume(self):
        ideas = {"summary": "test", "items": []}
        planner.save(self.folder / "keyword.json", dict(ideas, status="error", at=self.now - 86400))
        invoke = self.use_planner(ideas, ideas, {"answers": [{"number": 1, "answer": "A test."}]})

        def pause(cfg, role=None):
            if role:
                self.edits(**strategy.decisions(cfg), profile={"paused": True})
            return self.planner_run(cfg, role)

        for i, role in enumerate(("keyword", "competitor", "mentions")):
            with self.subTest(role=role):
                self.runner.side_effect = pause
                self.request(role, 2 * i + 1)
                self.tick()
                runs = d.report(self.config)
                event = runs["history"][0]
                self.assertEqual((event["role"], event["status"], event["cost"]), (role, "skipped", 0))
                self.assertEqual((runs["today"], invoke.call_count), (i, i))

                self.runner.side_effect = self.planner_run
                self.request(role, 2 * i + 2, profile={"paused": False})
                self.tick()
                runs = d.report(self.config)
                self.assertEqual(runs["history"][0]["status"], "ok")
                self.assertEqual((runs["today"], invoke.call_count), (i + 1, i + 1))

    def test_writer_releases_only_unstarted_reservation_and_can_retry(self):
        draft = dict(slug="verify-portrait", h1="Portrait", description="Check", lead="Start", body="word " * 100, faq=[])
        invoke = self.use_planner(draft, {"accept": True})
        today = str(d.day(self.now))
        brief = strategy.keyword_id("verify portrait")
        decisions = {brief: {"status": "approved", "ticket": 1, "date": today}}
        idea = dict(id=brief, date=today, title="Verify a portrait", keyword="verify portrait",
                    detail="Check the author", evidence=["https://docs.example.com/photo"])
        planner.save(self.folder / "ideas.json", [idea])
        marker = self.folder / "history" / f"{today}-writer.json"
        updated = dict(self.settings, monthlyBudget=1)
        compose = strategy.compose

        def change_budget(cfg, task, data):
            self.assertEqual(planner.read(marker)["status"], "started")
            self.edits(**strategy.decisions(cfg), automation=updated)
            return compose(cfg, task, data)

        unlink = Path.unlink

        def check_lock(path, *args, **kwargs):
            if path == marker:
                with (self.folder / "lock").open("a") as probe, self.assertRaises(BlockingIOError):
                    fcntl.flock(probe, fcntl.LOCK_EX | fcntl.LOCK_NB)
            return unlink(path, *args, **kwargs)

        self.request("writer", 1, decisions=decisions)
        with patch("strategy.compose", side_effect=change_budget), patch.object(Path, "unlink", check_lock):
            self.tick()
        invoke.assert_not_called()
        runs = d.report(self.config)
        self.assertEqual((runs["history"][0]["status"], runs["draftsToday"], runs["spent"]), ("skipped", 0, 0))
        self.assertFalse(marker.exists())

        self.request("writer", 2, decisions=decisions, automation=updated)
        self.tick()
        self.assertEqual(invoke.call_count, 2)
        self.assertEqual(planner.read(marker)["status"], "ok")
        runs = d.report(self.config)
        self.assertEqual((runs["history"][0]["status"], runs["draftsToday"], runs["spent"]), ("ok", 1, 0.1))

    def test_writer_cancellation_cannot_clear_another_ticket(self):
        brief = "a" * 20
        today = str(d.day(self.now))
        marker = self.folder / "history" / f"{today}-writer.json"
        other = dict(id=brief, server=1, site="alpha", ticket=2, status="started")
        planner.save(self.folder / "ideas.json", [{"id": brief}])
        self.request("writer", 1, decisions={brief: {"status": "approved", "ticket": 1, "date": today}})

        def cancel(cfg, role=None):
            if role:
                with (self.folder / "lock").open("a") as lock:
                    fcntl.flock(lock, fcntl.LOCK_EX)
                    planner.save(marker, other)
                    self.edits(**strategy.decisions(cfg), profile={"paused": True})
                    reviewers.BEFORE_CALL.get()(role)
            return self.run_plan(cfg, role)

        self.runner.side_effect = cancel
        self.tick()
        self.assertEqual(planner.read(marker), other)
        self.assertEqual(d.report(self.config)["draftsToday"], 0)

    def test_pause_between_reservation_and_first_external_call(self):
        self.request("editor", 1)

        def pause(cfg, role=None):
            if role:
                self.edits(automation=dict(self.settings, enabled=False))
                reviewers.invoke(role, {})
            return self.run_plan(cfg)

        self.runner.side_effect = pause
        with patch("reviewers.subprocess.run") as invoke:
            self.tick()
            invoke.assert_not_called()
        self.assertIsNone(reviewers.BEFORE_CALL.get())
        self.assertEqual(d.report(self.config)["today"], 0)

    def test_writer_approval_revoked_before_proofreading(self):
        brief = "a" * 20
        planner.save(self.folder / "ideas.json", [{"id": brief}])
        self.request("writer", 1, decisions={brief: {"status": "approved", "ticket": 1, "date": "2026-12-17"}})

        def revoke(cfg, role=None):
            if role:
                marker = self.folder / "history" / f"{d.day(self.now)}-writer.json"
                planner.save(marker, {"id": brief, "status": "started"})
                reviewers.BEFORE_CALL.get()("writer")
                self.edits()
                reviewers.invoke("proofreader", {}, instructions="test")
            return self.run_plan(cfg)

        self.runner.side_effect = revoke
        with patch("reviewers.subprocess.run") as invoke:
            self.tick(expected=1)
            invoke.assert_not_called()
        marker = self.folder / "history" / f"{d.day(self.now)}-writer.json"
        self.assertEqual(planner.read(marker)["status"], "started")
        runs = d.report(self.config)
        self.assertEqual((runs["history"][0]["status"], runs["draftsToday"], runs["spent"]), ("error", 1, 0.1))

    def test_invalid_site_does_not_block_others(self):
        self.request("index", 1)
        cfg = self.site("broken")
        self.edits(cfg, server=2)
        self.tick(expected=1)
        self.assertEqual(self.roles(), [("alpha", "index")])

    def test_lock_contention_skips_tick(self):
        with (self.root / "cron.lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            subprocess.run(
                [str(Path(__file__).with_name("schedule.sh").resolve()), "tick"],
                env={**os.environ, "EDITORIAL_ROOT": str(self.root)},
                check=True,
                timeout=3,
            )
        self.assertFalse(self.folder.exists())
