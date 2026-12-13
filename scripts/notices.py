"""Collect notices from local registry sources after cargo fetch --locked."""
from pathlib import Path
import os, tomllib
packages=tomllib.loads(Path('Cargo.lock').read_text())['package']
sources=list(Path(os.getenv('CARGO_HOME',Path.home()/'.cargo'),'registry/src').glob('*/'))
sections={}
summary=['Locked Rust dependencies, including build and target-specific crates.\n']
for x in packages:
    if not x.get('source'): continue
    name=x['name']+'-'+x['version']
    folder=next((p/name for p in sources if (p/name).is_dir()),None)
    assert folder, 'Run cargo fetch --locked to install '+name
    meta=tomllib.loads((folder/'Cargo.toml').read_text())['package']
    summary.append(f"{name}   {meta.get('license','See package')}   https://crates.io/crates/{x['name']}/{x['version']}")
    for f in sorted(folder.iterdir()):
        if not f.is_file() or not f.name.upper().startswith(('LICENCE','LICENSE','NOTICE','COPYING','COPYRIGHT')):continue
        text=f.read_text(errors='replace').strip()
        if text: sections.setdefault(text,[]).append(name+' / '+f.name)
for body,names in sections.items():
    summary.extend(['','-'*70,*names,'',body])
Path('RUST_NOTICES.txt').write_text('\n'.join(summary)+'\n')
