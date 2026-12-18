"""Public web research for new articles. The operator reviews all evidence before use."""

import re
import time
import unicodedata
from urllib.parse import unquote, urlsplit

from reviewers import EFFORT, MODEL, STRING, invoke, obj

ROLES = {
    "keyword": (
        "Keyword Hunter",
        "Ищи конкретные нерешённые вопросы читателей в публичных обсуждениях, справках и недавних "
        "изменениях продуктов. Предложи узкий естественный поисковый запрос для каждой задачи. "
        "В signal укажи, где и какой вопрос задан или что изменилось и когда. Отличай единичный сигнал "
        "от тренда. При наличии только документации назови спрос гипотезой.",
    ),
    "competitor": (
        "Competitor Scout",
        "Найди публичные статьи конкурентов, решающие задачи нашей аудитории. Если указан список competitors, "
        "используй конкурентов из него. В evidence первой дай ссылку на прочитанную статью конкурента. "
        "В signal назови конкурента, что именно он показывает и какой вопрос оставляет открытым. "
        "В angle предложи собственный способ закрыть этот пробел. Не копируй чужой текст или структуру.",
    ),
}
INSTRUCTIONS = (
    "Проведи веб-поиск. Предложи от 0 до 3 сильных тем НОВЫХ статей на разные задачи читателя. "
    "Учитывай профиль проекта, его факты, аудиторию, цель, стиль и запреты. Не обещай неподтверждённых функций. "
    "Для поиска выбери направление из focus или смежную задачу по профилю. Не повторяй интент уже покрытых "
    "заголовков covered. Не делай выводов о полном содержании статей по заголовкам. "
    "title — готовый заголовок желательно до 60 символов, keyword — короткий основной запрос, оба на языке language. "
    "Остальные поля пиши по-русски. В angle объясни задачу читателя, конкретные шаги будущей статьи, "
    "чем она отличается от ближайшей темы сайта и как помогает достичь цели. "
    "signal и angle до 240 символов каждый, summary до 320. URL только в evidence. "
    "Не приводи метрики спроса, трафика или позиций и не заявляй о росте без оснований. "
    "Для каждой идеи нужны 1–3 прямых HTTPS-ссылки на конкретные внешние страницы, которые ты открыл "
    "и которые подтверждают signal. Никаких главных страниц, параметров, трекеров, фрагментов, "
    "поисковой выдачи или придуманных ссылок. Если поиск недоступен либо нет подтверждения, "
    "верни пустой список и объясни причину. "
)
IDEA = obj({
    "title": STRING,
    "keyword": STRING,
    "signal": STRING,
    "angle": STRING,
    "evidence": {"type": "array", "items": STRING},
})
SCHEMA = obj({"summary": STRING, "items": {"type": "array", "items": IDEA}})

# Only ordinary public DNS names. No network lookups, IP literals, credentials or ports.
HOST = re.compile(r"(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,63}")
PRIVATE = (
    "local", "localhost", "internal", "lan", "home", "arpa", "onion", "localdomain", "test", "invalid",
    "nip.io", "sslip.io", "localtest.me", "lvh.me", "xip.io", "local.gd",
)
SENSITIVE = re.compile(
    r"(?i)@|://|(?:^|\s)/(?:root|etc|var|home|tmp|srv|opt)/|\b(?:token|secret|password|api[_-]?key)\s*[:=]"
    r"|\bbearer\s+\S+|\b(?:\d{1,3}\.){3}\d{1,3}\b|\b\S+\.(?:internal|localhost|local|lan)\b"
    r"|\b[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}\b|\b[a-z\d_-]{40,}\b"
)
# Neither role has measured search or traffic data. Drop common numeric claims in model output.
METRIC = re.compile(
    r"(?i)\d\s*(?:(?:тыс\.?|млн|k|m)\s*)?(?:показ|клик|запрос|поиск|визит|impression|click|search|visit)"
    r"|\b(?:частотност\w*|спрос\w*|трафик\w*|ctr|traffic|search volume)\D{0,20}\d"
)


def public_host(host):
    host = host.lower() if isinstance(host, str) else ""
    if len(host) <= 253 and HOST.fullmatch(host) and not any(host == h or host.endswith("." + h) for h in PRIVATE):
        return host.removeprefix("www.")
    return ""


def evidence_host(url):
    if not isinstance(url, str) or len(url) > 1024 or not url.startswith("https://"):
        return ""
    decoded = unquote(url)
    if re.search(r'[?#\\@\s<>"]', decoded) or any(unicodedata.category(c).startswith("C") for c in decoded):
        return ""
    try:
        parts = urlsplit(url)
    except ValueError:
        return ""
    path = unquote(parts.path)
    if not path.strip("/") or any(segment in (".", "..") for segment in path.split("/")):
        return ""
    return public_host(parts.netloc)


def public_profile(source):
    """The profile's fields a model may see, without values that look like addresses, keys or paths."""
    profile = {}
    for key in ("facts", "audience", "goal", "avoid", "voice"):
        value = source.get(key)
        if isinstance(value, str) and not SENSITIVE.search(value):
            profile[key] = value[:600]
        elif isinstance(value, list):
            profile[key] = [s[:400] for s in value[:40] if isinstance(s, str) and not SENSITIVE.search(s)]
    return profile


def public_questions(questions):
    """Whether the answer checks' questions may go to a model with web search as they are."""
    return (isinstance(questions, list) and 1 <= len(questions) <= 10
            and all(isinstance(q, str) and 1 <= len(q) <= 240 and not SENSITIVE.search(q) for q in questions))


def public_context(cfg, role, data, locked, today):
    """Allowlist the context. No CMS IDs, paths, samples, traffic, GSC queries or strategy."""
    host = public_host(urlsplit(cfg["origin"]).netloc)
    if not host or not re.fullmatch(r"[a-zA-Z]{2,3}(?:[-_][a-zA-Z0-9]{2,8})*", cfg["language"]):
        raise ValueError("Invalid public origin or language")
    profile = public_profile(cfg.get("profile", {}))
    titles = [(p, v[:180]) for p, v in sorted(data["titles"].items()) if v and not SENSITIVE.search(v)]
    focus = [v for p, v in titles if p not in locked]
    if focus:
        offset = (today.toordinal() if role == "keyword" else today.toordinal() // 7) % len(focus)
        focus = (focus[offset:] + focus[:offset])[:4]
    context = {
        "site": host,
        "profile": profile,
        "language": cfg["language"],
        "date": str(today),
        "focus": focus,
        "covered": [v for _, v in titles[:400]],
    }
    if role == "competitor":
        competitors = [public_host(h) for h in cfg.get("competitors", [])]
        if any(not h or h == host or h.endswith("." + host) for h in competitors):
            raise ValueError("Invalid public competitor hostname")
        context["competitors"] = competitors
    return context


STOP = set("how to a an the for of in on guide tutorial как в на для и инструкция".split())


def topic(text):
    words = re.findall(r"[^\W_]+", unicodedata.normalize("NFKC", text).casefold().replace("ё", "е"))
    return tuple(word for word in words if word not in STOP)


# Words that add no intent of their own: "compress pdf online" asks what "compress pdf" asks.
GENERIC = set(
    "online free file files size fast quick quickly best easy easily tool tools app convert converter "
    "онлайн бесплатно бесплатный файл файлы размер быстро лучший легко программа сервис конвертер "
    "конвертировать".split()
)
DIRECTION = re.compile(r"([^\W_]+)\s+(?:to|into|в|во|→|->)\s+([^\W_]+)")


def direction(text):
    """`PDF to Word converter` → ("pdf", "word"): the two sides of a conversion, in order."""
    text = re.sub(r"[-_]+", " ", unicodedata.normalize("NFKC", text).casefold().replace("ё", "е"))
    match = DIRECTION.search(text)
    return (match.group(1), match.group(2)) if match else None


def _stem(word):
    return word if len(word) <= 4 else word[: max(4, len(word) - len(word) // 3)]


def _same(a, b):
    """One word in two forms: "photo" and "photos", "convert" and "converter" (numbers and short
    words only as they are: "10" is not "1")."""
    if a == b:
        return True
    if min(len(a), len(b)) < 4 or not (a.isalpha() and b.isalpha()):
        return False
    return a.startswith(_stem(b)) or b.startswith(_stem(a))


def similar(a, b, da=None, db=None):
    """Whether two topics ask the same thing: equal; the shorter one inside the longer, in its
    order, with only generic words added; or, from three words, nearly all words shared in any
    form. `da`, `db`: their directions (`direction()`), which must agree when both have one."""
    if da and db and not (_same(da[0], db[0]) and _same(da[1], db[1])):
        return False
    if a == b:
        return True
    short, long = sorted((a, b), key=len)
    matched, rest, last, ordered = 0, list(enumerate(long)), -1, True
    for word in short:
        hit = next((k for k, (_, other) in enumerate(rest) if _same(word, other)), None)
        if hit is None:
            continue
        index, _ = rest.pop(hit)
        ordered = ordered and index > last
        last, matched = index, matched + 1
    if len(short) >= 2 and matched == len(short) and ordered and all(word in GENERIC for _, word in rest):
        return True
    # Short directional intents such as PNG to JPG and JPG to PNG must remain distinct.
    if len(short) < 3:
        return False
    return matched >= 3 and matched / (len(a) + len(b) - matched) >= 0.8


def clean(value, limit):
    if not isinstance(value, str) or SENSITIVE.search(value) or METRIC.search(value):
        return ""
    return " ".join(value.split())[:limit]


def filter_ideas(items, data, locked):
    """Recheck cached proposals against today's inventory and higher-priority proposals."""
    key = lambda text: (topic(text), direction(text))
    seen = {key(t) for t in data["titles"].values() if t}
    for path in set(data.get("pages", {})) | set(data["titles"]) | set(locked):
        seen.add(key(unquote(path.rstrip("/").rsplit("/", 1)[-1])))
    result = []
    for item in items:
        if not isinstance(item, dict):
            continue
        title = clean(item.get("title"), 140)
        keyword = clean(item.get("keyword"), 100)
        detail = clean(item.get("detail"), 520)
        urls = item.get("evidence")
        if not (title and keyword and detail and isinstance(urls, list) and 1 <= len(urls) <= 3):
            continue
        if not all(evidence_host(url) for url in urls):
            continue
        keys = (key(title), key(keyword))
        if not all(k[0] for k in keys):
            continue
        if not any(similar(new, old, new_dir, old_dir) for new, new_dir in keys for old, old_dir in seen):
            result.append(dict(item, title=title, keyword=keyword, detail=detail, evidence=list(dict.fromkeys(urls))))
        # A published keyword also blocks a repeat of that proposal's alternate headline.
        seen.update(keys)
    return result


def discover(cfg, role, data, locked, today):
    name, task = ROLES[role]
    context = public_context(cfg, role, data, locked, today)
    raw = invoke(role, context, schema=SCHEMA, instructions=INSTRUCTIONS + task, web_search=True)
    site = context["site"]
    competitors = context.get("competitors", [])
    proposals = []
    for item in raw["items"][:3]:
        if not isinstance(item, dict):
            continue
        signal = clean(item.get("signal"), 260)
        angle = clean(item.get("angle"), 260)
        urls = item.get("evidence")
        if not (signal and angle and isinstance(urls, list) and 1 <= len(urls) <= 3):
            continue
        hosts = [evidence_host(url) for url in urls]
        if any(not host or host == site or host.endswith("." + site) for host in hosts):
            continue
        if competitors and not any(hosts[0] == h or hosts[0].endswith("." + h) for h in competitors):
            continue
        proposals.append({
            "title": item.get("title"),
            "keyword": item.get("keyword"),
            "detail": signal + " " + angle,
            **({"signal": signal, "angle": angle} if role == "competitor" else {}),
            "evidence": urls,
        })
    items = filter_ideas(proposals, data, locked)
    summary = clean(raw["summary"], 360)
    if raw["items"] and not items:
        summary = "Предложения совпали с известными темами или не прошли проверку формата и ссылок."
    return dict(name=name, model=MODEL, effort=EFFORT, status="ok", at=int(time.time()), summary=summary, items=items)
