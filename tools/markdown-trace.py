"""Summarize KERNOVA_MD_TRACE=1 output from one Markdown window on stdin."""

from bisect import bisect_left
import math
import re
import statistics
import sys


def summary(label, inputs, frames, queue, stale, slices, reconciled):
    if not inputs:
        return
    print(f"{label}  inputs={len(inputs)}  max_queued={queue}  stale={stale}")
    if slices:
        print(f"  local   updates={len(slices)} max_bytes={max(slices.values())}")
    if reconciled:
        print(f"  full    updates={len(reconciled)} "
              f"median={statistics.median(reconciled):.2f}ms max={max(reconciled):.2f}ms")
    for channel in ("source", "submit", "paint"):
        timeline = sorted(frames[channel].items())
        versions = [v for v, _ in timeline]
        delays = []
        for revision, stamp in inputs.items():
            # All coalesced edits count toward the first frame containing them.
            index = bisect_left(versions, revision)
            if index < len(timeline):
                delays.append((timeline[index][1] - stamp) / 1000)
        if not delays:
            continue
        gap = max((b[1] - a[1] for a, b in zip(timeline, timeline[1:])), default=0)
        p95 = sorted(delays)[math.ceil(len(delays) * .95) - 1]
        print(f"  {channel:<7} frames={len(timeline)} covered={len(delays)} "
              f"median={statistics.median(delays):.2f}ms p95={p95:.2f}ms "
              f"max={max(delays):.2f}ms longest_gap={gap / 1000:.2f}ms")


def main():
    label = "Markdown"
    inputs = {}
    frames = {"source": {}, "submit": {}, "paint": {}}
    queue = stale = 0
    slices, full, reconciled = {}, {}, []
    for line in sys.stdin:
        if sample := re.search(r"md sample (\d+)", line):
            summary(label, inputs, frames, queue, stale, slices, reconciled)
            label = f"{sample[1]} KiB"
            inputs.clear()
            slices.clear()
            full.clear()
            reconciled.clear()
            for channel in frames.values():
                channel.clear()
            queue = stale = 0
            continue
        event = re.search(r"md (input|source|submit|paint) (\d+) (\d+)", line)
        if not event:
            continue
        kind, version, time = event.groups()
        if kind == "input":
            inputs[int(version)] = int(time)
            if match := re.search(r"queued=(\d+)", line):
                queue = max(queue, int(match[1]))
        elif int(version) in inputs:
            revision, stamp = int(version), int(time)
            frames[kind].setdefault(revision, stamp)
            # Idle reconciliation paints the same revision a second time.
            # Keep that cost separate from the first visible keystroke.
            if kind == "submit" and (size := re.search(r"bytes=(\d+) full=(true|false)", line)):
                if size[2] == "false":
                    slices[revision] = int(size[1])
                elif revision in slices:
                    full[revision] = stamp
            if kind == "paint" and revision in full:
                reconciled.append((stamp - full.pop(revision)) / 1000)
            if match := re.search(r"stale=(\d+)", line):
                stale = max(stale, int(match[1]))
    summary(label, inputs, frames, queue, stale, slices, reconciled)


if __name__ == "__main__":
    main()
