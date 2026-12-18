#!/usr/bin/env python3
"""The AI helper's runner: gives WebAdmin's tasks to the AI programs installed on this computer.

WebAdmin itself runs no model. This script, on a computer that has Claude Code or Codex signed
in, asks WebAdmin for a task (a prompt), gives it to a model and returns the answer. A model gets
the prompt on standard input in an empty folder, with no tools, no MCP servers and none of the
user's own settings: it only writes text. What happens with the text WebAdmin decides.

Gemini CLI is not used by default: it has no documented switch to leave out the user's settings
(~/.gemini/settings.json) and the MCP servers named there, or to turn off its own file and web
tools. It runs only with a command line of your own in AI_CMD_GEMINI, and keeping that command
as closed as the two above is then up to you.

    ai-runner.py once            take tasks until there are none (for a timer, once an hour)
    ai-runner.py serve [PORT]    the same, and listen on a port (8788) so that WebAdmin can
                                 check it and wake it: GET /health, POST /wake

Settings, from the environment (or the file named in AI_RUNNER_ENV, lines NAME=value):
    WEBADMIN_URL   the admin's address, with its path: https://example.com/webadmin
    AI_TOKEN       the runner's key, from the admin's settings (AI helper)
    AI_ENGINES     which programs to use and in what order: claude,codex,gemini (by default
                   every one that is installed; gemini only with AI_CMD_GEMINI)
    AI_CMD_CLAUDE, AI_CMD_CODEX   another command line for a program
    AI_CMD_GEMINI  the command line for Gemini CLI; without it Gemini is not used
    AI_TIMEOUT     seconds a model may take for one answer (600)
    AI_RUNNER_HOST listener address for serve mode (127.0.0.1 by default)

Python 3.8+, nothing to install.
"""
import json
import os
import shlex
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# The prompt comes on standard input; the answer is what the program prints. The prompt holds
# what strangers wrote (the searches people make, the article): the program gets no tools, no
# shell and none of the user's own settings or MCP servers, so nothing in it can make the model
# read this computer's files (AI_TOKEN, the programs' keys) into its answer.
COMMANDS = {
    "claude": 'claude -p --tools "" --output-format text',
    "codex": "codex exec --ignore-user-config --ephemeral --skip-git-repo-check --disable apps --disable shell_tool "
    "--sandbox read-only -c 'approval_policy=\"never\"' -c 'web_search=\"disabled\"' -",
}
# Gemini CLI has no default command (see the top of this file): only AI_CMD_GEMINI.
ENGINES = ("claude", "codex", "gemini")
MAX_TASKS = 12
lock = threading.Lock()
last_run = 0.0


def settings():
    path = os.environ.get("AI_RUNNER_ENV")
    if path and os.path.isfile(path):
        for line in open(path, encoding="utf-8"):
            line = line.strip()
            if line and not line.startswith("#") and "=" in line:
                k, v = line.split("=", 1)
                os.environ.setdefault(k.strip(), v.strip().strip('"').strip("'"))


def engines():
    wanted = [e.strip() for e in os.environ.get("AI_ENGINES", "").split(",") if e.strip()] or list(ENGINES)
    found = []
    for e in wanted:
        line = shlex.split(command(e)) if e in ENGINES else []
        if line and shutil.which(line[0]):
            found.append(e)
    return found


def command(engine):
    return os.environ.get("AI_CMD_" + engine.upper()) or COMMANDS.get(engine, "")


def ask(engine, prompt):
    """The model's answer to a prompt, in an empty folder of its own."""
    with tempfile.TemporaryDirectory(prefix="ai-runner-") as folder:
        r = subprocess.run(shlex.split(command(engine)), input=prompt, capture_output=True, text=True, cwd=folder,
                           timeout=int(os.environ.get("AI_TIMEOUT", "600")))
    if r.returncode != 0:
        raise RuntimeError((r.stderr or r.stdout or "").strip()[-300:] or "exit %d" % r.returncode)
    return r.stdout


def call(path, body):
    base = os.environ.get("WEBADMIN_URL", "").rstrip("/")
    req = urllib.request.Request(base + "/api/ai/runner/" + path, data=json.dumps(body).encode(), method="POST",
                                 headers={"Authorization": "Bearer " + os.environ.get("AI_TOKEN", ""), "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=120) as res:
        return json.loads(res.read() or b"null") if res.status == 200 else None


def once():
    """Takes tasks until there are none; one run at a time."""
    global last_run
    if not lock.acquire(blocking=False):
        return "already running"
    try:
        last_run = time.time()
        have = engines()
        if not have:
            return "neither claude nor codex is installed on this computer (gemini runs only with AI_CMD_GEMINI)"
        done = 0
        for _ in range(MAX_TASKS):
            task = call("next", {"engines": have})
            if not task:
                break
            # a check is read by another model than the one that wrote, where there is one
            order = [e for e in have if e != task.get("avoid")] or have
            if task["stage"] == "write":
                order = order[done % len(order):] + order[:done % len(order)]
            answer = {"id": task["id"], "stage": task["stage"], "engine": order[0]}
            try:
                answer["output"] = ask(order[0], task["prompt"])
            except Exception as e:  # the model did not answer: WebAdmin is told why
                answer["error"] = str(e)[:300]
            state = (call("done", answer) or {}).get("state", "?")
            print("task %s (%s) by %s: %s" % (task["id"], task["stage"], order[0], state), flush=True)
            done += 1
        return "tasks done: %d" % done
    except urllib.error.HTTPError as e:
        return "WebAdmin answered %d: %s" % (e.code, e.read().decode("utf-8", "replace")[:200])
    except Exception as e:
        return "failed: %s" % e
    finally:
        lock.release()


class Door(BaseHTTPRequestHandler):
    def reply(self, code, body):
        data = json.dumps(body).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path == "/health":
            self.reply(200, {"ok": True, "engines": engines()})
        else:
            self.reply(404, {"error": "not found"})

    def do_POST(self):
        # a knock only starts what the timer would start anyway, and not more often than once a minute
        if self.path == "/wake":
            if time.time() - last_run > 60:
                threading.Thread(target=lambda: print(once(), flush=True), daemon=True).start()
            self.reply(200, {"ok": True})
        else:
            self.reply(404, {"error": "not found"})

    def log_message(self, *args):
        pass


def main():
    settings()
    mode = sys.argv[1] if len(sys.argv) > 1 else "once"
    if not os.environ.get("WEBADMIN_URL") or not os.environ.get("AI_TOKEN"):
        sys.exit("WEBADMIN_URL and AI_TOKEN are needed (see the top of this file)")
    if mode == "once":
        print(once())
    elif mode == "serve":
        port = int(sys.argv[2]) if len(sys.argv) > 2 else 8788
        host = os.environ.get("AI_RUNNER_HOST", "").strip() or "127.0.0.1"
        print("listening on %d; models here: %s" % (port, ", ".join(engines()) or "none"), flush=True)
        threading.Thread(target=lambda: print(once(), flush=True), daemon=True).start()
        ThreadingHTTPServer((host, port), Door).serve_forever()
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
