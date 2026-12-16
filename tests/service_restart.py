"""Real CLI worker restart on Unix, including profiles longer than sun_path."""
import hashlib
import json
import os
from pathlib import Path
import stat
import socket
import subprocess
import tempfile
import time
from urllib.request import Request, urlopen


def wait_for(check):
    cutoff = time.monotonic() + 6
    while time.monotonic() < cutoff:
        if check():
            return
        time.sleep(0.04)
    raise AssertionError("engine rendezvous did not reach expected state")


def run_test():
    binary = Path(os.environ.get("EARAI_EXE", "target/debug/earai")).resolve(strict=True)
    uid = os.geteuid()
    rendezvous_dir = Path(f"/tmp/earai-sockets-{uid}")
    already_exists = rendezvous_dir.exists()
    with tempfile.TemporaryDirectory(prefix="earai-restart-") as tmp:
        folder = Path(tmp).resolve()
        root_a, root_b = folder / "project-a", folder / "project-b"
        root_a.mkdir()
        root_b.mkdir()
        deep = folder / ("isolated-profile-" + "nested-" * 18)
        home_a, home_b = deep / "profile-a", deep / "profile-b"
        for home in [home_a, home_b]:
            home.mkdir(parents=True, mode=0o700)
            (home / "preferences.json").write_text(json.dumps({"settings": {
                "endpoint": "http://127.0.0.1:1/v1", "background_work": False, "auto_resume": False,
            }}))

        def env(home):
            return {**os.environ, "EARAI_HOME": str(home)}

        def execute(home, *args, check=True):
            return subprocess.run([str(binary), *map(str, args)], env=env(home),
                                  text=True, capture_output=True, timeout=15, check=check)

        def endpoint(line):
            base, token = line.strip().split("#")
            return base, token

        def get_project(session):
            base, token = session
            req = Request(base + "api/init", b"{}", {
                "X-EARAI": token, "Content-Type": "application/json",
            })
            with urlopen(req, timeout=5) as response:
                return json.load(response)["root"]

        def socket_path(home):
            key = hashlib.sha256(os.fsencode(home.resolve())).hexdigest()
            return rendezvous_dir / f"{key}.sock"

        sock_a, sock_b = socket_path(home_a), socket_path(home_b)
        assert sock_a != sock_b and len(os.fsencode(home_a / ".engine.sock")) > 108
        stale_worker = None
        try:
            # Legacy used to exit immediately with 'path must be shorter than SUN_LEN'.
            a = endpoint(execute(home_a, "--background", root_a).stdout)
            b = endpoint(execute(home_b, "--background", root_b).stdout)
            assert a != b and get_project(a) == str(root_a) and get_project(b) == str(root_b)
            for sock in (sock_a, sock_b):
                assert stat.S_ISSOCK(sock.stat().st_mode)
                assert sock.stat().st_uid == uid and stat.S_IMODE(sock.stat().st_mode) == 0o600
            assert stat.S_IMODE(rendezvous_dir.stat().st_mode) == 0o700
            assert not (home_a / ".engine.sock").exists()

            # A native owner's long-lived link prevents an early Stop.
            # Closing that link permits the same real worker to stop.
            with socket.socket(socket.AF_UNIX) as owner:
                owner.settimeout(5)
                owner.connect(str(sock_a))
                owner.sendall(b"W")
                with owner.makefile("rb") as session:
                    assert endpoint(session.readline().decode()) == a
                busy = execute(home_a, "--stop-service", check=False)
                assert busy.returncode and "Service busy" in busy.stderr
                assert get_project(b) == str(root_b)
            def stop_a():
                stop = execute(home_a, "--stop-service", check=False)
                return stop.returncode == 0 and stop.stdout.strip() == "stopped"
            wait_for(stop_a)
            a_restarted = endpoint(execute(home_a, "--background", root_a).stdout)
            assert a_restarted != a and get_project(a_restarted) == str(root_a)
            assert get_project(b) == str(root_b)
            alias = folder / "profile-alias"
            alias.symlink_to(home_a, target_is_directory=True)
            assert endpoint(execute(alias, "--background", root_a).stdout) == a_restarted
            assert execute(home_a, "--stop-service").stdout.strip() == "stopped"
            wait_for(lambda: not sock_a.exists())
            try:
                sock_a.symlink_to(sock_b)
                refused = execute(home_a, "--background", root_a, check=False)
                assert refused.returncode and "Invalid local engine socket" in refused.stderr
                assert get_project(b) == str(root_b)
            finally:
                sock_a.unlink(missing_ok=True)

            # Crash a real worker and prove the exact stale sentinel is left
            # behind and repaired by a subsequent CLI-mediated start.
            stale_worker = subprocess.Popen([str(binary), "--worker", str(root_a)],
                                            env=env(home_a), stdout=subprocess.DEVNULL,
                                            stderr=subprocess.PIPE, text=True)
            wait_for(sock_a.exists)
            with socket.socket(socket.AF_UNIX) as owner:
                owner.settimeout(5)
                owner.connect(str(sock_a))
                owner.sendall(b"W")
                with owner.makefile("rb") as session:
                    assert get_project(endpoint(session.readline().decode())) == str(root_a)
                    stale_worker.kill()
                    stale_worker.wait(timeout=5)
                    assert session.read(1) == b"", "native owner link must see EOF when its engine exits"
            assert sock_a.exists()
            a_recovered = endpoint(execute(home_a, "--background", root_a).stdout)
            assert get_project(a_recovered) == str(root_a) and get_project(b) == str(root_b)

            # Show that the ordinary short profile still uses the old socket.
            with tempfile.TemporaryDirectory(prefix="ea-", dir="/tmp") as short_temp:
                short = Path(short_temp).resolve()
                try:
                    session = endpoint(execute(short, "--background", root_b).stdout)
                    assert get_project(session) == str(root_b)
                    assert stat.S_ISSOCK((short / ".engine.sock").stat().st_mode)
                    assert not socket_path(short).exists()
                finally:
                    execute(short, "--stop-service", check=False)
            print("Service restart PASS: deep profiles, exact identity, stop/restart, stale crash socket, legacy path")
        finally:
            if stale_worker and stale_worker.poll() is None:
                stale_worker.kill()
                stale_worker.wait(timeout=5)
            for home in (home_a, home_b):
                execute(home, "--stop-service", check=False)
            if not already_exists:
                try:
                    rendezvous_dir.rmdir()
                except OSError:
                    pass


if __name__ == "__main__":
    run_test()
