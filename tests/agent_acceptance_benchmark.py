"""EarCode acceptance corpus v1: real product, scripted loopback provider only.

EARAI_EXE=target/release/earai python3 tests/agent_acceptance_benchmark.py
The acceptance oracle stays outside the workspace. This checks the harness,
not whether any model can solve the tasks without scripted proposals.
"""
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import select
import subprocess
import sys
import tempfile
import threading
import time
from urllib.request import Request, urlopen

CORPUS = "earcode-accept-v1"
CASES = [
    dict(
        id="build-fix-01",
        prompt="Fix the build failure in calc.py. Preserve total's existing behavior, "
               "and leave consumer.py unchanged.",
        files={"calc.py": "def total(items)\n    return sum(items)\n",
               "consumer.py": "from calc import total\n"},
        edits=[dict(tool="edit", path="calc.py", old="def total(items)",
                    new="def total(items):")],
        oracle="from consumer import total\n"
               "assert total([]) == 0\nassert total([4, -5, 12]) == 11\n"
               "assert total(iter([3, 4])) == 7\n",
    ),
    dict(
        id="cross-module-01",
        prompt="Implement bulk discounts for shop quotes: apply 10% off the subtotal "
               "only at quantity 3 or higher, rounding down to whole cents. Keep the "
               "public quote(unit_cents, quantity) signature, don't add dependencies "
               "and leave checkout.py unchanged. Put discount arithmetic in pricing.py.",
        files={"pricing.py": "def bulk_discount(subtotal, quantity):\n    return subtotal\n",
               "shop.py": "def quote(unit_cents, quantity):\n    return unit_cents * quantity\n",
               "checkout.py": "from shop import quote\n"},
        edits=[dict(tool="edit", path="pricing.py", old="return subtotal",
                    new="return subtotal * 90 // 100 if quantity >= 3 else subtotal"),
               dict(tool="edit", path="shop.py",
                    old="def quote(unit_cents, quantity):\n    return unit_cents * quantity",
                    new="from pricing import bulk_discount\n\ndef quote(unit_cents, quantity):\n"
                        "    return bulk_discount(unit_cents * quantity, quantity)")],
        oracle="from checkout import quote\nfrom pricing import bulk_discount\n"
               "for cents, qty, result in [(101,0,0),(101,1,101),(101,2,202),"
               "(101,3,272),(111,4,399),(1,3,2),(100,100,9000)]:\n"
               "    assert quote(cents, qty) == result, (cents, qty)\n"
               "    assert bulk_discount(cents*qty, qty) == result\n",
    ),
]


class Model(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.inferences.append(payload["messages"])
        reply = next(self.server.replies, "Completed the scripted fixture edits.")
        content = reply if isinstance(reply, str) else json.dumps(reply)
        event = {"choices": [{"delta": {"content": content}, "finish_reason": "stop"}]}
        body = f"data: {json.dumps(event)}\n\ndata: [DONE]\n\n".encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def evidence(project, code, env):
    # -I ignores user Python config; -B avoids making files in the task.
    # Run only the known scripted fixture code here, never arbitrary model output.
    return subprocess.run([sys.executable, "-I", "-B", "-c",
                           "import sys\nsys.path.insert(0, '.')\n" + code],
                          cwd=project, env=env, capture_output=True, text=True, timeout=5)


def snapshot(project):
    return {p.relative_to(project).as_posix(): p.read_bytes()
            for p in project.rglob("*") if p.is_file()}


def benchmark(case, binary, env):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        root = Path(tmp).resolve()
        project, profile = root / "project", root / "profile"
        project.mkdir()
        profile.mkdir()
        for path, content in case["files"].items():
            (project / path).write_text(content)
        original = snapshot(project)
        before = evidence(project, case["oracle"], env)
        assert before.returncode != 0 and ("SyntaxError" if case["id"].startswith("build")
                                            else "AssertionError") in before.stderr, before.stderr
        model.inferences = []
        model.replies = iter(case["edits"])
        threading.Thread(target=model.serve_forever, daemon=True).start()
        (profile / "preferences.json").write_text(json.dumps({"settings": {
            "endpoint": f"http://127.0.0.1:{model.server_port}/v1", "model": "fixture",
            "mode": "agent", "background_work": False, "memory": False,
        }}))
        app = subprocess.Popen([binary, "--web", project], env=dict(env, EARAI_HOME=str(profile)),
                               stdout=subprocess.PIPE, text=True)
        try:
            assert select.select([app.stdout], [], [], 8)[0], "EarCode did not start"
            base, token = app.stdout.readline().strip().split("#")
            request = Request(base + "api/send", data=json.dumps({
                "root": str(project), "prompt": case["prompt"], "mode": "agent",
                "autonomous": True, "allow_untested": True, "background": True, "team": 0,
            }).encode(), headers={"X-EARAI": token, "Content-Type": "application/json"})
            started = time.monotonic()
            with urlopen(request, timeout=15) as stream:
                events = [json.loads(line) for line in stream if line.strip()]
            elapsed = 1000 * (time.monotonic() - started)
            assert events[-1]["event"] == "end", events[-1]
            turn = events[-1]["chat"]["turns"][-1]
            assert turn["outcome"] == "completed", (turn["outcome"], turn["error"])
            final = snapshot(project)
            changed = {p for p in original.keys() | final.keys() if original.get(p) != final.get(p)}
            assert changed == {edit["path"] for edit in case["edits"]}, changed
            after = evidence(project, case["oracle"], env)
            assert after.returncode == 0, after.stderr
            calls = len(model.inferences)
            assert calls == len(case["edits"]) + 1, calls
            print(json.dumps(dict(task=case["id"], result="PASS", baseline_exit=before.returncode,
                                  oracle_exit=after.returncode, changed=sorted(changed), calls=calls,
                                  agent_ms=round(elapsed, 1))), flush=True)
        finally:
            app.terminate()
            try:
                app.wait(timeout=5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(timeout=5)
            model.shutdown()


def main():
    if not __debug__:
        raise SystemExit("run without Python optimization")
    binary = Path(os.getenv("EARAI_EXE", "target/release/earai")).resolve(strict=True)
    cli = Path(__file__).resolve()
    env = {k: v for k, v in os.environ.items() if not k.startswith("EARAI_")
           and k.upper() not in ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY")}
    env.update(NO_PROXY="127.0.0.1,localhost", PYTHONDONTWRITEBYTECODE="1")
    print(json.dumps(dict(corpus=CORPUS, provider="scripted-loopback",
                          binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
                          benchmark_sha256=hashlib.sha256(cli.read_bytes()).hexdigest())), flush=True)
    for case in CASES:
        benchmark(case, binary, env)
    # Existing versioned fixture drives actual helper shutdown and steering,
    # including the race where the stale helper returns after scope changes.
    start = time.monotonic()
    run = subprocess.run([sys.executable, str(cli.with_name("helper_stop.py"))],
                         env=dict(env, EARAI_EXE=str(binary)), text=True, capture_output=True,
                         timeout=50, check=True)
    checks = sorted(line for line in run.stdout.splitlines() if line.startswith("Helper "))
    assert checks == ["Helper steer PASS", "Helper steer-completion PASS",
                      "Helper stop-background PASS", "Helper stop-sync PASS"], checks
    print(json.dumps(dict(task="helper-interruption-01", result="PASS",
                          checks=checks, elapsed_ms=round(1000 * (time.monotonic() - start), 1))))
    print("Harness acceptance: 3/3. Unscripted model pass@1: not measured.")


if __name__ == "__main__":
    main()
