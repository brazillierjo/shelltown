#!/usr/bin/env python3
"""CPU, memory, wakeups and disk per process, without privileges.

    procstat.py --root PID [--names shelltown-engine,"Shelltown Notch"] [--seconds 60] [--step 1] [--output f.json]

Follows the root process, the processes it is responsible for (WebKit), and the given names.
CPU: two sources, `proc_pid_rusage` and `ps -o time=`, in % of one core.
Memory: `ri_phys_footprint`, the value given by `footprint` and `vmmap`. Do not sum without
caution: shared memory counts for each process.
Energy: `ri_energy_nj`, a relative CPU indicator, uncalibrated, without the GPU.
"""
import argparse
import ctypes
import json
import re
import statistics
import subprocess
import sys
import time

libc = ctypes.CDLL(None, use_errno=True)
FIELDS = """user_time system_time pkg_idle_wkups interrupt_wkups pageins wired_size resident_size phys_footprint
proc_start_abstime proc_exit_abstime child_user_time child_system_time child_pkg_idle_wkups child_interrupt_wkups
child_pageins child_elapsed_abstime diskio_bytesread diskio_byteswritten cpu_time_qos_default cpu_time_qos_maintenance
cpu_time_qos_background cpu_time_qos_utility cpu_time_qos_legacy cpu_time_qos_user_initiated cpu_time_qos_user_interactive
billed_system_time serviced_system_time logical_writes lifetime_max_phys_footprint instructions cycles billed_energy
serviced_energy interval_max_phys_footprint runnable_time flags user_ptime system_ptime pinstructions pcycles energy_nj
penergy_nj""".split()


class Rusage(ctypes.Structure):
    _fields_ = [('uuid', ctypes.c_uint8 * 16)] + [(n, ctypes.c_uint64) for n in FIELDS] + [('reserved', ctypes.c_uint64 * 14)]


class Timebase(ctypes.Structure):
    _fields_ = [('numer', ctypes.c_uint32), ('denom', ctypes.c_uint32)]


tb = Timebase()
libc.mach_timebase_info(ctypes.byref(tb))
TICK_NS = tb.numer / tb.denom
libc.responsibility_get_pid_responsible_for_pid.restype = ctypes.c_int
libc.responsibility_get_pid_responsible_for_pid.argtypes = [ctypes.c_int]
libc.proc_listallpids.restype = ctypes.c_int
libc.proc_name.restype = ctypes.c_int


def rusage(pid):
    r = Rusage()
    if libc.proc_pid_rusage(ctypes.c_int(pid), ctypes.c_int(6), ctypes.byref(r)) != 0:
        return None
    return r


def all_pids():
    buf = (ctypes.c_int * 8192)()
    n = libc.proc_listallpids(buf, ctypes.sizeof(buf))
    return [buf[i] for i in range(max(0, n)) if buf[i] > 0]


def name_of(pid):
    b = ctypes.create_string_buffer(256)
    libc.proc_name(ctypes.c_int(pid), b, 256)
    return b.value.decode(errors='replace')


def discover(root, names):
    out = {}
    if root:
        out[root] = name_of(root) or 'root'
    for pid in all_pids():
        n = name_of(pid)
        if root and libc.responsibility_get_pid_responsible_for_pid(pid) == root and pid != root:
            out[pid] = n
        elif n in names:
            out[pid] = n
    return out


def ps_seconds(pid):
    try:
        t = subprocess.run(['ps', '-o', 'time=', '-p', str(pid)], capture_output=True, text=True, timeout=5).stdout.strip()
    except subprocess.TimeoutExpired:
        return None
    m = re.match(r'(?:(\d+):)?(\d+):(\d+(?:\.\d+)?)$', t)
    if not m:
        return None
    h, mi, s = m.groups()
    return int(h or 0) * 3600 + int(mi) * 60 + float(s)


def cpu_seconds(r):
    return (r.user_time + r.system_time) * TICK_NS / 1e9


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--root', type=int)
    ap.add_argument('--names', default='')
    ap.add_argument('--seconds', type=float, default=60)
    ap.add_argument('--step', type=float, default=1)
    ap.add_argument('--output')
    a = ap.parse_args()
    names = {n for n in a.names.split(',') if n}
    procs = discover(a.root, names)
    if not procs:
        sys.exit('no process found')
    first = {p: rusage(p) for p in procs}
    first_ps = {p: ps_seconds(p) for p in procs}
    t0 = time.monotonic()
    foot = {p: [] for p in procs}
    while time.monotonic() - t0 < a.seconds:
        for p in procs:
            r = rusage(p)
            if r:
                foot[p].append(r.phys_footprint / 1e6)
        time.sleep(a.step)
    dt = time.monotonic() - t0
    report = {'dureeS': round(dt, 1), 'processus': {}}
    for p, n in procs.items():
        a0, a1 = first[p], rusage(p)
        if not a0 or not a1:
            report['processus'][f'{n} ({p})'] = {'fini': True}
            continue
        s0, s1 = first_ps[p], ps_seconds(p)
        report['processus'][f'{n} ({p})'] = {
            'cpuPct': round(100 * (cpu_seconds(a1) - cpu_seconds(a0)) / dt, 2),
            'cpuPctPs': round(100 * (s1 - s0) / dt, 2) if s0 is not None and s1 is not None else None,
            'empreinteMo': {'p50': round(statistics.median(foot[p]), 1), 'max': round(max(foot[p]), 1), 'dernier': round(foot[p][-1], 1), 'crete': round(a1.lifetime_max_phys_footprint / 1e6, 1)} if foot[p] else None,
            'reveilsParS': round((a1.interrupt_wkups - a0.interrupt_wkups) / dt, 1),
            'disqueOctetsParS': {'lus': round((a1.diskio_bytesread - a0.diskio_bytesread) / dt), 'ecrits': round((a1.diskio_byteswritten - a0.diskio_byteswritten) / dt)},
            'energieCpuW': round((a1.energy_nj - a0.energy_nj) / dt / 1e9, 4),
        }
    text = json.dumps(report, ensure_ascii=False, indent=1)
    if a.output:
        with open(a.output, 'w') as f:
            f.write(text + '\n')
    print(text)


if __name__ == '__main__':
    main()
