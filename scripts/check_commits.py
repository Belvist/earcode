"""Read two Git trees, feed changed blobs to a trusted EARAI binary, never run project code."""
import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

MAX_BLOB = 512 * 1024


def run(args):
    if not args.earai.is_absolute():
        raise ValueError('Specify the absolute path of a trusted EARAI binary')
    env = {**os.environ, 'GIT_NO_LAZY_FETCH': '1', 'GIT_TERMINAL_PROMPT': '0'}

    def git(*params):
        return subprocess.run(
            ['git', '--no-replace-objects', '-C', str(args.repo), *params],
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            check=True, timeout=30, env=env,
        ).stdout

    def commit(sha):
        if not re.fullmatch(r'[a-f0-9]{40}|[a-f0-9]{64}', sha):
            raise ValueError('Expected full commit IDs')
        if git('cat-file', '-t', sha).strip() != b'commit':
            raise ValueError('Expected commit objects')
        return sha

    def source(oid):
        if int(git('cat-file', '-s', oid)) > MAX_BLOB:
            raise ValueError('File exceeds 512 KiB')
        data = git('cat-file', 'blob', oid)
        if b'\0' in data:
            raise ValueError('Binary file')
        return data.decode('utf-8')

    data = git('diff-tree', '-r', '--no-commit-id', '--no-abbrev', '--no-renames',
               '--no-ext-diff', '--no-textconv', '--raw', '-z',
               commit(args.base), commit(args.head), '--')
    records = data.split(b'\0')
    if records.pop() or len(records) % 2 or len(records) > 1000:
        raise ValueError('Unexpected Git output or more than 500 changed paths')
    approved = 0
    for header, raw_path in zip(records[::2], records[1::2]):
        try:
            path = raw_path.decode('utf-8')
            old_mode, mode, old, new, status = header.decode('ascii').split()
            regular = ('100644', '100755')
            if (mode not in regular or old_mode[1:] not in (*regular, '000000')
                    or status not in ('M', 'A')):
                raise ValueError('Deletion, symlink or special entry requires review')
            if status == 'M' and old_mode[1:] != mode:
                raise ValueError('Permission change requires review')
            change = {'path': path, 'before': source(old) if status == 'M' else None,
                      'after': source(new)}
            proc = subprocess.run([args.earai, '--check-change'], timeout=15,
                                  input=json.dumps(change, ensure_ascii=False).encode(),
                                  capture_output=True)
            if proc.returncode:
                raise ValueError(proc.stderr.decode(errors='replace').strip()[:600])
            result = json.loads(proc.stdout)
            if result.get('checked') is not True or result.get('path') != path:
                raise ValueError('Missing check result')
            approved += 1
        except ValueError as error:
            print(json.dumps({'review': os.fsdecode(raw_path), 'reason': str(error)}))
    changed = len(records) // 2
    print(json.dumps({'paths': changed, 'no_matching_rule': approved, 'review': changed - approved}))
    return int(approved != changed)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--repo', type=Path, default=Path.cwd())
    parser.add_argument('--earai', type=Path, required=True)
    parser.add_argument('base')
    parser.add_argument('head')
    try:
        sys.exit(run(parser.parse_args()))
    except (ValueError, OSError, subprocess.SubprocessError) as exc:
        print(json.dumps({'error': str(exc)[:400]}), file=sys.stderr)
        sys.exit(2)
