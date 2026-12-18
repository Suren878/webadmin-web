"""Build a read-only editorial plan on the host. No API credentials, CMS writes or HTTP requests."""

import argparse
import fcntl
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import tempfile
import time
from collections import Counter, defaultdict
from contextlib import closing
from datetime import date, timedelta
from pathlib import Path
from urllib.parse import urljoin, urlsplit

from reviewers import review

EPOCH = date(1970, 1, 1)
DAYS = (14, 28, 56, 90)
LABELS = {
    "indexed": "В индексе",
    "errors": "Ошибка проверки",
    "unknown": "Неизвестен",
    "discovered": "Обнаружен",
    "crawled": "Просканирован",
    "other": "Вне индекса",
    "unchecked": "Нет проверки",
}


def read(path, default=None):
    return json.loads(path.read_text()) if path.exists() else default


def save(path, data, owner=None):
    """Replace only complete documents. Never hand a partially written file to the UI."""
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        tmp = Path(f.name)
        try:
            f.write(json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode())
            f.flush()
            if owner is not None:
                os.fchown(f.fileno(), owner, owner)
            os.fsync(f.fileno())
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)


def save_admin(cfg, suffix, data, create=False):
    """Replace `{server}-{site}{suffix}` in the admin's `editorial` folder. The web process owns that
    folder and can swap it for a link at any moment, so root never writes there by path: the folder
    is opened once without following links and every step goes through that descriptor. Without the
    folder (and not `create`) nothing is written and the answer is False."""
    owner = cfg.get("owner")
    folder = Path(cfg["admin"]) / "editorial"
    created = False
    if create:
        try:
            os.mkdir(folder, 0o750)
            created = True
        except FileExistsError:
            pass
    try:
        directory = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    except FileNotFoundError:
        if create:
            raise
        return False
    name = f"{cfg['server']}-{cfg['site']}{suffix}"
    tmp = f".{name}.{os.urandom(6).hex()}.tmp"
    try:
        if created and owner is not None:
            os.fchown(directory, owner, owner)
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=directory)
        try:
            with os.fdopen(fd, "wb") as f:
                f.write(json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode())
                f.flush()
                if owner is not None:
                    os.fchown(f.fileno(), owner, owner)
                os.fsync(f.fileno())
            os.replace(tmp, name, src_dir_fd=directory, dst_dir_fd=directory)
        except BaseException:
            try:
                os.unlink(tmp, dir_fd=directory)
            except FileNotFoundError:
                pass
            raise
    finally:
        os.close(directory)
    return True


def db(path):
    c = sqlite3.connect(Path(path).resolve().as_uri() + "?mode=ro", uri=True, timeout=4)
    c.execute("PRAGMA query_only=ON")
    c.execute("BEGIN")
    c.row_factory = sqlite3.Row
    return closing(c)


def status(r):
    if not r:
        return "unchecked"
    if r["verdict"] in ("PASS", "ERROR"):
        return "indexed" if r["verdict"] == "PASS" else "errors"
    return {
        "URL is unknown to Google": "unknown",
        "Discovered - currently not indexed": "discovered",
        "Crawled - currently not indexed": "crawled",
    }.get(r["coverage"], "other")


def destinations(body, origin, path):
    text = re.sub(r"```.*?```|`[^`\n]*`", "", body, flags=re.DOTALL)
    for href in re.findall(r"(?<!!)\[[^\]\n]+\]\(([^\s)]+)", text):
        try:
            if re.fullmatch(r"article:[a-z0-9_-]+", href):
                href = path.rstrip("/").rsplit("/", 1)[0] + "/" + href.split(":", 1)[1] + "/"
            u = urlsplit(urljoin(origin + path, href))
        except ValueError:
            continue
        if u.netloc == urlsplit(origin).netloc and u.path != path:
            yield u.path


def corpus(cfg):
    """Keep translated bodies out of the report and out of agent context."""
    default = cfg["language"]
    pages, originals, stale = {}, {}, []
    sql = """SELECT a.id, a.slug, l.lang, l.updated, l.version, l.source_version, o.version AS original,
             CASE WHEN l.lang=? THEN l.title END AS title, CASE WHEN l.lang=? THEN l.body END AS body
             FROM articles a JOIN texts l ON a.id=l.article_id
             LEFT JOIN texts o ON o.article_id=a.id AND o.lang=?
             WHERE a.site=? AND a.type=? AND a.status='published' ORDER BY a.slug,l.lang"""
    with db(cfg["content"]) as c:
        for r in c.execute(sql, (default, default, default, cfg["site"], cfg["type"])):
            lang = r["lang"]
            route = "/" + cfg["type"] + "/" + r["slug"] + "/"
            path = route if lang == default else "/" + lang + route
            pages[path] = {"article": r["id"], "lang": lang, "updated": r["updated"], "version": r["version"]}
            if lang == default:
                originals[path] = {"title": r["title"], "body": r["body"]}
            elif r["original"] is not None and (r["source_version"] or 0) < r["original"]:
                stale.append(path)
    return pages, originals, stale


def graph(originals, origin):
    links, repeats = {}, defaultdict(set)
    for p, r in originals.items():
        links[p] = sorted(set(destinations(r["body"], origin, p)).intersection(originals))
        for paragraph in r["body"].split("\n\n"):
            text = " ".join(paragraph.lower().split())
            if len(text) >= 160 and not text.startswith(("!", "#", "|", "```")):
                repeats[hashlib.sha256(text.encode()).hexdigest()].add(p)
    return links, [sorted(v) for v in repeats.values() if len(v) > 1]


def google(cfg, pages):
    key = str(cfg["server"]) + "/" + cfg["site"]
    search_file = Path(cfg["admin"]) / "search.sqlite"

    def unavailable():
        # A new project can propose briefs from public sources before the first sync.
        # Existing pilots must never advance without their required measurements.
        if cfg.get("strategy") and not cfg.get("pairs"):
            return {}, {}, None, None
        raise ValueError("Missing site or no final GSC data")

    if not search_file.exists():
        return unavailable()
    with db(search_file) as c:
        site = c.execute("SELECT origin,final,pages FROM sites WHERE site=?", (key,)).fetchone()
        if site and site["origin"].rstrip("/") != cfg["origin"]:
            raise ValueError("GSC site origin mismatch")
        if not site or site["final"] is None:
            return unavailable()
        end = site["final"]
        inspections = {
            r["page"]: dict(r)
            for r in c.execute(
                "SELECT page,verdict,coverage,checked,crawled,google_canonical,user_canonical,fetch,robots FROM inspected WHERE site=?",
                (key,),
            )
            if r["page"] in pages
        }
        search = {
            r["page"]: dict(r)
            for r in c.execute(
                """SELECT page,sum(impressions) AS impressions,sum(clicks) AS clicks,
                  round(sum(pos)/nullif(sum(impressions),0),1) AS position,count(distinct day) AS days
                  FROM pages WHERE site=? AND day BETWEEN ? AND ? GROUP BY page ORDER BY impressions DESC,page""",
                (key, end - 27, end),
            )
            if r["page"] in pages
        }
        return inspections, search, end, set(json.loads(site["pages"]))


def outcomes(cfg, pages, end):
    # All traffic, UTC, one count per session on the landing page. Never export session IDs.
    with db(cfg["visits"]) as c:
        rows = c.execute(
            """WITH landing AS (
            SELECT id, entry, entry_lang FROM sessions WHERE site=? AND started>=? AND started<?
            AND entry LIKE ?), completed AS (
            SELECT DISTINCT session FROM hits WHERE site=? AND kind=1 AND name=? AND ts>=? AND ts<?)
            SELECT entry, entry_lang,count(*),count(completed.session) FROM landing
            LEFT JOIN completed ON landing.id=completed.session GROUP BY entry,entry_lang""",
            (
                cfg["site"],
                (end - 27) * 86400,
                (end + 1) * 86400,
                "%/" + cfg["type"] + "/%",
                cfg["site"],
                cfg["goalEvent"],
                (end - 27) * 86400,
                (end + 1) * 86400,
            ),
        )
        result = defaultdict(Counter)
        for route, lang, n, done in rows:
            path = route.rstrip("/") + "/"
            if lang and lang != cfg["language"] and not path.startswith("/" + lang + "/"):
                path = "/" + lang + path
            if path in pages:
                result[path].update(sessions=n, goals=done)
        return dict(result)


def snapshot(cfg):
    pages, originals, stale = corpus(cfg)
    links, repeats = graph(originals, cfg["origin"])
    inspections, search, end, inventory = google(cfg, pages)
    outcomes_by_url = outcomes(cfg, pages, end) if end is not None else {}
    states = {p: status(inspections.get(p)) for p in pages}
    counts = Counter(states.values())
    metrics = {k: counts[k] for k in LABELS}
    metrics.update(
        total=len(pages),
        stale=len(stale),
        originals=len(originals),
        linked=sum(bool(u) for u in links.values()),
        edges=sum(map(len, links.values())),
        impressions=sum(r["impressions"] for r in search.values()),
        clicks=sum(r["clicks"] for r in search.values()),
        sessions=sum(r["sessions"] for r in outcomes_by_url.values()),
        goals=sum(r["goals"] for r in outcomes_by_url.values()),
        goalEvent=cfg["goalEvent"],
    )
    if end is None:
        metrics.update(impressions=None, clicks=None, sessions=None, goals=None, indexed=None)
    return {
        "pages": pages,
        "samples": {p: o["body"][:1600] for p, o in originals.items()},
        "titles": {p: o["title"] for p, o in originals.items()},
        "links": links,
        "repeats": repeats,
        "missing": sorted(pages.keys() - inventory) if inventory is not None else [],
        "stale": stale,
        "inspections": inspections,
        "states": states,
        "search": search,
        "outcomes": outcomes_by_url,
        "metrics": metrics,
        "period": {"from": str(EPOCH + timedelta(days=end - 27)), "to": str(EPOCH + timedelta(days=end))}
        if end is not None
        else {},
    }


def pilot_snapshot(pairs, data):
    return {
        p: {
            "inspection": data["inspections"].get(p),
            "version": data["pages"].get(p),
            "status": data["states"].get(p, "unchecked"),
            "search": data["search"].get(p),
            "traffic": data["outcomes"].get(p),
        }
        for pair in pairs
        for p in pair.values()
    }


def capture_baseline(pairs, data, path, today):
    if path.exists():
        raise ValueError("Existing baseline is immutable")
    baseline = pilot_snapshot(pairs, data)
    if not pairs or len(baseline) != 3 * len(pairs):
        raise ValueError("Pairs must be disjoint")
    for pair in pairs:
        src, t, c = [pair[k] for k in ("src", "target", "control")]
        if any(
            not baseline[p]["inspection"] or time.time() - baseline[p]["inspection"]["checked"] > 86400
            for p in (src, t, c)
        ):
            raise ValueError("Recheck all URLs before starting " + src)
        if (
            baseline[src]["status"] != "indexed"
            or baseline[t]["status"] not in ("unknown", "discovered", "crawled")
            or baseline[t]["status"] != baseline[c]["status"]
        ):
            raise ValueError("Re-match pair " + src)
        if any(t in data["links"][p] or c in data["links"][p] for p in data["links"] if data["states"][p] == "indexed"):
            raise ValueError("Target already linked from an indexed original " + src)
    save(path, {"date": str(today), "pairs": pairs, "pages": baseline, "at": int(time.time())})


def pilot(cfg, data, folder, today):
    base = read(folder / "baseline.json")
    pairs = base["pairs"] if base else cfg["pairs"]
    now = pilot_snapshot(pairs, data)
    rows = []
    for pair in pairs:
        row = dict(pair, live=pair["target"] in data["links"].get(pair["src"], []))
        for part in ("target", "control"):
            p = pair[part]
            row[part + "Now"] = LABELS[now[p]["status"]] if now[p]["version"] else "Нет в CMS"
            row[part + "Before"] = LABELS[base["pages"][p]["status"]] if base else "—"
        rows.append(row)
    startfile = folder / "start.json"
    if base and not startfile.exists() and rows and all(r["live"] for r in rows):
        if base["date"] != str(today):
            raise ValueError("Stale baseline, confirm the actual start date")
        save(startfile, {"date": str(today), "pages": now})
    launch = read(startfile, {})
    start = launch.get("date", "")
    for row in rows:
        row["changed"] = [
            p
            for p in (row["src"], row["target"], row["control"])
            if start and launch["pages"][p]["version"] != now[p]["version"]
        ]
        row["additional"] = sorted(
            p
            for p, targets in data["links"].items()
            if row["control"] in targets or (row["target"] in targets and row["src"] != p)
        )
    checks = []
    if start:
        for day in DAYS:
            due = date.fromisoformat(start) + timedelta(days=day)
            record = folder / f"day-{day}.json"
            if (
                today >= due
                and not record.exists()
                and all(
                    item["inspection"]
                    and date.fromtimestamp(item["inspection"]["checked"]) >= due
                    and item["status"] != "errors"
                    for item in now.values()
                )
            ):
                save(record, {"date": str(today), "period": data["period"], "pages": now, "links": rows})
            checks.append({"day": day, "date": str(due), "done": record.exists()})
    return {"start": start, "checks": checks, "pairs": rows}


def action(data, action, priority, title, detail, path, source, due, related=""):
    page = data["pages"][path]
    key = f"{action}\n{path}\n{related}\n{source}"
    return {
        "id": hashlib.sha256(key.encode()).hexdigest()[:20],
        "title": title,
        "detail": detail,
        "action": action,
        "priority": priority,
        "date": str(due),
        "path": path,
        "lang": page["lang"],
        "source": source,
        "related": related,
        "article": page["article"],
    }


def rules(data, today, locked):
    for p, st in data["states"].items():
        if st == "errors":
            yield action(
                data,
                "inspect",
                0,
                "Повторить проверку Google",
                "Ошибка запроса не определяет, есть ли страница в индексе.",
                p,
                "URL Inspection",
                today,
            )
    for p in data["missing"][:12]:
        yield action(
            data,
            "inspect",
            0,
            "Сверить список адресов",
            "Текст опубликован в CMS. В последнем списке для Google этот адрес отсутствует.",
            p,
            "Сверка CMS",
            today,
        )
    inbound = Counter(dest for targets in data["links"].values() for dest in targets)
    uncovered = [
        p
        for p in data["titles"]
        if p not in locked and not inbound[p] and data["states"][p] in ("unknown", "discovered", "crawled")
    ]
    for p in sorted(uncovered, key=lambda p: data["inspections"][p]["checked"])[:3]:
        yield action(
            data,
            "inspect",
            1,
            "Проверить путь к статье",
            LABELS[data["states"][p]]
            + ". Не найдено входящих ссылок из текста других руководств на основном языке. Проверить каталог и подходящие материалы.",
            p,
            "Внутренние ссылки",
            today + timedelta(days=1),
        )
    for p in data["stale"]:
        yield action(
            data,
            "translate",
            1,
            "Сверить перевод с оригиналом",
            LABELS[data["states"][p]] + ". Сравнить изменения перед обновлением перевода.",
            p,
            "Версии CMS",
            today,
        )
    for group in data["repeats"][:12]:
        p = next((p for p in group if p not in locked), None)
        if p:
            related = next(x for x in group if x != p)
            yield action(
                data,
                "review",
                2,
                "Проверить повтор абзаца",
                f"Одинаковый фрагмент есть в {len(group)} материалах. Оставить, если это необходимая инструкция.",
                p,
                "Сравнение текстов",
                today + timedelta(days=3),
                related,
            )
    for p, row in list(data["search"].items())[:12]:
        if p in locked or row["clicks"] or row["impressions"] < 5:
            continue
        n = row["impressions"]
        wait = row["days"] < 3 or n < 30
        yield action(
            data,
            "watch" if wait else "review",
            2 if wait else 1,
            "Проверить повторяемость показов" if wait else "Сверить ответ с запросом",
            f"{n} показов за {row['days']} дн. с показами, кликов нет. Средняя позиция {row['position']}. "
            + ("Пока мало данных для изменения заголовка." if wait else "Проверить сниппет и начало текста."),
            p,
            "Search Console",
            today + timedelta(days=7 if wait else 1),
        )


def run(cfg, role=None, baseline=False, publish=True):
    from reviewers import EFFORT, MODEL, ROLES

    folder = Path(cfg["state"])
    folder.mkdir(mode=0o700, parents=True, exist_ok=True)
    today = date.today()
    with (folder / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if cfg.get("strategy"):
            import strategy

            if cfg.get("automation"):
                import platform_data

                before = platform_data.inputs_hash(cfg)
            cfg = strategy.settings(cfg, strategy.decisions(cfg))
        elif role in ("keyword", "competitor", "architect", "overlap", "strategist", "writer", "mentions"):
            raise ValueError("Enable strategy in the site configuration first")
        data = snapshot(cfg)
        if baseline:
            capture_baseline(cfg["pairs"], data, folder / "baseline.json", today)
        plan = {
            "available": True,
            "server": cfg["server"],
            "site": cfg["site"],
            "profile": cfg["profile"],
            "metrics": data["metrics"],
            "period": data["period"],
            "agents": [],
        }
        locked = set(cfg.get("reserved", []))
        if cfg.get("pairs"):
            plan["pilot"] = pilot(cfg, data, folder, today)
            locked.update(p for pair in cfg["pairs"] for p in pair.values())
        tasks = list(rules(data, today, locked))
        for p in cfg.get("reserved", []):
            if p in data["pages"]:
                tasks.append(
                    action(
                        data,
                        "review",
                        1,
                        "Сверить подготовленную редакцию",
                        "Для страницы зарезервирована отдельная правка. Проверить её статус до новых предложений и сохранить адрес.",
                        p,
                        "План редактора",
                        today,
                    )
                )
        failure = False
        if cfg.get("agents"):
            for key, (name, _) in ROLES.items():
                if key == "index" and not data["period"]:
                    plan["agents"].append(
                        dict(
                            name=name,
                            model=MODEL,
                            effort=EFFORT,
                            status="pending",
                            at=0,
                            summary="Ожидаем первую выгрузку Search Console.",
                        )
                    )
                    continue
                path = folder / (key + ".json")
                result = read(
                    path,
                    {
                        "name": name,
                        "model": MODEL,
                        "effort": EFFORT,
                        "status": "pending",
                        "at": 0,
                        "summary": "",
                        "items": [],
                    },
                )
                if key == role and (result["status"] != "ok" or date.fromtimestamp(result["at"]) != today):
                    try:
                        result = review(cfg, key, data, locked, today)
                    except (ValueError, TypeError, KeyError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
                        print(key, "failed:", type(exc).__name__, flush=True)
                        result = {
                            "name": name,
                            "model": MODEL,
                            "effort": EFFORT,
                            "status": "error",
                            "at": int(time.time()),
                            "summary": "Не удалось завершить запуск. Проверить журнал задачи.",
                            "items": [],
                        }
                        failure = True
                    save(path, result)
                    save(folder / "history" / f"{today}-{key}.json", result)
                plan["agents"].append({k: v for k, v in result.items() if k != "items"})
                if result["status"] != "ok" or (today - date.fromtimestamp(result["at"])).days > 8:
                    continue
                for item in result["items"]:
                    p, o = item["path"], item["related"]
                    if (
                        p in locked
                        or p not in data["links"]
                        or o
                        and (o in locked or o not in data["links"] or o in data["links"][p])
                    ):
                        continue
                    kind = {"editor": "link", "index": "inspect", "research": "refresh"}[key]
                    tasks.append(
                        action(
                            data,
                            kind,
                            1,
                            item["title"],
                            item["detail"],
                            p,
                            name,
                            date.fromtimestamp(result["at"]) + timedelta(days=(1 if key == "editor" else 0)),
                            o,
                        )
                    )
        if plan.get("pilot", {}).get("start"):
            for r in plan["pilot"]["pairs"]:
                if (r["changed"] or r["additional"]) and r["src"] in data["pages"]:
                    notes = []
                    if r["changed"]:
                        notes.append("Изменения страниц после запуска — " + ", ".join(r["changed"]))
                    if r["additional"]:
                        notes.append("Другие входящие ссылки — " + ", ".join(r["additional"][:3]))
                    tasks.append(
                        action(
                            data,
                            "review",
                            0,
                            "Проверить условия сравнения",
                            ". ".join(notes),
                            r["src"],
                            "Условия пилота",
                            today,
                            r["control"],
                        )
                    )
                if not r["live"] and r["src"] in data["pages"]:
                    tasks.append(
                        action(
                            data,
                            "review",
                            0,
                            "Проверить исчезновение ссылки",
                            "Запланированная ссылка пропала из текста. Зафиксировать отклонение от условий эксперимента.",
                            r["src"],
                            "Контроль пилота",
                            today,
                            r["target"],
                        )
                    )
        if cfg.get("strategy") and cfg.get("agents"):
            failure |= strategy.build(cfg, role, data, locked, today, plan, tasks, publish)
            if cfg.get("automation"):
                import dispatcher
                import insights

                plan.update(origin=cfg["origin"], automation=cfg["automation"], inputsHash=before)
                plan["runs"] = dispatcher.report(cfg)
                failure |= platform_data.mentions(cfg, role, today, plan)
                plan["insights"] = insights.collect(cfg, data, locked, today)
        previous = read(folder / "latest.json", {})
        earlier = {t["id"]: t["date"] for t in previous.get("tasks", [])}
        unique = {}
        for task in tasks:
            if task["action"] != "write":
                task["date"] = earlier.get(task["id"], task["date"])
            unique[task["id"]] = task
        ordered = sorted(unique.values(), key=lambda t: (t["priority"], t["date"], t["id"]))
        # A burst of indexing errors must not evict an approved brief from the editor.
        plan["tasks"] = [t for i, t in enumerate(ordered) if i < 250 or t["action"] == "write"]
        plan["generatedAt"] = int(time.time())
        if len(json.dumps(plan, ensure_ascii=False, separators=(",", ":")).encode()) > 1024 * 1024:
            raise ValueError("Plan exceeds WebAdmin limit")
        save(folder / "latest.json", plan)
        save(
            folder / "daily" / f"{today}.json",
            {
                "metrics": data["metrics"],
                "period": data["period"],
                "at": plan["generatedAt"],
                "pages": data["pages"],
                "tasks": [{k: t[k] for k in ("id", "path", "action")} for t in plan["tasks"]],
                "states": data["states"],
                "search": data["search"],
                "outcomes": data["outcomes"],
                "links": data["links"],
            },
        )
        if publish:
            save_admin(cfg, ".json", plan, create=True)
        print(cfg["site"], role or "snapshot", plan["metrics"], len(plan["tasks"]), "tasks", flush=True)
        return int(failure)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("config", type=Path)
    parser.add_argument(
        "--role",
        choices=[
            "index",
            "editor",
            "research",
            "keyword",
            "competitor",
            "architect",
            "overlap",
            "strategist",
            "writer",
            "mentions",
        ],
    )
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--no-publish", action="store_true")
    args = parser.parse_args()
    raise SystemExit(run(read(args.config), args.role, args.baseline, not args.no_publish))
