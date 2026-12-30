"""Exercise typing, painting and Ctrl+S on an isolated Linux X11 display.

The only input target is a synthetic document in a private Xvfb instance.
Pipe stdout to tools/markdown-trace.py to summarize the shared source trace.
"""

import argparse
from contextlib import contextmanager
import ctypes as c
import json
import os
import sys
from pathlib import Path
import re
import subprocess
import tempfile
import time


def specimen(language, kib):
    if language == "md":
        title = "# 项目记录".encode()
        line = "中英文混排 English text 和表情 📚。".join(["进度"] * 11)
        section = f"\n\n## 阅读手记\n\n{line}\n\n- [ ] 检查内容\n\n```rs\nfn main() {{}}\n```\n".encode()
        return title + section * (kib * 1024 // len(section) + 1), len(title)
    yaml = language == "yaml"
    prefix = "# 本地开发环境" if yaml else '{"title":"接口示例'
    suffix = "\nservices:\n" if yaml else '",\n"services":[\n'
    parts = [prefix, suffix]
    size = len("".join(parts).encode())
    message = "中文配置 text 🧪" * (32 if kib == 10240 else 1)
    index = 0
    while size < kib * 1024 or (kib == 10 and yaml and index < 112):
        title = f"接口示例 {index}"
        if yaml:
            row = (f'  service_{index}:\n    title: "{title}"\n'
                   f'    type: "{message}"\n    port: 8080\n')
        else:
            row = (",\n" if index else "") + json.dumps(
                dict(title=title, type=message, port=8080), ensure_ascii=False
            )
        parts.append(row)
        size += len(row.encode())
        index += 1
    if not yaml:
        parts.append("\n]}\n")
    return "".join(parts).encode(), len(prefix.encode())


@contextmanager
def running(*args, **kwargs):
    with subprocess.Popen(args, **kwargs) as child:
        try:
            yield child
        finally:
            child.terminate()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()


def locate(app, env, filename):
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline and app.poll() is None:
        tree = subprocess.check_output(
            ["xwininfo", "-root", "-children"], env=env, text=True
        )
        for line in tree.splitlines():
            if f'"{filename} - Kernova"' in line:
                window = re.search(r"(0x[\da-f]+).*?\s(\d+)x(\d+)\+(\d+)\+(\d+)", line)
                if window:
                    return tuple(int(s, 0) for s in window.groups())
        time.sleep(0.15)
    raise RuntimeError("Kernova did not show the test file")


def type_text(connection, window, language):
    x, xt, display = connection
    handle, width, height, left, top = window
    if (width, height) != (1100, 820):
        raise RuntimeError(f"Unexpected client size {width}x{height}")
    x.XSetInputFocus(display, handle, 2, 0)
    xt.XTestFakeMotionEvent(display, -1, left + 350, top + 193, 0)
    for down in (1, 0):
        xt.XTestFakeButtonEvent(display, 1, down, 0)
    x.XFlush(display)
    time.sleep(0.4)

    def key(*names):
        codes = [x.XKeysymToKeycode(display, x.XStringToKeysym(n.encode())) for n in names]
        for down, group in [(1, codes), (0, reversed(codes))]:
            for code in group:
                xt.XTestFakeKeyEvent(display, code, down, 0)
        x.XFlush(display)

    key("Control_L", "Home")
    time.sleep(0.25)
    key("End")
    if language == "json":
        key("Left")
        key("Left")
    time.sleep(0.25)
    start = time.monotonic()
    for i in range(100):
        key("x")
        time.sleep(max(0, start + (i + 1) / 10 - time.monotonic()))
    time.sleep(1.8)
    key("Control_L", "s")


def has_full_preview(trace, length):
    # A local caret-area paint and the subsequent full layout share a revision.
    # Wait specifically for a paint after submitting the complete saved source.
    revisions = re.findall(rb"^md input (\d+) ", trace, flags=re.MULTILINE)
    if len(revisions) < 100:
        return False
    revision = revisions[-1]
    start = trace.rfind(f"bytes={length} full=true".encode())
    return (start >= 0 and b"md submit " + revision + b" " in trace[trace.rfind(b"\n", 0, start) + 1:start]
            and b"\nmd paint " + revision + b" " in trace[start:])


def run(args, connection, display_name, root, original, offset):
    path = root / ("bench." + args.language)
    path.write_bytes(original)
    expected = original[:offset] + b"x" * 100 + original[offset:]
    env = dict(os.environ, DISPLAY=display_name, KERNOVA_MD_TRACE="1",
               XDG_CONFIG_HOME=str(root / "config"), XDG_STATE_HOME=str(root / "state"),
               XDG_DATA_HOME=str(root / "data"))
    env.pop("WAYLAND_DISPLAY", None)
    with tempfile.TemporaryFile() as log:
        with running(args.binary, path, env=env, stderr=log, stdout=subprocess.DEVNULL) as app:
            window = locate(app, env, path.name)
            ready = {10: 3, 1024: 6, 10240: 50 if args.language == "md" else 12}
            time.sleep(args.ready if args.ready is not None else ready[args.kib])
            type_text(connection, window, args.language)
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline and app.poll() is None:
                if path.stat().st_size != len(original):
                    break
                time.sleep(0.2)
            time.sleep(0.6)
            if args.language == "md":
                deadline = time.monotonic() + 180
                while app.poll() is None and time.monotonic() < deadline:
                    if has_full_preview(os.pread(log.fileno(), 1024 * 1024, 0), len(expected)):
                        break
                    time.sleep(0.25)
        log.seek(0)
        events = [line for line in log.read().decode(errors="replace").splitlines()
                  if line.startswith("md ")]
    print("md sample", args.kib)
    print("\n".join(events), flush=True)
    if path.read_bytes() != expected:
        raise RuntimeError("Saved bytes differ from the expected single insertion")
    inputs = [line.split()[2] for line in events if line.startswith("md input ")]
    frames = [line.split()[2] for line in events if line.startswith("md source ")]
    if len(inputs) != 100 or not frames or frames[-1] != inputs[-1]:
        raise RuntimeError("Incomplete source trace")
    if args.language == "md":
        paints = [line.split()[2] for line in events if line.startswith("md paint ")]
        if not paints or paints[-1] != inputs[-1]:
            raise RuntimeError("Incomplete Markdown preview trace")
        if not has_full_preview("\n".join(events).encode(), len(expected)):
            raise RuntimeError("Full Markdown layout did not finish after the last edit")
    print(f"{path.name}: {len(original)} -> {len(expected)} bytes verified", file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--language", choices=("yaml", "json", "md"), default="yaml")
    parser.add_argument("--kib", type=int, choices=(10, 1024, 10240), default=10)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--ready", type=float, help="extra startup time in seconds after file opens")
    args = parser.parse_args()
    if args.runs <= 0:
        parser.error("expected at least one run")
    original, offset = specimen(args.language, args.kib)
    with running("Xvfb", "-displayfd", "1", "-screen", "0", "1440x960x24",
                 "-nolisten", "tcp", stdout=subprocess.PIPE) as server:
        display_name = ":" + str(int(server.stdout.readline()))
        x = c.CDLL("libX11.so.6")
        xt = c.CDLL("libXtst.so.6")
        x.XOpenDisplay.restype = c.c_void_p
        display = c.c_void_p(x.XOpenDisplay(display_name.encode()))
        if not display:
            raise RuntimeError("Xvfb did not start")
        try:
            for _ in range(args.runs):
                with tempfile.TemporaryDirectory() as tmp:
                    run(args, (x, xt, display), display_name, Path(tmp), original, offset)
        finally:
            x.XCloseDisplay(display)


if __name__ == "__main__":
    main()
