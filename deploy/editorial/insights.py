"""Private, read-only views. The planner must never pass these data to a reviewer."""

import json
import os
import re
import stat
from collections import Counter, defaultdict
from datetime import date, timedelta
from pathlib import Path
from urllib.parse import urlsplit

import discovery
import signals

MAX_FILE = 128 * 1024
HISTORY = 90
TOP = 80


def size(value):
    return len(json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()) + 1


def unique_object(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("Duplicate JSON key")
    return result


def document(path):
    # The admin writes the import. Open its directory and the file without following links.
    directory = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fd = os.open(path.name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
    finally:
        os.close(directory)
    with os.fdopen(fd, "rb") as stream:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode) or info.st_size > MAX_FILE:
            raise ValueError("Invalid input file")
        raw = stream.read(MAX_FILE + 1)
    if len(raw) > MAX_FILE:
        raise ValueError("Oversized input file")
    doc = json.loads(raw.decode("utf-8"), object_pairs_hook=unique_object)
    if not isinstance(doc, dict):
        raise ValueError("Expected object")
    size(doc)  # Reject escaped lone surrogates and non-finite numbers.
    return doc


def valid_text(value, limit):
    return (isinstance(value, str) and 0 < len(value) <= limit and value == value.strip()
            and not re.search(r"[\x00-\x1f\x7f-\x9f]", value))


def validate_metrics(doc, cfg, today):
    if (
        doc.keys() != {"server", "site", "source", "market", "date", "rows"}
        or type(doc["server"]) is not int or doc["server"] != cfg["server"] or doc["site"] != cfg["site"]
        or not valid_text(doc["source"], 80)
        or not re.fullmatch(r"[A-Z]{2}|GLOBAL", doc["market"])
        or not re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}", doc["date"])
        or not signals.EPOCH <= date.fromisoformat(doc["date"]) <= today
        or not isinstance(doc["rows"], list) or not 1 <= len(doc["rows"]) <= 200
    ):
        raise ValueError("Invalid keyword metrics")
    values = {}
    for row in doc["rows"]:
        if (
            not isinstance(row, dict) or row.keys() != {"query", "volume", "difficulty"}
            or not valid_text(row["query"], 120) or row["query"].lower() in values
            or row["volume"] is None and row["difficulty"] is None
        ):
            raise ValueError("Invalid keyword")
        for field, limit in (("volume", 10**10), ("difficulty", 100)):
            n = row[field]
            if n is not None and (type(n) is not int or not 0 <= n <= limit):
                raise ValueError("Invalid measurement")
        values[row["query"].lower()] = {key: row[key] for key in ("volume", "difficulty")}
    meta = {k: doc[k] for k in ("source", "market", "date")}
    return dict(meta, count=len(values)), values


def external(cfg, today):
    path = Path(cfg["admin"]) / "editorial" / f"{cfg['server']}-{cfg['site']}.keywords.json"
    try:
        try:
            doc = document(path)
        except FileNotFoundError:
            doc = document(Path(cfg["state"]) / "keyword-metrics.json")
        return validate_metrics(doc, cfg, today)
    except FileNotFoundError:
        return None, {}
    except (OSError, ValueError, TypeError, RecursionError):
        return {"error": True}, {}


def phrase(text):
    return text.strip().lower()


def measurement(series, start, days):
    totals = [series[i] for i in range(start, start + days) if i in series]
    if not totals:
        return None
    impressions, clicks, weighted = map(sum, zip(*totals))
    return dict(impressions=impressions, clicks=clicks, position=round(weighted / impressions, 1),
                ctr=round(clicks / impressions, 6), days=len(totals))


def points(series, start, length):
    """Fixed calendar slots [impressions, clicks, average position]. Null preserves gaps."""
    result = []
    for day in range(start, 56, length):
        m = measurement(series, day, length)
        result.append([m["impressions"], m["clicks"], m["position"]] if m else None)
    return result


def search(cfg, end, tracked):
    from planner import db

    key = f"{cfg['server']}/{cfg['site']}"
    daily = defaultdict(dict)
    pages = defaultdict(list)
    # Sync stores same-site pages as paths and foreign hosts as absolute URLs.
    scope = """FROM queries WHERE site=? AND day BETWEEN ? AND ? AND impressions>0
               AND page LIKE '/%' AND page NOT LIKE '//%' AND length(query) BETWEEN 1 AND 120"""
    selected = scope + " AND phrase(query) IN (SELECT value FROM json_each(?))"
    with db(Path(cfg["admin"]) / "search.sqlite") as c:
        site = c.execute("SELECT origin,first,final FROM sites WHERE site=?", (key,)).fetchone()
        if not site or site["origin"].rstrip("/") != cfg["origin"] or site["final"] is None or site["final"] < end:
            raise ValueError("Site or final search period changed")
        c.create_function("phrase", 1, phrase, deterministic=True)
        top = c.execute(
            "SELECT phrase(query) AS q " + scope +
            " AND trim(query)<>'' GROUP BY q ORDER BY sum(impressions) DESC,q LIMIT ?",
            (key, end - 27, end, TOP),
        )
        names = {**{q: q for (q,) in top if valid_text(q, 120)}, **tracked}
        chosen = json.dumps(list(names))
        for q, day, views, clicks, pos in c.execute(
            "SELECT phrase(query) AS q,day,sum(impressions),sum(clicks),sum(pos) " + selected + " GROUP BY q,day",
            (key, end - 55, end, chosen),
        ):
            daily[q][day - (end - 55)] = (views, clicks, pos)
        for q, path, views, clicks, pos in c.execute(
            "SELECT phrase(query) AS q,page,sum(impressions) AS n,sum(clicks),sum(pos) " + selected +
            " AND length(page)<=300 GROUP BY q,page ORDER BY q,n DESC,page",
            (key, end - 27, end, chosen),
        ):
            if len(pages[q]) < 3 and "\\" not in path and "?" not in path and path.isprintable():
                pages[q].append([path, views, clicks, round(pos / views, 1)])
    return names, daily, pages, site["first"]


def queries(cfg, data, today):
    meta, values = external(cfg, today)
    tracked = {phrase(q): q for q in cfg.get("automation", {}).get("keywords", []) if valid_text(q, 120)}
    result = dict(external=meta, rows=[], coverage=0, top=TOP)
    if data.get("period", {}).get("to"):
        last = date.fromisoformat(data["period"]["to"])
        if last >= today:
            raise ValueError("Incomplete reporting day")
        end = (last - signals.EPOCH).days
        names, daily, pages, first = search(cfg, end, tracked)
        if first is not None:
            result["coverage"] = max(0, min(56, end - first + 1))
    else:
        names, daily, pages = tracked, {}, {}

    # Always include the watch list. Spend the remaining space on frequent searches.
    budget = 100 * 1024
    for q, label in {**tracked, **names}.items():
        series = daily.get(q, {})
        row = dict(query=label, **values.get(q, {}))
        if series:
            row.update(current=measurement(series, 28, 28), weeks=points(series, 0, 7))
            if row["current"]:
                row.update(days=points(series, 28, 1), pages=pages.get(q, []))
            if result["coverage"] == 56:
                row["previous"] = measurement(series, 0, 28)
        if q in tracked and size(row) > 2000:
            row.pop("pages", None)
        if q in tracked and size(row) > 2000:
            row.pop("days", None)
        budget -= size(row)
        if budget < 0:
            result["partial"] = True
            break
        result["rows"].append(row)
    return result


def graph(data, locked):
    """IDs index nodes. Count links in the full inventory even on a truncated map."""
    titles = data["titles"]
    links = {p: set(data["links"].get(p, ())).intersection(titles) - {p} for p in titles}
    incoming = Counter(q for targets in links.values() for q in targets)
    clusters = data.get("strategy", {}).get("clusters")
    if clusters is None:
        clusters = signals.clusters(data, titles.keys() - set(locked))
    featured = {p for g in clusters for p in (g["path"], g["related"])}
    order = sorted(titles, key=lambda p: (p not in locked, p not in featured, -incoming[p], p))
    ids, nodes, groups = {}, [], []
    budget = 58 * 1024
    for path in order:
        node = dict(path=path, title=titles[path][:150], incoming=incoming[path], outgoing=len(links[path]), links=[])
        if path in locked:
            node["locked"] = True
        # Fewer than 1000 nodes fit. Reserve four bytes per destination including its comma.
        cost = size(node) + 4 * min(32, len(links[path]))
        if cost <= budget:
            budget -= cost
            ids[path] = len(nodes)
            nodes.append(node)
    for path, i in ids.items():
        targets = sorted(ids[q] for q in links[path] if q in ids)
        nodes[i]["links"] = targets[:32]
    budget += 4 * 1024
    # Rebuild membership with the same word boundaries as signals.clusters.
    words = {p: " " + " ".join(re.findall(r"[^\W_]+", titles[p].casefold())) + " " for p in ids if p not in locked}
    for group in clusters:
        hub = group["path"]
        if hub not in ids:
            continue
        members = [p for p, title in words.items() if " " + group["topic"] + " " in title]
        if len(members) < 2 or hub not in members:
            continue
        row = dict(topic=group["topic"], hub=ids[hub], members=[ids[p] for p in members],
                   missing=[ids[p] for p in members if p != hub and p not in links[hub]])
        if size(row) <= budget:
            groups.append(row)
            budget -= size(row)
    return dict(nodes=nodes, groups=groups, total=len(titles), edges=sum(incoming.values()),
                isolated=sum(not incoming[p] and not links[p] for p in titles), partialGroups=len(groups) < len(clusters))


def nearest(titles, item):
    words = set(discovery.topic(item["keyword"] + " " + item["title"]))
    best, match = 0, None
    for p, terms in titles.items():
        shared = len(words & terms)
        if shared < 2:
            continue
        score = shared / len(words | terms)
        if score >= 0.25 and score > best:
            best, match = score, p
    return match


def finding(item, site):
    if not isinstance(item, dict):
        return
    urls = item.get("evidence")
    if not isinstance(urls, list) or not 1 <= len(urls) <= 3:
        return
    hosts = [discovery.evidence_host(url) for url in urls]
    if any(not h or h == site or h.endswith("." + site) for h in hosts):
        return
    title = discovery.clean(item.get("title"), 140)
    keyword = discovery.clean(item.get("keyword"), 100)
    detail = discovery.clean(item.get("detail"), 520)
    if not title or not keyword or not detail:
        return
    row = dict(host=hosts[0], title=title, keyword=keyword, evidence=list(dict.fromkeys(urls)))
    signal = discovery.clean(item.get("signal"), 260)
    angle = discovery.clean(item.get("angle"), 260)
    if signal and angle:
        row.update(signal=signal, angle=angle)
    else:
        row["detail"] = detail
    return row


def competitors(cfg, data, locked, today):
    folder = Path(cfg["state"]) / "history"
    site = discovery.public_host(urlsplit(cfg["origin"]).hostname)
    titles = {p: set(discovery.topic(title)) for p, title in sorted(data["titles"].items())}
    result = dict(days=HISTORY, runs=[], items=[])
    observed = {}
    for ago in reversed(range(HISTORY)):
        day = str(today - timedelta(days=ago))
        try:
            report = document(folder / f"{day}-competitor.json")
        except FileNotFoundError:
            continue
        except (OSError, ValueError, TypeError, RecursionError):
            report = {}
        if report.get("status") != "ok" or not isinstance(report.get("items"), list):
            result["runs"].append(dict(date=day, error=True))
            continue
        count = fresh = 0
        for item in report["items"][:3]:
            row = finding(item, site)
            if not row:
                continue
            url = row["evidence"][0]
            dates = observed.setdefault(url, [])
            if dates and dates[-1] == day:
                continue
            fresh += int(not dates)
            count += 1
            row.update(date=day, first=dates[0] if dates else day)
            if dates:
                row["previous"] = dates[-1]
            dates.append(day)
            result["items"].append(row)
        result["runs"].append(dict(date=day, count=count, fresh=fresh))

    result["runs"].reverse()
    rows, result["items"] = result["items"], []
    budget = 33 * 1024
    for row in reversed(rows):
        if path := nearest(titles, row):
            row["similar"] = dict(path=path, title=data["titles"][path][:150], locked=path in locked)
        budget -= size(row)
        if budget < 0:
            result["partial"] = True
            break
        result["items"].append(row)
    return result


def collect(cfg, data, locked, today):
    return dict(queries=queries(cfg, data, today), competitors=competitors(cfg, data, locked, today),
                map=graph(data, locked))
