"""Opt in to an unscripted local Qwen task with checks outside the workspace.

Requires a running local driver, Docker and an existing python:3.12-slim image.
Neither the model's response nor its generated code is executed on the host.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from urllib.request import Request, urlopen

from agent_acceptance_benchmark import CASES

SUITE = """import unittest
from checkout import quote
class Prices(unittest.TestCase):
    def test_small(self): self.assertEqual(quote(101,2),202)
    def test_boundary(self): self.assertEqual(quote(101,3),272)
"""


def exercise(project, engine, case):
    base, token = engine.stdout.readline().strip().split("#")

    def request(op, **args):
        return urlopen(Request(base + "api/" + op, json.dumps(args).encode(),
                               {"X-EARAI": token, "Content-Type": "application/json"}), timeout=360)

    with request("status") as response:
        assert json.load(response)["online"], "Start the local Qwen driver first"
    with request("init") as response:
        settings = json.load(response)["settings"]
    assert settings["endpoint"] == "http://127.0.0.1:8080/v1" and settings["model"] == "qwen4-35b"
    with request("settings", settings={**settings, "reasoning": 0, "max_tokens": 768}):
        pass
    prompt = case["prompt"] + " Check using python -m unittest discover. Do not change any tests. Be concise."
    start = time.monotonic()
    with request("send", autonomous=True, root=str(project), prompt=prompt) as events:
        for raw in events:
            if not raw.strip():
                continue
            event = json.loads(raw)
            if time.monotonic() - start > 900:
                raise TimeoutError("Live implementation took more than 15 minutes")
            if event["event"] == "timing":
                print(event["elapsed_ms"], event["phase"], flush=True)
            if event["event"] == "review":
                with request("review", id=event["step"]["id"], approve=False):
                    pass
            if event["event"] == "end":
                return event["chat"]["turns"][-1]["outcome"]
    raise RuntimeError("No terminal event")


def main():
    if not __debug__:
        raise RuntimeError("Run this test without Python optimization")
    case = next(c for c in CASES if c["id"] == "cross-module-01")
    with tempfile.TemporaryDirectory() as tmp:
        project = Path(tmp).resolve() / "demo"
        project.mkdir()
        for path, text in case["files"].items():
            (project / path).write_text(text)
        (project / "test_prices.py").write_text(SUITE)
        engine = subprocess.Popen([os.getenv("EARAI_EXE", "target/release/earai"), "--web", project],
                                  env={**os.environ, "EARAI_HOME": str(Path(tmp) / "profile")},
                                  stdout=subprocess.PIPE, text=True)
        try:
            outcome = exercise(project, engine, case)
        finally:
            engine.terminate()
            engine.wait(timeout=10)
        assert outcome == "completed", outcome
        assert (project / "test_prices.py").read_text() == SUITE
        assert (project / "checkout.py").read_text() == case["files"]["checkout.py"]
        changed = {k for k, v in case["files"].items() if (project / k).read_text() != v}
        assert changed == {"pricing.py", "shop.py"}, changed
        subprocess.run(["docker", "run", "--rm", "--pull=never", "--network=none", "--read-only",
                        "--memory=128m", "--cpus=1", "--pids-limit=20", "--cap-drop=ALL",
                        "--security-opt=no-new-privileges", "-v", f"{project}:/project:ro",
                        "-w", "/project", "python:3.12-slim", "python", "-B", "-c", case["oracle"]],
                       timeout=20, check=True)
        print("LIVE CROSS-MODULE PASS")


if __name__ == "__main__":
    main()
