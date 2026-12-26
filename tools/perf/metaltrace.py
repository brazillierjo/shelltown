#!/usr/bin/env python3
"""GPU and real presentation measurement via `xcrun xctrace` (Metal System Trace).

    metaltrace.py <folder> [--seconds 10] [--gpu-pid PID] [--display NAME] [--analyse-only]

Writes <folder>/metal.trace and <folder>/metal.json:
  gpu        GPU time per frame of the targeted GPU process (WebKit), and of WindowServer;
  display    vsync, surfaces actually displayed, gaps, CPU-to-screen latency;
  cadence    frames produced by the GPU, compared with the displayed surfaces;
  metalMiB   Metal memory allocated (MTLDevice.currentAllocatedSize) per process.

The xctrace process is bounded by a SIGKILL: it can stay stuck while recording.
The trace contains process names, never conversation content.
"""
import argparse
import collections
import json
import os
import statistics
import subprocess
import sys
import xml.etree.ElementTree as ET

TABLES = ['metal-gpu-intervals', 'displayed-surfaces-interval', 'display-vsyncs-interval', 'metal-current-allocated-size']


def table(path):
    root = ET.parse(path).getroot()
    node = root.find('.//node')
    if node is None:
        return
    cols = [c.find('mnemonic').text for c in node.find('schema').findall('col')]
    ids = {}

    def val(e):
        if 'ref' in e.attrib:
            return ids[e.attrib['ref']]
        v = (e.text, e.attrib.get('fmt'))
        if 'id' in e.attrib:
            ids[e.attrib['id']] = v
        for c in e:
            val(c)
        return v

    for r in node.findall('row'):
        yield dict(zip(cols, [val(c) for c in r]))


def fmt(field):
    return (field[1] or field[0] or '') if field else ''


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(p / 100 * len(xs)))] if xs else None


def dist(xs):
    if not xs:
        return None
    return {'n': len(xs), 'p50': round(statistics.median(xs), 3), 'p99': round(pct(xs, 99), 3), 'max': round(max(xs), 3)}


def record(out, seconds):
    trace = os.path.join(out, 'metal.trace')
    cmd = ['xcrun', 'xctrace', 'record', '--template', 'Metal System Trace', '--all-processes',
           '--time-limit', f'{seconds}s', '--no-prompt', '--output', trace]
    try:
        with open(os.path.join(out, 'metal.log'), 'w') as log:
            subprocess.run(cmd, stdout=log, stderr=log, timeout=seconds + 40, check=True)
    except subprocess.TimeoutExpired:
        sys.exit('xctrace stuck, killed. Measurement to redo.')
    except subprocess.CalledProcessError as e:
        sys.exit(f'xctrace failed: code {e.returncode}')


def export(out):
    trace = os.path.join(out, 'metal.trace')
    for name in TABLES:
        xpath = f'/trace-toc/run[@number="1"]/data/table[@schema="{name}"]'
        subprocess.run(['xcrun', 'xctrace', 'export', '--input', trace, '--xpath', xpath, '--output', os.path.join(out, f'{name}.xml')],
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=180, check=True)


def gpu_by_frame(out, match):
    frames = collections.defaultdict(lambda: [None, None])
    channels = collections.Counter()
    for r in table(os.path.join(out, 'metal-gpu-intervals.xml')):
        if match not in fmt(r['process']):
            continue
        start, dur = int(r['start'][0]), int(r['duration'][0])
        channels[fmt(r['channel-name'])] += dur
        e = frames[fmt(r['frame-number'])]
        e[0] = start if e[0] is None else min(e[0], start)
        e[1] = start + dur if e[1] is None else max(e[1], start + dur)
    spans = [(b - a) / 1e6 for a, b in frames.values()]
    starts = sorted(a for a, _ in frames.values())
    gaps = [(b - a) / 1e6 for a, b in zip(starts, starts[1:])]
    return {
        'frames': len(frames),
        'gpuTimeMs': dist(spans),
        'frameIntervalMs': dist(gaps),
        'channelTotalMs': {k: round(v / 1e6, 1) for k, v in channels.items()},
    }


def analyse(out, gpu_pid, display):
    match = f'com.apple.WebKit.GPU ({gpu_pid})' if gpu_pid else 'com.apple.WebKit.GPU'
    res = {'gpu': {'webkit': gpu_by_frame(out, match), 'windowserver': gpu_by_frame(out, 'WindowServer')}}

    vs = collections.defaultdict(set)
    for r in table(os.path.join(out, 'display-vsyncs-interval.xml')):
        vs[fmt(r['display-name'])].add(int(r['timestamp'][0]))
    surfaces = collections.defaultdict(list)
    for r in table(os.path.join(out, 'displayed-surfaces-interval.xml')):
        surfaces[fmt(r['display-name'])].append(r)

    res['display'] = {}
    for name, rows in surfaces.items():
        if display and display not in name:
            continue
        starts = sorted(int(r['start'][0]) for r in rows)
        gaps = [(b - a) / 1e6 for a, b in zip(starts, starts[1:])]
        own = [r for r in rows if match in fmt(r['event-label'])]
        lat = [int(r['cpu-to-display-latency'][0]) / 1e6 for r in own if r.get('cpu-to-display-latency') and r['cpu-to-display-latency'][0]]
        span = (starts[-1] - starts[0]) / 1e9 if len(starts) > 1 else 0
        med = statistics.median(gaps) if gaps else 0
        vsyncs = sorted(vs.get(name, []))
        vgaps = [(b - a) / 1e6 for a, b in zip(vsyncs, vsyncs[1:])]
        res['display'][name] = {
            'surfaces': len(rows),
            'surfacesFromTarget': len(own),
            'surfacesPerSecond': round(len(rows) / span, 2) if span else None,
            'intervalMs': dist(gaps),
            'gapsOver1_5x': sum(1 for g in gaps if g > 1.5 * med),
            'vsyncIntervalMs': dist(vgaps),
            'cpuToDisplayMs': dist(lat),
        }

    mem = collections.defaultdict(list)
    for r in table(os.path.join(out, 'metal-current-allocated-size.xml')):
        mem[fmt(r['process'])].append(int(r['current-allocated-size'][0]) / (1024 * 1024))
    res['metalMiB'] = {k: {'first': round(v[0], 1), 'last': round(v[-1], 1), 'max': round(max(v), 1)} for k, v in mem.items() if match in k}
    return res


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('dossier')
    ap.add_argument('--seconds', type=int, default=10)
    ap.add_argument('--gpu-pid', type=int)
    ap.add_argument('--display')
    ap.add_argument('--analyse-only', action='store_true')
    a = ap.parse_args()
    os.makedirs(a.dossier, exist_ok=True)
    if not a.analyse_only:
        record(a.dossier, a.seconds)
    export(a.dossier)
    res = analyse(a.dossier, a.gpu_pid, a.display)
    with open(os.path.join(a.dossier, 'metal.json'), 'w') as f:
        json.dump(res, f, indent=1, ensure_ascii=False)
    print(json.dumps(res, ensure_ascii=False, indent=1))


if __name__ == '__main__':
    main()
