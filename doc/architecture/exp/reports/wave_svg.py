#!/usr/bin/env python3
"""Render a compact step-waveform SVG from `pulse value --json`.

The course VCDs name the clock `clk`, so `pulse plot` falls back to one
sample per time step and its vector-value labels overlap on narrow windows.
This helper keeps the same data but draws only the value changes, with one
row per signal and enough horizontal room for the hex labels.
"""

import argparse
import json
import subprocess
import sys

ROW_H = 42
LEFT = 150
TOP = 24
DEFAULT_W = 900


def esc(s):
    return (str(s).replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;"))


def samples(pulse, wave, scope, signals, at):
    cmd = [
        pulse, "value", "--wave", wave, "--scope", scope,
        "--signals", ",".join(signals), "--at", at, "--radix", "hex", "--json",
    ]
    return json.loads(subprocess.check_output(cmd, text=True))


def segments(data, signals):
    rows = data["samples"]
    times = [r["time"] for r in rows]
    out = {}
    for sig in signals:
        segs = []
        prev = None
        for i, row in enumerate(rows):
            value = row.get(sig)
            if i == 0 or value != prev:
                segs.append([i, value])
                prev = value
        out[sig] = segs
    return times, out


def is_bit(segs):
    return all(v in (0, 1, "0", "1") for _, v in segs)


def render(data, signals, out_path, width):
    times, segs = segments(data, signals)
    n = len(segs)
    plot_w = width - LEFT - 30
    height = TOP + n * ROW_H + 42
    t0, t1 = times[0], times[-1]
    span = max(1, t1 - t0)

    def x(t):
        return LEFT + (t - t0) / span * plot_w

    parts = [
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" '
        f'font-family="DejaVu Sans Mono, monospace">',
        f'<rect width="{width}" height="{height}" fill="#ffffff"/>',
    ]

    # time grid and labels
    for k in range(7):
        frac = k / 6
        gx = LEFT + frac * plot_w
        gt = t0 + frac * span
        parts.append(f'<line x1="{gx:.1f}" y1="{TOP - 8}" x2="{gx:.1f}" y2="{height - 34}" stroke="#e6e6e6"/>')
        parts.append(f'<text x="{gx:.1f}" y="{height - 18}" font-size="10" fill="#777" text-anchor="middle">{gt:.0f}</text>')

    for idx, sig in enumerate(signals):
        y = TOP + idx * ROW_H + ROW_H / 2
        parts.append(f'<text x="10" y="{y + 4:.1f}" font-size="12" fill="#222">{esc(sig)}</text>')
        parts.append(f'<line x1="{LEFT}" y1="{TOP + (idx + 1) * ROW_H - 6}" x2="{LEFT + plot_w}" '
                     f'y2="{TOP + (idx + 1) * ROW_H - 6}" stroke="#f0f0f0"/>')

        rows = segs[sig]
        bit = is_bit(rows)
        for j, (start, value) in enumerate(rows):
            end = rows[j + 1][0] if j + 1 < len(rows) else len(times) - 1
            x0 = x(times[start])
            x1 = x(times[end])
            if j + 1 < len(rows):
                x1 = x(times[end]) if end < len(times) else x0
            else:
                x1 = LEFT + plot_w
            if bit:
                high = y - 13
                low = y + 13
                v = int(value)
                yy = high if v else low
                parts.append(f'<line x1="{x0:.1f}" y1="{yy:.1f}" x2="{x1:.1f}" y2="{yy:.1f}" '
                             f'stroke="#1f4e79" stroke-width="1.8"/>')
                if j > 0:
                    prev = int(rows[j - 1][1])
                    py = high if prev else low
                    parts.append(f'<line x1="{x0:.1f}" y1="{py:.1f}" x2="{x0:.1f}" y2="{yy:.1f}" '
                                 f'stroke="#1f4e79" stroke-width="1.2"/>')
                if x1 - x0 > 12:
                    parts.append(f'<text x="{(x0 + x1) / 2:.1f}" y="{yy - 4:.1f}" font-size="9" '
                                 f'fill="#1f4e79" text-anchor="middle">{v}</text>')
            else:
                parts.append(f'<line x1="{x0:.1f}" y1="{y:.1f}" x2="{x1:.1f}" y2="{y:.1f}" '
                             f'stroke="#1f4e79" stroke-width="1.6"/>')
                # bus transition
                if j > 0:
                    parts.append(f'<line x1="{x0:.1f}" y1="{y - 9:.1f}" x2="{x0:.1f}" y2="{y + 9:.1f}" '
                                 f'stroke="#1f4e79" stroke-width="1.2"/>')
                text = str(value)
                tw = len(text) * 6.2
                if x1 - x0 > tw + 6:
                    parts.append(f'<text x="{(x0 + x1) / 2:.1f}" y="{y - 5:.1f}" font-size="10" '
                                 f'fill="#222" text-anchor="middle">{esc(text)}</text>')
                elif x1 - x0 > 20:
                    parts.append(f'<text x="{x0 + 3:.1f}" y="{y - 5:.1f}" font-size="9" '
                                 f'fill="#222">{esc(text)}</text>')

    parts.append("</svg>")
    with open(out_path, "w") as f:
        f.write("\n".join(parts))
    print(f"wrote {out_path} ({len(times)} samples, {n} signals)")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--pulse", default="target/release/pulse_cli")
    ap.add_argument("--wave", required=True)
    ap.add_argument("--scope", required=True)
    ap.add_argument("--signals", required=True)
    ap.add_argument("--at", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--width", type=int, default=DEFAULT_W)
    args = ap.parse_args()
    signals = args.signals.split(",")
    data = samples(args.pulse, args.wave, args.scope, signals, args.at)
    render(data, signals, args.out, args.width)


if __name__ == "__main__":
    main()
