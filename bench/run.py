#!/usr/bin/env python3
"""Runs the benchmark one process at a time and writes results/results.json and results/RESULTS.md.
run.py [native|browser|software|report] [RUNS] [RECORDING...]   (QUIET=seconds to wait for a quiet moment; the libraries take turns, so that a slow moment hits all of them)"""
import json, os, pathlib, statistics, subprocess, sys, time
B = pathlib.Path(__file__).resolve().parent
NODE = os.environ.get('NODE', '/home/calvin/projects/blood-state/.tools/node/bin/node')
RECS = [f'{w}-{e}' for w in ('desktop', 'scroll', 'video') for e in ('raw', 'hextile', 'zrle', 'tight', 'tightjpeg')]
NATIVE = {'blood-vnc': 'blood', 'LibVNCClient': 'rivals/libvncclient', 'TigerVNC': 'rivals/tigervnc'}
BROWSER = {'blood-vnc': 'blood', 'noVNC': 'novnc'}
OUT = B / 'results/results.json'

NOTES = """# Benchmark results

Decoding of recorded sessions, 1920x1080, sent by a local replay server as fast as the client reads. Lower is better.

- **Machine:** AMD Ryzen AI Max+ PRO 495, 32 threads, CPU governor `powersave`, in use for other work. The runner waits for a quiet moment before each recording; `load` in results.json is the number of other running threads it settled for.
- **Rivals:** LibVNCClient 0.9.15 and TigerVNC's client library 1.16.2 (both `-O3 -march=native`, with libjpeg-turbo 3.2.2 and zlib-ng 2.3.3), noVNC 1.7.0 (unmodified). TigerVNC and native blood-vnc use several threads (blood-vnc up to 8), LibVNCClient one. In the browser, blood-vnc decodes JPEG in up to 6 workers, and noVNC leaves JPEG to the browser.
- **blood-vnc:** native through the Rust crate, built for x86-64-v3; in Chromium as WebAssembly with 128-bit SIMD.
- **Runs:** medians of 7 native, 6 GPU canvas, 4 software canvas, after a warm-up. The libraries take turns.
- **Browser time** ends when the picture is on the canvas. blood-vnc paints at most once per screen refresh, noVNC every update; that is part of the difference. Browser CPU time covers all of Chromium.
- **Pictures:** every lossless recording gives exactly the same pixels in all libraries. On JPEG, blood-vnc differs from libjpeg-turbo by 0.07 to 0.22 of 255 levels on average and by 12 at most. It enlarges the colour planes by repeating samples, which is probably the main cause, and is also a little less work.
- Compare libraries within a row. Rows hold different numbers of updates.
- **Not measured:** delay from key press to picture, slow networks, memory.
"""

def running():
    return int(open('/proc/loadavg').read().split()[3].split('/')[0]) - 1

def gpu():
    """How busy the busiest GPU is, in percent; 0 if the driver doesn't say."""
    return max((int(f.read_text()) for f in pathlib.Path('/sys/class/drm').glob('card*/device/gpu_busy_percent')), default=0)

def quiet(screen, limit=int(os.environ.get('QUIET', 90))):
    """Waits until few other threads run, for 2 seconds on average, or gives up. Returns that average.
    With `screen`, the GPU must be mostly idle as well."""
    end = time.time() + limit
    while True:
        n = g = 0
        for _ in range(20): n += running(); g += gpu(); time.sleep(.1)
        if n / 20 < 6 and not (screen and g / 20 > 30) or time.time() > end: return n / 20

def lines(cmd, **env):
    r = subprocess.run(cmd, env={**os.environ, **env}, capture_output=True, text=True, timeout=120)
    return [json.loads(l) for l in r.stdout.splitlines() if l.startswith('{')]

def native(rec, runs, port):
    f = B / f'corpus/{rec}.rec'
    got = {l: [] for l in NATIVE}
    srv = subprocess.Popen([B / 'replay/target/release/replay', f, str(port)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(.4)
    try:
        for i in range(runs + 1):
            for l, d in NATIVE.items():
                r = lines([B / d / 'run.sh', '127.0.0.1', str(port)])[0]
                if i: got[l].append(r)
    finally: srv.kill(); srv.wait()
    return got

def browser(rec, runs, gpu):
    got = {l: [] for l in BROWSER}
    for part in range(2):
        for l, a in BROWSER.items():
            # The first page of each browser warms it up.
            got[l] += lines([NODE, B / 'browser/run.mjs', B / f'corpus/{rec}.rec', a, str(runs // 2 + 1)], GPU=gpu)[1:]
    return got

def summary(rs):
    m = lambda k: round(statistics.median(r[k] for r in rs), 2)
    cpu = 'browser_cpu_ms' if 'browser_cpu_ms' in rs[0] else 'cpu_ms'
    w = sorted(r['wall_ms'] for r in rs)
    return {'wall': m('wall_ms'), 'min': round(w[0], 2), 'max': round(w[-1], 2), 'cpu': m(cpu), 'runs': len(rs), 'hashes': sorted({r['hash'] for r in rs}), 'version': rs[0]['version']}

def main():
    what = sys.argv[1] if len(sys.argv) > 1 else 'native'; runs = int(sys.argv[2]) if len(sys.argv) > 2 else 5
    data = json.loads(OUT.read_text()) if OUT.exists() else {}
    if what != 'report':
        t = data.setdefault(what, {})
        for i, rec in enumerate(sys.argv[3:] or RECS):
            busy = quiet(what != 'native')
            got = native(rec, runs, 16700 + i) if what == 'native' else browser(rec, runs, '1' if what == 'browser' else '0')
            want = json.loads(open(B / f'corpus/{rec}.rec', 'rb').read(4096).split(b'\n')[1])['hash']
            t[rec] = {l: dict(summary(rs), exact=all(r['hash'] == want for r in rs)) for l, rs in got.items()}
            t[rec]['load'] = busy
            print(rec, {l: v['wall'] for l, v in t[rec].items() if l != 'load'}, 'others running:', busy, flush=True)
        OUT.write_text(json.dumps(data, indent=1))
    md = [NOTES]
    for what, libs in (('native', NATIVE), ('browser', BROWSER), ('software', BROWSER)):
        if what not in data: continue
        md += ['## ' + {'native': 'Native', 'browser': 'Chromium, canvas on the GPU', 'software': 'Chromium, software canvas'}[what], '', 'Milliseconds, median: elapsed (CPU). Bold is the least elapsed time.', '', '| recording | ' + ' | '.join(libs) + ' |', '|---|' + '---:|' * len(libs)]
        for rec, r in data[what].items():
            best = min(r[l]['wall'] for l in libs)
            f = lambda v: f'{v:.0f}' if v >= 100 else f'{v:.1f}'
            md.append(f'| {rec} | ' + ' | '.join((f"**{f(r[l]['wall'])}**" if r[l]['wall'] == best else f(r[l]['wall'])) + f" ({f(r[l]['cpu'])})" + ('' if r[l]['exact'] or 'jpeg' in rec else ' WRONG PICTURE') for l in libs) + ' |')
        md.append('')
    (B / 'results/RESULTS.md').write_text('\n'.join(md)); print('\n'.join(md))
main()
