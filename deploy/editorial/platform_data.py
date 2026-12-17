"""Public answer checks and change detection for WebAdmin project settings."""

import hashlib
import json
import os
import stat
import subprocess
import time
from datetime import date
from pathlib import Path

import discovery
import reviewers


def inputs_hash(cfg):
    """The host never follows links or waits on special files in the WebAdmin volume."""
    directory = Path(cfg["admin"]) / "editorial"
    if directory.is_symlink():
        raise ValueError("Invalid editorial directory")
    digest = hashlib.sha256()
    for extension, limit in (("state", 1024*1024), ("keywords", 128*1024)):
        path = directory / f"{cfg['server']}-{cfg['site']}.{extension}.json"
        digest.update(extension.encode())
        try:
            fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
        except FileNotFoundError:
            continue
        with os.fdopen(fd, 'rb') as f:
            info = os.fstat(fd)
            if not stat.S_ISREG(info.st_mode) or info.st_size>limit:
                raise ValueError("Invalid input file")
            digest.update(f.read(limit+1))
    return digest.hexdigest()


def probe(questions, today):
    # Never include the customer's domain, competition list, search metrics or a preferred answer.
    offset = (today.toordinal()//7 * 3) % len(questions)
    selected = (questions[offset:] + questions[:offset])[:3]
    schema = reviewers.obj({"answers": {"type": "array", "items": reviewers.obj({
        "number":{"type":"integer"}, "answer":reviewers.STRING,
    })}})
    result = reviewers.invoke("mentions", {"questions":selected}, schema=schema, web_search=True,
        instructions=(
            "Независимо ответь на каждый вопрос из questions как обычному пользователю. "
            "Проверь открытые веб-страницы. Отвечай на языке вопроса. Если уместно, укажи подходящие "
            "сервисы, до трёх конкретных доменов и ссылки на проверенные источники прямо в тексте. "
            "Не придумывай ссылки, упоминания, тесты или сравнения. Поле number — номер вопроса начиная с 1. "
            "До 650 символов на ответ. Если веб-поиск недоступен, верни пустой массив."
        ))
    rows={}
    for entry in result["answers"]:
        n,answer=entry["number"],entry["answer"]
        if type(n) is int and 1<=n<=len(selected) and isinstance(answer,str) and answer.strip():
            rows[n]={"question":selected[n-1],"answer":answer.strip()[:1200],"date":str(today),"provider":reviewers.MODEL}
    if set(rows)!=set(range(1,len(selected)+1)):
        raise ValueError("Incomplete response")
    return [rows[n] for n in sorted(rows)]


def mentions(cfg, role, today, plan):
    from planner import read, save
    folder = Path(cfg["state"])
    path = folder / "mentions.json"
    result = read(path, {"at":0, "status":"pending","answers":[]})
    settings=cfg["automation"]
    questions = settings.get("questions",[])
    failed=False
    if (role=="mentions" and questions and settings["enabled"] and not cfg["profile"].get("paused")
            and (result["status"]!="ok" or date.fromtimestamp(result["at"])!=today)):
        try:
            if len(questions)>10 or not all(isinstance(q,str) and 1<=len(q)<=240 and not discovery.SENSITIVE.search(q) for q in questions):
                raise ValueError("Invalid public questions")
            rows=probe(questions,today)
            result={"at":int(time.time()),"status":"ok","answers":rows}
        except (ValueError,TypeError,KeyError,OSError,RuntimeError,subprocess.SubprocessError) as exc:
            print("mentions failed",type(exc).__name__,flush=True)
            failed=True
            result={"at":int(time.time()),"status":"error","answers":[]}
        save(folder/"history"/f"{today}-mentions.json",result)
        save(path,result)
    history=sorted((folder/"history").glob("????-??-??-mentions.json"),reverse=True)
    answers=[]
    for f in history[:20]:
        record=read(f)
        if record.get("status")=="ok":
            answers.extend(record["answers"])
    plan["mentions"]={"at":result["at"],"status":result["status"],"answers":answers[:30]}
    return failed
