#!/usr/bin/env python3
"""Runs a hook N times with a payload on standard input, and reports the durations.

    bench.py <binary> <payload.json> [--fois 200] [-- binary arguments...]

Serves both the prototype in this folder and the real `shelltown-hook`.
Prototype : `clang -O2 hook.c -o hook -framework Security -framework CoreFoundation`, `clang -O2 server.c -o server`,
then sign both (`codesign --force --options runtime --sign <identity>`) in a temporary folder.
    ./server <socket> &
    bench.py ./hook payload.json -- <socket>
    bench.py ./hook payload.json -- <socket> verify '<requirement>'
The first maximum value often reflects the first launch of a fresh binary.
"""
import argparse
import statistics
import subprocess
import time


def run(cmd, payload, n):
    xs = []
    for _ in range(n):
        t = time.perf_counter()
        subprocess.run(cmd, input=payload, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        xs.append((time.perf_counter() - t) * 1000)
    xs.sort()
    return f'n={n} median {statistics.median(xs):.2f} ms, 95th {xs[int(.95 * n)]:.2f}, 99th {xs[int(.99 * n)]:.2f}, max {xs[-1]:.2f}'


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('binaire')
    ap.add_argument('charge')
    ap.add_argument('--fois', type=int, default=200)
    ap.add_argument('reste', nargs='*')
    a = ap.parse_args()
    with open(a.charge, 'rb') as f:
        payload = f.read()
    print('launcher cost (/usr/bin/true):', run(['/usr/bin/true'], payload, a.fois))
    print('hook :', run([a.binaire, *a.reste], payload, a.fois))


if __name__ == '__main__':
    main()
