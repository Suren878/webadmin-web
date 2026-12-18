"""One host cron tick. The scheduler journal lives only in the operator's private state.

schedule.sh holds the same exclusive lock for ticks, snapshots and checkpoints.
Record a reservation *before* starting a role, and mark it `started` in the journal
before its first model call. Only a started attempt costs money or the day's draft:
a failure or interruption before it is an error without a charge. A started attempt
may have incurred the full cost, so never retry a reservation or refund a started one.
"""

import fcntl
import json
import os
import re
import sys
import time
from datetime import date, datetime, timedelta
from decimal import Decimal
from pathlib import Path
from zoneinfo import ZoneInfo

import discovery
import planner
import platform_data
import reviewers
import strategy

ROLES = ("index", "editor", "research", "keyword", "competitor", "architect", "overlap", "strategist", "writer", "mentions")
ZONE = ZoneInfo("Europe/Berlin")
RECENT = 40
PAUSABLE = ("keyword", "competitor", "writer", "mentions")
# A setting only a person can fix: shown as an error, not a skip, and never launched.
UNSAFE_QUESTIONS = (
    "Вопросы для ИИ не отправлены модели: нужно до 10 вопросов до 240 символов, без адресов, "
    "ключей, токенов, путей и номеров вида 1.2.3.4. Исправьте их."
)
PRECALL = "Сбой до обращения к модели, попытка не оплачена. Подробности в журнале планировщика."


class Changed(Exception):
    """The authorization was withdrawn after reservation."""


def day(at):
    return datetime.fromtimestamp(at, ZONE).date()


def journal(cfg):
    return planner.read(
        Path(cfg["state"]) / "dispatcher.json",
        {"updatedAt": 0, "lastLaunch": 0, "lastRequests": {}, "timers": {}, "queue": {}, "history": []},
    )


def commit(cfg, log):
    folder = Path(cfg["state"])
    planner.save(folder / "dispatcher.json", log)
    fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def usage(log, today):
    first = today.replace(day=1)
    month = [e for e in log["history"] if e["status"] != "skipped" and first <= day(e["at"]) <= today]
    runs = [e for e in month if day(e["at"]) == today]
    return runs, len(month), sum((Decimal(str(e["cost"])) for e in month), Decimal(0))


def report(cfg):
    """Only public counters and sanitized events, newest first. Unix times in seconds."""
    log = journal(cfg)
    runs, month, spent = usage(log, day(time.time()))
    return {
        "today": len(runs),
        "draftsToday": sum(e["role"] == "writer" and e.get("started", True) for e in runs),
        "month": month,
        "spent": float(spent),
        "updatedAt": log["updatedAt"],
        "history": log["history"][:RECENT],
        "pending": list(log["queue"]),
        "lastRequests": log["lastRequests"],
    }


def validate(settings):
    # The location is fixed to the operator calendar. Never load a zone path from the web process.
    if settings["timezone"] != "Europe/Berlin" or type(settings["enabled"]) is not bool:
        raise ValueError("Invalid calendar")
    for key, limit in (("dailyLimit", 20), ("draftLimit", 1)):
        if type(settings[key]) is not int or not 0 <= settings[key] <= limit:
            raise ValueError("Invalid limit")
    for key in ("costPerRun", "monthlyBudget"):
        value = settings[key]
        if type(value) not in (int, float) or not 0 <= value <= 1_000_000 or Decimal(str(value)) * 100 % 1:
            raise ValueError("Invalid cost")


def slot(timer, now, since):
    days = timer["days"]
    if not isinstance(days, list) or not 1 <= len(days) <= 7 or not all(type(d) is int and 1 <= d <= 7 for d in days):
        raise ValueError("Invalid weekdays")
    if not re.fullmatch(r"(?:[01][0-9]|2[0-3]):[0-5][0-9]", timer["time"]):
        raise ValueError("Invalid time")
    hour, minute = map(int, timer["time"].split(":"))
    today = day(now)
    # Include 23:59 on the previous day. Use the first occurrence of a repeated
    # autumn hour and ignore nonexistent local times during the spring transition.
    for candidate in (today, today - timedelta(days=1)):
        if candidate.isoweekday() in days:
            local = datetime(candidate.year, candidate.month, candidate.day, hour, minute, tzinfo=ZONE)
            at = int(local.timestamp())
            if since < at <= now and datetime.fromtimestamp(at, ZONE) == local:
                return at
    return None


def collect(log, settings, requests, now):
    """Keep waiting slots across lock contention. Every schedule, new and changed ones too, takes
    the slots since the last scan (a writer can keep the lock for two 420-second model calls), at
    most 30 minutes back; a slot the last scan saw is never taken again. The first scan of a
    journal looks back five minutes."""
    timers, queue = {}, {}
    since = max(log["updatedAt"], now - 1800) if log["updatedAt"] else now - 300
    for key in ROLES:
        timer = settings["roles"].get(key, {})
        if settings["enabled"] and timer.get("enabled") is True:
            timers[key] = {"time": timer["time"], "days": timer["days"]}
            if log["timers"].get(key) == timers[key]:
                waiting = log["queue"].get(key)
                if waiting and not waiting["requestId"] and now - 86400 < waiting["at"] <= now:
                    queue[key] = waiting
            at = slot(timer, now, since)
            if at is not None:
                queue[key] = {"at": at, "requestId": 0}
        # Manual requests can run outside the calendar but are subject to the same gates.
        request = requests.get(key, {})
        ident, at = request.get("id"), request.get("at")
        if (
            type(ident) is int
            and log["lastRequests"].get(key, 0) < ident < 2**64
            and type(at) is int
            and now - 86400 < at <= now
        ):
            queue[key] = {"at": at, "requestId": ident}
    log.update(updatedAt=now, timers=timers, queue=queue)


def approved(folder, decisions, today):
    # Only IDs from the operator's queue may be used to construct draft filenames.
    for idea in planner.read(folder / "ideas.json", []):
        ident = idea["id"]
        if not re.fullmatch("[0-9a-f]{20}", ident):
            continue
        decision = decisions.get(ident, {})
        ticket = decision.get("ticket")
        if decision.get("status") != "approved" or type(ticket) is not int or ticket < 1:
            continue
        if date.fromisoformat(decision.get("date", "9999-12-31")) > today:
            continue
        draft = planner.read(folder / "drafts" / (ident + ".json"), {})
        if draft.get("ticket") != ticket or draft.get("error"):
            return True
    return False


def blocked(cfg, state, log, key, today):
    settings = cfg["automation"]
    if not settings["enabled"]:
        return "Автоматизация выключена."
    if cfg["profile"]["paused"] and key in PAUSABLE:
        return "В профиле включена пауза."
    if key == "mentions" and not settings.get("questions"):
        return "Добавьте вопросы для проверки ответов ИИ."
    if key == "mentions" and not discovery.public_questions(settings["questions"]):
        return UNSAFE_QUESTIONS
    runs, _, spent = usage(log, today)
    folder = Path(cfg["state"])
    if any(e["role"] == key and e["status"] == "ok" for e in runs):
        return "Сегодня агент уже выполнил задание."
    if key != "writer":
        # Also recognize successes from the pre-dispatcher cron or an operator run.
        cached = planner.read(folder / (key + ".json"), {})
        if cached.get("status") == "ok" and day(cached["at"]) == today:
            return "Сегодня агент уже выполнил задание."
    if len(runs) >= settings["dailyLimit"]:
        return "Достигнут дневной лимит запусков."
    budget, cost = (Decimal(str(settings[k])) for k in ("monthlyBudget", "costPerRun"))
    if budget and not cost:
        return "Укажите стоимость запуска для контроля бюджета."
    if budget and spent + cost > budget:
        return "Запуск превысит месячный бюджет."
    if key == "writer":
        # A failure before the model was asked does not spend the day's draft.
        if not settings["draftLimit"] or any(e["role"] == key and e.get("started", True) for e in runs) or (
            folder / "history" / f"{today}-writer.json"
        ).exists():
            return "Достигнут дневной лимит черновиков."
        if not approved(folder, state.get("decisions", {}), today):
            return "Нет одобренных тем на сегодня или более ранние даты."
    return ""


def record(log, key, at, reason, cost, status=None):
    request = log["queue"].pop(key)["requestId"]
    if request:
        log["lastRequests"][key] = request
    event = {
        "role": key,
        "at": at,
        "finishedAt": at if reason else 0,
        "source": "manual" if request else "schedule",
        "requestId": request,
        "status": status or ("skipped" if reason else "running"),
        "reason": reason,
        "cost": 0 if reason else cost,
        # Set and saved just before the first model call. Older events lack it: they count as started.
        "started": False,
    }
    log["history"].insert(0, event)
    return event


def scan(cfg):
    state = strategy.decisions(cfg)
    effective = strategy.settings(cfg, state)
    settings = effective["automation"]
    validate(settings)
    log = journal(cfg)
    now = int(time.time())
    today = day(now)
    # Keep every charged attempt this month, even after many skipped requests.
    log["history"] = [
        e for i, e in enumerate(log["history"])
        if i < RECENT or (e["status"] != "skipped" and day(e["at"]) >= today.replace(day=1))
    ]
    for event in log["history"]:
        if event["status"] == "running":
            event.update(status="error", reason="Предыдущий запуск прерван.", finishedAt=now)
            if not event.get("started", True):
                event.update(reason="Предыдущий запуск прерван до обращения к модели.", cost=0)
    collect(log, settings, state.get("requests", {}), now)
    for key in list(log["queue"]):
        reason = blocked(effective, state, log, key, today)
        if reason:
            record(log, key, now, reason, 0, "error" if reason == UNSAFE_QUESTIONS else None)
    commit(cfg, log)
    return log, state, settings


def launch(cfg, log, state, settings):
    key = min(log["queue"], key=lambda k: log["queue"][k]["at"])
    # Another operator may have paused or changed the project while other sites were scanned.
    now = int(time.time())
    if not now - 86400 < log["queue"][key]["at"] <= now:
        return None
    if day(now) != day(log["updatedAt"]) or state != strategy.decisions(cfg):
        return None
    event = record(log, key, now, "", settings["costPerRun"])
    log["lastLaunch"] = now
    commit(cfg, log)
    folder = Path(cfg["state"])
    marker = folder / "history" / f"{day(now)}-writer.json"
    started = False

    def settings_changed(current):
        effective = strategy.settings(cfg, current)
        return effective["automation"] != settings or (key in PAUSABLE and effective["profile"]["paused"])

    def before_call(role):
        nonlocal started
        if key != role and (key, role) != ("writer", "proofreader"):
            raise RuntimeError("Unexpected model role")
        current = strategy.decisions(cfg)
        revoked = settings_changed(current)
        if key == "writer":
            attempt = planner.read(marker)
            brief = attempt["id"]
            original = state.get("decisions", {}).get(brief, {})
            latest = current.get("decisions", {}).get(brief, {})
            revoked |= original != latest
            # prepare() creates the marker and calls us under planner.run's site lock.
            # Release only this writer's reservation here, before unwinding that lock.
            if revoked and role == "writer" and not started:
                ticket = attempt.get("ticket")
                expected = dict(id=brief, site=cfg["site"], server=cfg["server"], ticket=ticket, status="started")
                if attempt == expected and any(
                    d.get("status") == "approved" and d.get("ticket") == ticket for d in (original, latest)
                ):
                    marker.unlink()
        if revoked:
            raise Changed
        if not started:
            # Saved before the model runs: if this process dies during the call, the attempt still counts.
            started = event["started"] = True
            commit(cfg, log)

    token = reviewers.BEFORE_CALL.set(before_call)
    try:
        publish_status(cfg)
        failed = planner.run(cfg, key)
        # A pause can bypass the model hook entirely. Discovery may even return
        # yesterday's cached error. Neither outcome is a new attempt.
        if key in ("keyword", "competitor", "mentions") and not started and (
            not failed or settings_changed(strategy.decisions(cfg))
        ):
            event.update(status="skipped", cost=0, reason="Запуск пропущен до обращения к модели.")
        elif failed:
            event.update(status="error", reason="Агент не завершил задание. Проверьте журнал." if started else PRECALL)
        elif key in ("index", "overlap", "strategist") and planner.read(folder / "latest.json", {}).get("period") == {}:
            event.update(status="skipped", cost=0, reason="Ожидаем первую выгрузку Search Console.")
        elif key == "writer" and not marker.exists():
            event.update(status="skipped", cost=0, reason="Нет подходящих одобренных тем.")
        elif key == "writer" and planner.read(marker)["status"] == "cancelled":
            event.update(status="error", reason="Согласование изменилось во время подготовки текста.")
        else:
            event["status"] = "ok"
    except Changed:
        event.update(status="error" if started else "skipped", reason="Настройки или согласование изменились.")
    except Exception as exc:
        # Never put model output, command lines or operator paths in the report.
        print(cfg["site"], key, "failed:", type(exc).__name__, flush=True)
        event.update(status="error", reason="Ошибка запуска. Проверьте журнал." if started else PRECALL)
    finally:
        reviewers.BEFORE_CALL.reset(token)
    if not started:
        event["cost"] = 0  # Whatever the outcome, no model was asked.
    event["finishedAt"] = int(time.time())
    commit(cfg, log)
    return int(event["status"] == "error")


def publish_status(cfg):
    """Expose progress without rescanning the databases or trusting an admin-owned plan."""
    folder = Path(cfg["state"])
    path = folder / "latest.json"
    with (folder / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        plan = planner.read(path)
        if not plan:
            return
        if plan["site"] != cfg["site"] or plan["server"] != cfg["server"]:
            raise ValueError("Mismatched plan")
        runs = report(cfg)
        if dict(plan.get("runs", {}), updatedAt=runs["updatedAt"]) == runs:
            return
        plan["runs"] = runs
        while len(json.dumps(plan, ensure_ascii=False, separators=(",", ":")).encode()) > 1024 * 1024:
            if not plan["runs"]["history"]:
                raise ValueError("Plan exceeds WebAdmin limit")
            plan["runs"]["history"].pop()
        # The first full snapshot creates the admin's folder with the proper owner.
        if planner.save_admin(cfg, ".json", plan):
            planner.save(path, plan)


def refresh(cfg):
    previous = planner.read(Path(cfg["state"]) / "latest.json", {})
    try:
        if not previous or previous.get("inputsHash") != platform_data.inputs_hash(cfg):
            return planner.run(cfg)
    except Exception:
        # Keep the error visible even when a fresh snapshot cannot be built.
        publish_status(cfg)
        raise
    publish_status(cfg)
    return 0


def tick(root):
    """Collect all sites first, then give one slot to the least recently served site."""
    sites, ready = [], []
    failure = 0
    for path in sorted((Path(root) / "configs").glob("*.json")):
        try:
            cfg = planner.read(path)
            if not (cfg.get("agents") and cfg.get("strategy") and cfg.get("automation")):
                continue
            log, state, settings = scan(cfg)
            sites.append(cfg)
            if log["queue"]:
                ready.append((cfg, log, state, settings))
        except Exception as exc:
            print(path.name, "scan failed:", type(exc).__name__, flush=True)
            failure = 1
    for job in sorted(ready, key=lambda item: item[1]["lastLaunch"]):
        try:
            result = launch(*job)
            if result is None:
                continue  # A newer decision needs a fresh scan. Other sites can still run.
            failure |= result
        except Exception as exc:
            print("dispatch failed:", type(exc).__name__, flush=True)
            failure = 1
        break
    for cfg in sites:
        try:
            failure |= refresh(cfg)
        except Exception as exc:
            print(cfg["site"], "refresh failed:", type(exc).__name__, flush=True)
            failure = 1
    return failure


if __name__ == "__main__":
    raise SystemExit(tick(Path(sys.argv[1])))
