"""Cold auto-resume of a disposable legacy snapshot without a steering lineage."""
from copy import deepcopy
import json
import os
from pathlib import Path
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from uuid import uuid4

from steer_recovery import Provider, begin, calls, eventually, run, setup


with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Provider) as provider:
    threading.Thread(target=provider.serve_forever, daemon=True).start()
    base = Path(tmp).resolve()
    root, home = base / "workspace", base / "profile"
    root.mkdir()
    home.mkdir()
    (home / "preferences.json").write_text(json.dumps({"settings": {
        "language": "en", "mode": "agent", "model": "fixture", "memory": False,
        "auto_resume": True, "background_work": False,
        "endpoint": f"http://127.0.0.1:{provider.server_port}/v1",
    }}))
    os.environ.pop("EARAI_API_KEY", None)
    binary = os.getenv("EARAI_EXE", "target/release/earai")
    proc = run(binary, root, home)
    release = []
    try:
        api = setup(proc)
        with api("send", stream=True, background=True, prompt="Inspect a benign fixture.") as stream:
            chat_id, turn_id = begin(stream)
            _, initial = calls.get(timeout=8)
            release.append(initial)
            proc.kill()
            proc.wait(timeout=8)
            initial.set()

        snapshot = next((home / "chats").rglob(f"{chat_id}.json"))
        chat = json.loads(snapshot.read_text())
        prior = chat["turns"][-1]
        assert prior["steer_lineage"] == turn_id and not prior.get("outcome")
        prior.pop("steer_lineage")
        confirmed = "legacy-confirmed-delivery"
        never_delivered = "legacy-explicitly-skipped"
        no_state = "legacy-no-confirmation-state"
        prior["steps"] = [
            {"kind": "instruction", "id": str(uuid4()), "state": "ok", "result": confirmed, "title": ""},
            {"kind": "instruction", "id": str(uuid4()), "state": "skipped", "result": never_delivered, "title": ""},
            {"kind": "instruction", "id": str(uuid4()), "result": no_state, "title": ""},
        ]
        blocked_id = chat_id
        blocked = deepcopy(chat)
        snapshot.write_text(json.dumps(blocked))

        clean = deepcopy(chat)
        clean_id = str(uuid4())
        clean["id"] = clean_id
        clean_turn = clean["turns"][-1]
        clean_turn["turn_id"] = str(uuid4())
        clean_turn["steps"] = [clean_turn["steps"][0]]
        snapshot.with_name(clean_id + ".json").write_text(json.dumps(clean))

        proc = run(binary, root, home)
        api = setup(proc)
        context, resumed = calls.get(timeout=8)
        release.append(resumed)
        saved = api("chat", id=clean_id)["turns"]
        assert saved[-1]["turn_id"] != clean_turn["turn_id"] and saved[-1]["resume_count"] == 1
        assert confirmed in saved[-1]["prompt"] and confirmed in context
        assert never_delivered not in context and no_state not in context
        assert api("chat", id=blocked_id)["turns"] == blocked["turns"]
        assert [record["id"] for record in api("runs")] == [clean_id]
        resumed.set()
        eventually(lambda: api("chat", id=clean_id)["turns"][-1].get("outcome") == "completed")
        time.sleep(0.3)
        assert calls.empty()
        assert api("chat", id=blocked_id)["turns"] == blocked["turns"]
    finally:
        for gate in release:
            gate.set()
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=8)
print("legacy auto-resume leaves ambiguous saved constraints untouched for manual review")
