"""Cron helper for the operator. Refresh just the pilot cohort when a checkpoint falls due."""

import argparse
import subprocess
from datetime import date, timedelta
from pathlib import Path

from planner import DAYS, read, run


def due(cfg, today):
    folder = Path(cfg["state"])
    start = read(folder / "start.json")
    if not start:
        return []
    dates = [
        date.fromisoformat(start["date"]) + timedelta(days=n) for n in DAYS if not (folder / f"day-{n}.json").exists()
    ]
    if not dates or today < min(dates):
        return []
    pairs = read(folder / "baseline.json")["pairs"]
    return sorted({url for pair in pairs for url in pair.values()})


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("config", type=Path)
    p.add_argument("container")
    args = p.parse_args()
    cfg = read(args.config)
    paths = due(cfg, date.today())
    if paths:
        result = subprocess.run(
            [
                "docker",
                "exec",
                args.container,
                "/app/webadmin",
                "refresh-inventory",
                f"{cfg['server']}/{cfg['site']}",
                *paths,
            ],
            timeout=300,
            check=False,
        )
        run(cfg)
        raise SystemExit(result.returncode)
