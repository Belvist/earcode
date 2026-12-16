"""Accepted detached follow-ups survive two hard restarts without duplicate context."""
import json
import os
from pathlib import Path
from queue import Queue
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.request import Request, urlopen
from uuid import uuid4

calls = Queue()


class Provider(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        gate = threading.Event()
        calls.put((json.dumps(body["messages"], ensure_ascii=False), gate))
        gate.wait(25)
        try:
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"Fixture complete."}}]}\n\ndata: [DONE]\n\n')
        except (BrokenPipeError, ConnectionResetError):
            pass


def eventually(check):
    deadline = time.monotonic() + 8
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.05)
    raise AssertionError("timed out waiting for the fixture")


def run(binary, root, home):
    return subprocess.Popen(
        [binary, "--web", str(root)],
        env={**os.environ, "EARAI_HOME": str(home)},
        stdout=subprocess.PIPE, text=True,
    )


def setup(proc):
    base, token = proc.stdout.readline().strip().split("#")

    def api(op, stream=False, **data):
        request = Request(base + "api/" + op, json.dumps(data).encode(), {
            "X-EARAI": token, "Content-Type": "application/json",
        })
        response = urlopen(request, timeout=8)
        if stream:
            return response
        with response:
            return json.load(response)

    return api


def begin(stream):
    for line in stream:
        if line.strip():
            event = json.loads(line)
            if event["event"] == "begin":
                return event["id"], event["turn_id"]
    raise AssertionError("missing begin")


def rejected(api, **kwargs):
    try:
        api("steer", **kwargs)
    except HTTPError as error:
        assert error.code == 400 and "error" in json.load(error)
    else:
        raise AssertionError("steer unexpectedly acknowledged")


def folder_fixture():
    binary = os.environ.get("EARAI_EXE", "target/debug/earai")
    with tempfile.TemporaryDirectory(dir=Path("target")) as tmp, ThreadingHTTPServer(
        ("127.0.0.1", 0), Provider
    ) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        root, home = Path(tmp).resolve() / "workspace", Path(tmp).resolve() / "profile"
        root.mkdir()
        home.mkdir()
        (root / "file.txt").write_text("fixture\n")
        cfg = dict(endpoint=f"http://127.0.0.1:{server.server_port}/v1",
                   model="fixture", language="en", memory=False,
                   auto_resume=True, background_work=False)
        (home / "preferences.json").write_text(json.dumps({"settings": cfg}))
        proc = run(binary, root, home)
        gates = []
        try:
            api = setup(proc)
            stream = api("send", stream=True, background=True, prompt="Explain durable fixture.")
            chat_id, turn_id = begin(stream)
            initial, gate = calls.get(timeout=8)
            gates.append(gate)
            assert "durable-marker" not in initial
            chat_path = next((home / "chats").rglob(f"{chat_id}.json"))
            journal = chat_path.with_name(f"steer-{chat_id}-{turn_id}.json")
            blocked = journal.with_suffix(".json.tmp")
            blocked.mkdir()
            first = dict(id=chat_id, turn_id=turn_id, message_id=str(uuid4()),
                         text="durable-marker-one")
            rejected(api, **first)
            assert not journal.exists()
            blocked.rmdir()
            assert api("steer", **first) == {"accepted": True}
            assert api("steer", **first) == {"accepted": True}
            rejected(api, **{**first, "text": "different payload"})
            second = {**first, "message_id": str(uuid4()), "text": "durable-marker-two"}
            assert api("steer", **second) == {"accepted": True}
            if os.name == "posix":
                assert journal.stat().st_mode & 0o077 == 0, "sidecar exposed private text"
            assert [row["message_id"] for row in json.loads(journal.read_text())] == [
                first["message_id"], second["message_id"]]
            assert not api("chat", id=chat_id)["turns"][-1]["steps"], "inference must hold before absorb"
            for index in range(2):
                proc.kill()
                proc.wait(timeout=8)
                gate.set()
                if index == 0:
                    stream.close()
                proc = run(binary, root, home)
                api = setup(proc)
                context, gate = calls.get(timeout=8)
                gates.append(gate)
                assert context.count("durable-marker-one") == 1, context
                assert context.count("durable-marker-two") == 1, context
                assert context.index("durable-marker-one") < context.index("durable-marker-two")
                turn = api("chat", id=chat_id)["turns"][-1]
                assert turn["resume_count"] == index + 1
                assert [step["message_id"] for step in turn["steps"]] == [
                    first["message_id"], second["message_id"]]
                rejected(api, **first)  # A receipt for the predecessor cannot target the replacement.
            gate.set()
            eventually(lambda: api("chat", id=chat_id)["turns"][-1].get("outcome") == "completed")
            eventually(lambda: not journal.exists() and not api("runs"))

            # Simulate the narrow interruption between a durable terminal
            # chat save and unlinking its leftover journal.
            leftovers = [{"result": "obsolete journal"}]
            journal.write_text(json.dumps(leftovers))
            assert api("delete", id=chat_id)
            assert not journal.exists() and not chat_path.exists()

            assert api("private", enable=True)["active"]
            with api("send", stream=True, private=True, prompt="Explain private fixture.") as private:
                private_chat, private_turn = begin(private)
                _, private_gate = calls.get(timeout=8)
                gates.append(private_gate)
                assert api("steer", private=True, id=private_chat, turn_id=private_turn,
                           message_id=str(uuid4()), text="private-message-memory-only") == {"accepted": True}
                assert not list((home / "chats").rglob("steer-*.json"))
                assert not list((home / "chats").rglob(f"{private_chat}.json"))
            print("Durable steering PASS: save failure, duplicate and stale IDs, two crashes, ordered replay, private isolation, and deletion")
        finally:
            for gate in gates:
                gate.set()
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=8)


if __name__ == "__main__":
    folder_fixture()
