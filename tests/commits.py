"""Exercise the real binary and Git with disposable commits, without project hooks."""
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

binary = Path(os.environ.get('EARAI_EXE', 'target/release/earai')).resolve()
script = Path(__file__).resolve().parents[1] / 'scripts' / 'check_commits.py'
with tempfile.TemporaryDirectory() as tmp:
    repo = Path(tmp)

    def git(*args):
        return subprocess.check_output(
            ['git', '-c', 'user.email=fixture@example.invalid', '-c', 'user.name=Fixture',
             '-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', *args], cwd=repo,
            env={**os.environ, 'GIT_CONFIG_GLOBAL': os.devnull, 'GIT_CONFIG_NOSYSTEM': '1'},
        ).decode().strip()

    def commit():
        git('add', '-A')
        git('commit', '-qm', 'fixture')
        return git('rev-parse', 'HEAD')

    def verify(old, new, code, reason):
        proc = subprocess.run([sys.executable, script, '--repo', tmp, '--earai', binary, old, new],
                              capture_output=True, text=True, timeout=20)
        assert proc.returncode == code, (proc.returncode, proc.stdout, proc.stderr)
        assert reason in proc.stdout + proc.stderr, (proc.stdout, proc.stderr)
        if code < 2:
            summary = json.loads(proc.stdout.splitlines()[-1])
            assert summary['paths'] == 1 and summary['review'] == code

    git('init', '-q')
    cart = repo / 'cart price.py'
    tests = repo / 'test_cart.py'
    cart.write_text('total = price + discount\n')
    tests.write_text('assert total == 80\n')
    a = commit()
    cart.write_text('total = price - discount\n')
    b = commit()
    tests.write_text('assert total == 120\n')
    c = commit()
    tests.write_text('assert True\n')
    d = commit()
    tests.unlink()
    e = commit()
    cart.write_text('client.get(url, verify=False)\n')
    f = commit()
    # An uncommitted file should never be evaluated in place of either tree.
    cart.write_text('raise RuntimeError("do not run me")')
    verify(a, b, 0, 'no_matching_rule')
    verify(b, c, 1, 'Existing tests are protected')
    verify(c, d, 1, 'Skipped or unconditional')
    verify(d, e, 1, 'Deletion')
    verify(e, f, 1, 'TLS validation disabled')
    verify('HEAD', f, 2, 'full commit IDs')
    print('Commit checks PASS: real fix, changed expectation, empty assertion, deletion, TLS, invalid ID')
