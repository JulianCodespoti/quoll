"""Save to a disposable overlay and time through the parked shell's next presentation.

Run from the repo root after check.ps1. No messages are sent to the user's shell.
"""
import argparse
import json
import math
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time


def card_click(pid, scale):
    # Target the parked editor only. Post client coordinates without touching the real pointer.
    import ctypes as c
    from ctypes import wintypes as w
    user = c.windll.user32
    user.FindWindowExW.argtypes = [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR]
    user.FindWindowExW.restype = w.HWND
    user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
    user.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
    user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
    hwnd = None
    while True:
        hwnd = user.FindWindowExW(None, hwnd, 'Tileshell', None)
        if not hwnd:
            raise RuntimeError('no parked editor')
        owner, rect = w.DWORD(), w.RECT()
        user.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value == pid and user.GetWindowRect(hwnd, c.byref(rect)):
            if rect.top > 5000 and abs(rect.right-rect.left-638*scale) < 3:
                break

    def click(index):
        x = round((56+97+(index % 3)*166)*scale)
        y = round((56+178+(index // 3)*164)*scale)
        for msg, buttons in [(0x201, 1), (0x202, 0)]:
            if not user.PostMessageW(hwnd, msg, buttons, (y << 16) + x):
                raise RuntimeError('could not post to parked panel')
    return click


def measure(exe, shipped, kind, count, scale):
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temp:
        root = Path(temp)
        config = root / 'shell'
        shutil.copytree(shipped, config)
        home = root / 'mine'
        home.mkdir()
        log = root / 'log'
        env = dict(os.environ, TILESHELL_CACHE=str(root / 'cache'), TILESHELL_HOME=str(home))
        child = subprocess.Popen([exe, 'bench', '--config', config, '--log', log, '--scale', str(scale)], env=env)
        try:
            def until(read):
                end = time.monotonic() + 12
                while time.monotonic() < end and child.poll() is None:
                    if log.exists() and (result := read(log.read_text())):
                        return result
                    time.sleep(.001)
                raise RuntimeError(f'{kind}: no frame from {child.pid}')

            until(lambda text: 'first_frame' in text)
            time.sleep(6)  # first idle trim and helper replies
            editing = kind in ('editor', 'click')
            if editing:
                subprocess.run([exe, 'send', 'appearance', '--pid', str(child.pid)], env=env, check=True)
                time.sleep(.5)
            if kind == 'click':
                click = card_click(child.pid, scale)
            name = 'reloaded_editor' if editing else 'reloaded'
            old = (config / 'theme.lua').read_text()
            samples = []
            for i in range(count + 6):
                if kind == 'theme':
                    target = config / 'theme.lua'
                    value = old.replace('#151821', '#103456' if i % 2 else '#542041')
                    assert value != old
                else:
                    target = home / 'appearance.ini'
                    look = ['Orbit', 'Pearl', 'Ember', 'Carbon', 'Lagoon', 'Iris'][i % 6]
                    value = f'preset = {look}\n'
                tmp = target.with_suffix('.tmp')
                tmp.write_text(value)
                start = time.time_ns() / 1e6
                if kind == 'click':
                    click(i % 6)
                else:
                    tmp.replace(target)

                def frame(text):
                    for line in reversed(text.splitlines()):
                        if line.startswith(f'BENCH {name} '):
                            stamp = float(line.split()[2])
                            return stamp - start if stamp > start else None
                    return None

                ms = until(frame)
                if kind == 'click' and target.read_text().strip() != value.strip():
                    raise RuntimeError(f'wrong card: {target.read_text()} instead of {value}')
                if i >= 6:
                    samples.append(round(ms, 3))
                time.sleep(.035)
            ordered = sorted(samples)
            return dict(scenario=kind, scale=scale, n=count, p50=ordered[math.ceil(.5 * count)-1],
                        p95=ordered[math.ceil(.95 * count)-1], worst=max(samples),
                        missed=sum(t >= 16 for t in samples), ms=samples)
        finally:
            child.kill()
            child.wait()


if __name__ == '__main__':
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument('--exe', type=Path, default=Path('tileshell.exe'))
    cli.add_argument('--shell', type=Path, default=Path('shell'))
    cli.add_argument('--runs', type=int, default=60)
    cli.add_argument('--scale', type=float, default=1)
    scenarios = ['theme', 'presets', 'editor', 'click']
    cli.add_argument('--scenario', choices=scenarios, nargs='+', default=scenarios)
    options = cli.parse_args()
    for scenario in options.scenario:
        print(json.dumps(measure(options.exe.resolve(), options.shell, scenario, options.runs, options.scale)), flush=True)
