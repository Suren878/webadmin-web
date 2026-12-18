"""Local editorial evidence. Raw query text belongs only in opportunities, never in a reviewer prompt."""

import json
import re
import time
from collections import Counter, defaultdict
from datetime import date, datetime, timedelta, timezone
from pathlib import Path

EPOCH = date(1970, 1, 1)
WINDOWS = (7, 14, 30, 90)
# Keep the last checkpoint visible for the next weekly review even if it falls between runs.
EDIT_AGE = WINDOWS[-1] + 7
ROLES = {
    "architect": ("Content Architect", "Группы статей и пробелы в навигации"),
    "overlap": ("Cannibalization Detector", "Пересечения страниц по запросам GSC"),
    "strategist": ("SEO Strategist", "Динамика поиска и целей, результаты после правок"),
}

# Ignore common scaffolding of article titles. No stemming or assumptions about product features.
STOP = set(
    "to of an in on at as by is it be if my no up so go из на по от за до об во не ли "
    "the how what where when why does do did can you your need with without from that this into and or "
    "for are via not using use free online guide step steps mean means was were after before should will "
    "как что где когда почему зачем без для или при это его она они вам нужно".split()
)


def clusters(data, paths):
    """Repeated title phrases suggest groups. Pick a hub, then a missing route to a more specific article."""
    titles = data["titles"]
    links = {p: set(data["links"].get(p, ())) & paths for p in paths}
    inbound = Counter(q for dest in links.values() for q in dest)
    groups = defaultdict(set)
    for p in paths:
        words = re.findall(r"[^\W_]+", titles[p].casefold())
        for i, word in enumerate(words):
            if word in STOP or len(word) < 3 or word.isnumeric():
                continue
            groups[word].add(p)
            if i and words[i - 1] not in STOP and len(words[i - 1]) >= 2:
                groups[words[i - 1] + " " + word].add(p)

    # Prefer descriptive phrases over generic single words. Avoid several variations of the same group.
    result, used = [], set()
    for topic, pages in sorted(groups.items(), key=lambda t: (" " not in t[0], -len(t[1]), t[0])):
        if not 2 <= len(pages) <= max(3, len(paths) // 3) or len(pages - used) < 2:
            continue
        hub = min(pages, key=lambda p: (
            -len(links[p] & pages), -inbound[p], -data["search"].get(p, {}).get("impressions", 0), len(titles[p]), p
        ))
        missing = pages - {hub} - links[hub]
        target = min(missing, key=lambda p: (inbound[p], p)) if missing else ""
        result.append(dict(topic=topic[:72], size=len(pages), path=hub, related=target, missing=len(missing)))
        used.update(pages)
        if len(result) == 40:
            break
    return result


def query_evidence(c, params):
    # Compare identical queries within a country. Sharing a phrase across different markets
    # or seeing two titles with the same words does not establish competition.
    scope = """FROM queries WHERE site=? AND day BETWEEN ? AND ? AND page IN (SELECT value FROM json_each(?))
               AND impressions>0 AND trim(query)<>''"""
    opportunities = c.execute(
        """SELECT page AS path,query,sum(impressions) AS impressions,sum(clicks) AS clicks,
                  round(1.0*sum(pos)/sum(impressions),1) AS position,count(DISTINCT day) AS days """
        + scope
        + """ AND length(query)<=160 GROUP BY page,query
              ORDER BY impressions DESC,days DESC,clicks,page,query LIMIT 100""",
        params,
    )
    overlap = c.execute(
        """WITH phrases AS (
             SELECT query,country,page,sum(impressions) AS n,count(DISTINCT day) AS active """
        + scope
        + """ GROUP BY query,country,page
           )
           SELECT a.page AS path,b.page AS related,count(DISTINCT a.query) AS shared,
                  sum(a.n) AS impressions,sum(b.n) AS otherImpressions,max(min(a.active,b.active)) AS days
           FROM phrases a JOIN phrases b ON a.query=b.query AND a.country=b.country AND a.page<b.page
           GROUP BY a.page,b.page
           ORDER BY days DESC,shared DESC,min(sum(a.n),sum(b.n)) DESC,a.page,b.page LIMIT 50""",
        params,
    )
    return [dict(row) for row in opportunities], [dict(row) for row in overlap]


def traffic(c, cfg, start, end, paths):
    """All sources in UTC. Count a landing session once even if the goal fires several times."""
    seconds = (start * 86400, (end + 1) * 86400)
    active_days = c.execute(
        "SELECT DISTINCT started/86400 FROM sessions WHERE site=? AND started>=? AND started<?",
        (cfg["site"], *seconds),
    )
    covered = {row[0] for row in active_days}
    rows = c.execute(
        """SELECT s.entry,s.started/86400 AS day,
              (SELECT min(ts)/86400 FROM hits h WHERE h.session=s.id AND h.site=s.site
               AND h.kind=1 AND h.name=? AND h.ts>=s.started AND h.ts<?) AS goal_day,
              count(*) AS sessions
           FROM sessions s WHERE s.site=? AND s.started>=? AND s.started<? AND s.entry LIKE ?
             AND (s.entry_lang=? OR s.entry_lang='')
           GROUP BY s.entry,day,goal_day""",
        (cfg["goalEvent"], seconds[1], cfg["site"], *seconds, "/" + cfg["type"] + "/%", cfg["language"]),
    )
    totals = defaultdict(list)
    for entry, day, goal_day, count in rows:
        path = entry.rstrip("/") + "/"
        if path in paths:
            totals[path].append((day, goal_day, count))
    return covered, totals


def period(search, visits, covered, first, start, days):
    stop = start + days
    views = clicks = sessions = goals = None
    if first is not None and first <= start:
        rows = [v for day, v in search.items() if start <= day < stop]
        views = sum(v[0] for v in rows)
        clicks = sum(v[1] for v in rows)
    # A missing day of tracking anywhere on the site makes a rate comparison unreliable.
    if covered.issuperset(range(start, stop)):
        entered = [(goal, n) for day, goal, n in visits if start <= day < stop]
        if entered:
            sessions = sum(n for _, n in entered)
            goals = sum(n for goal, n in entered if goal is not None and goal < stop)
    return dict(impressions=views, clicks=clicks, sessions=sessions, goals=goals)


def enough(a, b, field):
    threshold = {"impressions": 30, "sessions": 20}[field]
    return min(a[field] or 0, b[field] or 0) >= threshold


def comparison(path, start, days, search, visits, covered, first, *, edit=False):
    """Two equal periods. Exclude the day of an edit from both."""
    before, after = [
        period(search[path], visits[path], covered, first, day, days)
        for day in (start - days, start + int(edit))
    ]
    if enough(before, after, "impressions") or enough(before, after, "sessions"):
        return dict(path=path, days=days, before=before, after=after)


def adjustment(row):
    """Review thresholds, not statistical significance. Prefer losses to gains on conflicting metrics."""
    a, b = row["before"], row["after"]
    signals = []
    if enough(a, b, "impressions"):
        for key, label, base, diff in (("clicks", "Клики GSC", 10, 5), ("impressions", "Показы GSC", 30, 15)):
            x, y = a[key], b[key]
            if x >= base and abs(y - x) >= max(diff, x * 0.3):
                signals.append((1 if y < x else 2, key, f"{label} за {row['days']} дн. {x} → {y}."))
    if enough(a, b, "sessions") and a["goals"] + b["goals"] >= 5:
        # Compare rates exactly at the five-percentage-point cutoff.
        change = b["goals"] * a["sessions"] - a["goals"] * b["sessions"]
        if 20 * abs(change) >= a["sessions"] * b["sessions"]:
            reason = (
                f"Доля визитов с целью за {row['days']} дн. по всем источникам "
                f"{a['goals']}/{a['sessions']} → {b['goals']}/{b['sessions']}."
            )
            signals.append((1 if change < 0 else 2, "goals", reason))
    if signals:
        priority, metric, reason = min(signals, key=lambda v: v[0])
        return dict(path=row["path"], priority=priority, metric=metric, reason=reason)


def utc_day(stamp):
    if not stamp:
        return None
    try:
        # the site server writes `…Z`, which Python reads only from 3.11
        value = datetime.fromisoformat(stamp[:-1] + "+00:00" if isinstance(stamp, str) and stamp.endswith("Z") else stamp)
    except (ValueError, TypeError):
        return None
    if value.tzinfo:
        value = value.astimezone(timezone.utc)
    return (value.date() - EPOCH).days


def impact(cfg, data, paths, end, stats):
    """A previous suggestion is context, not proof the editor implemented it."""
    from planner import db, read

    candidates = []
    for p in paths:
        page = data["pages"][p]
        if page["version"] > 1:
            day = utc_day(page.get("updated"))
            if day is not None and WINDOWS[0] <= end - day <= EDIT_AGE:
                candidates.append((day, p))
    if not candidates:
        return []
    with db(cfg["content"]) as c:
        published = dict(c.execute(
            "SELECT id,published FROM articles WHERE site=? AND type=? AND status='published'",
            (cfg["site"], cfg["type"]),
        ))
    rows = []
    previous_day = previous = None
    for day, p in sorted(candidates, reverse=True):
        page = data["pages"][p]
        since = utc_day(published.get(page["article"]))
        for days in WINDOWS:
            if day + days > end or since is None or day - days <= since:
                continue
            row = comparison(p, day, days, *stats, edit=True)
            if not row:
                continue
            if previous_day != day:
                name = str(EPOCH + timedelta(days=day - 1)) + ".json"
                previous = read(Path(cfg["state"]) / "daily" / name, {})
                previous_day = day
            past = previous.get("pages", {}).get(p, {})
            matches = past.get("article") == page["article"] and past.get("version", 0) < page["version"]
            row["date"] = str(EPOCH + timedelta(days=day))
            row["tasks"] = [
                task["id"] for task in previous.get("tasks", [])
                if matches and task["path"] == p
            ][:3]
            rows.append(row)
        if len(rows) >= 96:
            break
    return rows


def collect(cfg, data, locked, today):
    from planner import db

    paths = data["titles"].keys() - set(locked)
    evidence = dict(opportunities=[], overlap=[], clusters=clusters(data, paths), trends=[], impact=[], adjustments=[])
    if not paths or not data.get("period", {}).get("to"):
        return evidence
    end = (date.fromisoformat(data["period"]["to"]) - EPOCH).days
    if end >= (today - EPOCH).days:
        raise ValueError("Incomplete reporting day")
    start = end - EDIT_AGE - WINDOWS[-1]
    key = f"{cfg['server']}/{cfg['site']}"
    selected = json.dumps(sorted(paths))
    search = defaultdict(dict)
    with db(Path(cfg["admin"]) / "search.sqlite") as c:
        site = c.execute("SELECT origin,first,final FROM sites WHERE site=?", (key,)).fetchone()
        if not site or site["origin"].rstrip("/") != cfg["origin"] or site["final"] is None or site["final"] < end:
            raise ValueError("Site or final search period changed")
        evidence["opportunities"], evidence["overlap"] = query_evidence(c, (key, end - 27, end, selected))
        for p, day, views, clicks in c.execute(
            """SELECT page,day,sum(impressions),sum(clicks) FROM pages WHERE site=? AND day BETWEEN ? AND ?
               AND page IN (SELECT value FROM json_each(?)) GROUP BY page,day""",
            (key, start, end, selected),
        ):
            search[p][day] = (views, clicks)
    with db(cfg["visits"]) as c:
        covered, visits = traffic(c, cfg, start, end, paths)
    stats = search, visits, covered, site["first"]
    trends = [row for p in sorted(paths) if (row := comparison(p, end - 27, 28, *stats))]
    changes = [change for row in trends if (change := adjustment(row))]
    evidence["adjustments"] = sorted(changes, key=lambda r: r["priority"])[:100]
    ranks = {r["path"]: i for i, r in enumerate(evidence["adjustments"])}
    evidence["trends"] = sorted(trends, key=lambda r: ranks.get(r["path"], 100))[:100]
    evidence["impact"] = impact(cfg, data, paths, end, stats)
    return evidence


def item(row, title, detail, priority):
    return dict(path=row["path"], related=row.get("related", ""), title=title, detail=detail, priority=priority)


def architecture(evidence, data):
    groups = evidence["clusters"]
    items = []
    for row in groups:
        target = row["related"]
        if target in data["titles"] and row["path"] in data["links"] and target not in data["links"][row["path"]]:
            items.append(item(
                row,
                f"Проверить навигацию по теме «{row['topic']}»",
                f"По заголовкам найдено материалов по теме — {row['size']}. Из текста опорной статьи "
                f"нет переходов к {row['missing']} из них. Проверьте, где читателю понадобится "
                f"«{data['titles'][target][:120]}». Если это следующий шаг, предложите ссылку у нужного раздела.",
                2,
            ))
    summary = f"Групп по общим словам в заголовках — {len(groups)}. Вариантов перехода к смежной статье — {len(items)}. "
    return summary + "Проверены ссылки в тексте оригиналов. Близость тем нужно подтвердить.", items


def competition(evidence):
    items = []
    for row in evidence["overlap"]:
        repeated = row["days"] >= 2
        action = (
            "Сопоставьте в GSC запросы и смену ведущего адреса по дням. Если задачи читателя совпадают, "
            "уточните, какой вопрос решает каждая статья."
            if repeated else
            "Проверьте через неделю, повторяется ли пересечение. Пока рано менять статьи."
        )
        items.append(item(
            row,
            "Сверить ответы по общим запросам" if repeated else "Перепроверить пересечение запросов",
            f"За 28 дней в GSC общих запросов в одних и тех же странах — {row['shared']}. "
            f"Показов по ним у этих страниц соответственно {row['impressions']} и {row['otherImpressions']}. " + action,
            2 if repeated else 3,
        ))
    if not evidence["opportunities"] and not items:
        return "Нет открытых запросов GSC за 28 дней у свободных оригиналов. По заголовкам конкуренцию не определить.", []
    summary = f"Пар с общими запросами GSC в одной стране за 28 дней — {len(items)}. "
    return summary + "Совпадение фразы само по себе не доказывает потерю трафика. Часть запросов Google скрывает.", items


def describe(row):
    a, b = row["before"], row["after"]
    parts = []
    if a["impressions"] is not None and b["impressions"] is not None:
        parts.append(f"GSC, показы {a['impressions']} → {b['impressions']}, клики {a['clicks']} → {b['clicks']}.")
    if a["sessions"] and b["sessions"]:
        parts.append(
            f"Визиты с целью по всем источникам {a['goals']}/{a['sessions']} → {b['goals']}/{b['sessions']}."
        )
    return " ".join(parts)


def strategy(evidence, data, paths, event):
    def total(source, field):
        return sum(data[source].get(p, {}).get(field, 0) for p in paths)

    summary = (
        f"Свободных оригиналов — {len(paths)}. За 28 дней в GSC показов — {total('search', 'impressions')}, "
        f"кликов — {total('search', 'clicks')}. По всем источникам визитов с целью {event} — "
        f"{total('outcomes', 'goals')} из {total('outcomes', 'sessions')}. "
    )
    if not evidence["trends"] and not evidence["impact"]:
        return summary + "Для сравнения нужно по 30 показов или 20 визитов на страницу в каждом из двух периодов.", []

    # For each edit show its longest complete checkpoint. Keep all eligible windows in the evidence.
    latest = {r["path"]: r for r in evidence["impact"]}
    summary += (
        f"Сравнимых страниц за два периода по 28 дней — {len(evidence['trends'])}. "
        f"Предложений изменить приоритет — {len(evidence['adjustments'])}. Правок с замерами — {len(latest)}."
    )
    items = []
    for row in latest.values():
        context = "Накануне была задача по этому адресу. " if row["tasks"] else ""
        change = adjustment(row)
        items.append(item(
            row,
            f"Сверить результат через {row['days']} дн. после правки",
            f"{context}Сравнение за {row['days']} дн. до и после {row['date']} без дня изменения. "
            + describe(row)
            + " Сверьте версии, сезонность и изменения на сайте. По этим данным нельзя установить причину.",
            change["priority"] if change else 3,
        ))
    trends = {r["path"]: r for r in evidence["trends"]}
    for change in evidence["adjustments"]:
        row = trends[change["path"]]
        check = (
            f"Сравните шаги до {event}, проверьте доступность действия и регистрацию события."
            if change["metric"] == "goals" else "Сверьте индексацию и запросы с самыми большими изменениями в GSC."
        )
        items.append(item(
            row,
            "Проверить снижение показателей" if change["priority"] == 1 else "Разобрать источник роста",
            "Последние 28 дней против предыдущих 28. " + describe(row) + " " + check,
            change["priority"],
        ))
    return summary, items


def analyze(cfg, role, data, locked, today, *, limit=3):
    paths = data["titles"].keys() - set(locked)
    evidence = data["strategy"]
    if not paths:
        summary, items = "Нет свободных оригиналов для проверки.", []
    elif role == "architect":
        summary, items = architecture(evidence, data)
    elif not data.get("period", {}).get("to"):
        summary, items = "Нет завершённого периода GSC для сравнения.", []
    elif role == "overlap":
        summary, items = competition(evidence)
    else:
        summary, items = strategy(evidence, data, paths, cfg["goalEvent"])
    selected = {}
    for row in sorted(items, key=lambda r: r["priority"]):
        if len(selected) >= limit:
            break
        p, other = row["path"], row["related"]
        if p in paths and (not other or other in paths and other != p):
            selected.setdefault(p, row)
    return dict(
        name=ROLES[role][0], model="Локальные правила", effort="", status="ok", at=int(time.time()),
        summary=summary[:400], items=list(selected.values()),
    )
