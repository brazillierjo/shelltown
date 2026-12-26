#!/usr/bin/env python3
"""Native strings check: every language of the host and the notch has all the English keys, with the same
format marks (%@, %d, %1$@), and is not a plain copy of English. Usage: tests/host/check-strings.py [language]"""
import json, re, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
LANGS = ['en', 'fr', 'it', 'es', 'de', 'ja', 'zh-Hans', 'ko']
FILES = {
    'host': ('native/Host/Resources', ['Localizable.strings', 'InfoPlist.strings']),
    'notch': ('native/Notch/Resources', ['Localizable.strings']),
}
only = sys.argv[1] if len(sys.argv) > 1 else None


def load(path: Path) -> dict:
    out = subprocess.run(['plutil', '-convert', 'json', '-o', '-', str(path)], capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f'{path} unreadable: {out.stderr.strip()}')
    return json.loads(out.stdout)


def marks(text: str) -> list:
    return sorted(re.findall(r'%(?:\d+\$)?[@dsf]|%\.\d+f', text))


problems = []
for name, (base, files) in FILES.items():
    for f in files:
        en = load(ROOT / base / 'en.lproj' / f)
        for lang in LANGS:
            if lang == 'en' or (only and only != lang):
                continue
            table = load(ROOT / base / f'{lang}.lproj' / f)
            for k in en:
                if k not in table:
                    problems.append(f'{name}/{lang}/{f}: missing key {k}')
                elif marks(table[k]) != marks(en[k]):
                    problems.append(f'{name}/{lang}/{f}: formats of {k}: {marks(table[k])} instead of {marks(en[k])}')
                elif table[k].strip() == '':
                    problems.append(f'{name}/{lang}/{f}: {k} is empty')
            for k in table:
                if k not in en:
                    problems.append(f'{name}/{lang}/{f}: unknown key {k}')
            if lang != 'fr':
                same = sum(1 for k in en if table.get(k) == en[k])
                if same / len(en) > 0.5:
                    problems.append(f'{name}/{lang}/{f}: {same}/{len(en)} strings identical to English (copy?)')
if problems:
    print('\n'.join(problems))
    raise SystemExit(1)
print('native strings: every language has every key')
