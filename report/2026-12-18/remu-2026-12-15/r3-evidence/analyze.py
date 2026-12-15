"""用 Python 标准库复核两份 R3 轨迹，计算同一采样时刻的误差并输出 SVG。"""

import csv
import math
import sys
from collections import Counter
from pathlib import Path


def point(row, name):
    return tuple(float(row[f'{axis}_{name}_m']) * 1000 for axis in 'xyz')


def rms(values):
    return math.sqrt(math.fsum(x * x for x in values) / len(values))


def verify(first, second):
    if first.read_bytes() != second.read_bytes():
        raise ValueError('两次轨迹并非逐字节一致')
    with first.open(newline='') as f:
        rows = list(csv.DictReader(f))
    baseline = Path(__file__).resolve().parent.parent / 'r2-evidence/run1.log'
    lines = baseline.read_text().splitlines()
    start = next(i for i, s in enumerate(lines) if s.startswith('tick,phase,'))
    reference = list(csv.DictReader(lines[start:]))
    assert len(rows) == len(reference) == 475
    for k, (row, ref) in enumerate(zip(rows, reference)):
        assert all(row[key] == v for key, v in ref.items()), f'偏离 R2 输入：tick {k}'
        assert all(math.isfinite(float(v)) for key, v in row.items()
                   if key not in ('phase', 'ik_status')), f'非有限数值：tick {k}'
        assert row['tick'] == row['issued_id'] == row['applied_id'] == str(k)
        assert row['phase'] == ('settle' if k < 125 else 'motion')
        t, end = float(row['t_sample_s']), float(row['t_end_s'])
        assert abs(t - k * 0.016) <= 1e-6 and abs(end - t - 8 * 0.002) <= 1e-6
        if k:
            prev = rows[k - 1]
            assert row['t_sample_s'] == prev['t_end_s']
            for j in range(1, 8):
                assert row[f'q_meas_before_{j}_rad'] == prev[f'q_meas_after_{j}_rad'], k
            assert point(row, 'meas_before') == point(prev, 'meas_after')
    return rows[125:]


def plot(path, times, positions, errors):
    ink, muted, grid = '#172941', '#50647a', '#dae3ed'
    blue, orange, teal = '#1958ac', '#c24c16', '#00856b'
    svg = ['<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="980">',
           '<rect width="100%" height="100%" fill="white"/>',
           '<g font-family="Source Han Sans SC, Noto Sans CJK SC, sans-serif">']

    def label(x, y, text, size=17, color=muted, anchor='start'):
        svg.append(f'<text x="{x}" y="{y}" fill="{color}" font-size="{size}" text-anchor="{anchor}">{text}</text>')

    def line(x, y, x2, y2, color=grid, width=1):
        svg.append(f'<path d="M{x} {y} L{x2} {y2}" stroke="{color}" stroke-width="{width}"/>')

    def dot(x, y, color):
        svg.append(f'<circle cx="{x}" cy="{y}" r="3.8" fill="white" stroke="{color}" stroke-width="2"/>')

    def tx(t):
        return 140 + (t - 2) / 5.6 * 1010

    label(50, 48, 'Panda 末端轨迹与跟踪误差', 30, ink)
    label(50, 83, 'Host + MuJoCo   /   世界坐标系   /   350 个运动样本   /   提交前采样')
    line(55, 120, 90, 120, blue, 3)
    label(103, 126, '参考位置', 18, ink)
    dot(255, 120, teal)
    label(271, 126, 'IK 指令位置（每 10 个样本标一点）', 18, ink)
    line(635, 120, 670, 120, orange, 3)
    label(685, 126, '仿真实测位置', 18, ink)
    label(1150, 126, '位置与误差单位：mm', 17, muted, 'end')

    for index, (title, ticks) in enumerate([('X', [400, 450, 500, 550, 600]),
                                           ('Y', [-160, -80, 0, 80, 160]),
                                           ('Z', [520, 560, 600, 640, 680]),
                                           ('误差', [0, 6, 12, 18, 24])]):
        bottom = 305 + index * 196

        def ty(v):
            return bottom - 144 * (v - ticks[0]) / (ticks[-1] - ticks[0])

        def curve(values, color):
            points = ' '.join(f'{tx(t):.2f},{ty(v):.2f}' for t, v in zip(times, values))
            svg.append(f'<polyline points="{points}" fill="none" stroke="{color}" stroke-width="2.8" stroke-linejoin="round"/>')

        label(41, bottom - 64, title, 20, ink, 'middle')
        for v in ticks:
            line(140, ty(v), 1150, ty(v))
            label(122, ty(v) + 6, v, 16, muted, 'end')
        for t in [2, 3, 4, 5, 6, 7, 7.6]:
            line(tx(t), bottom - 144, tx(t), bottom)
            if index == 3:
                label(tx(t), bottom + 30, t, 17, muted, 'middle')
        if index < 3:
            curve([p[index] for p in positions['ref']], blue)
            curve([p[index] for p in positions['meas_before']], orange)
            for t, p in zip(times[::10], positions['cmd'][::10]):
                dot(tx(t), ty(p[index]), teal)
        else:
            label(140, bottom - 162, f'跟踪误差   RMS {rms(errors):.3f} mm    /    峰值 {max(errors):.3f} mm', 18, ink)
            curve(errors, orange)
            peak = errors.index(max(errors))
            dot(tx(times[peak]), ty(errors[peak]), orange)
    label(645, 962, '仿真采样时间（s）', 18, ink, 'middle')
    path.write_text('\n'.join(svg + ['</g></svg>\n']))


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('请勿使用 -O 跳过检查')
    first, second, output = map(Path, sys.argv[1:])
    data = verify(first, second)
    times = [float(row['t_sample_s']) for row in data]
    positions = {name: [point(row, name) for row in data] for name in ('ref', 'cmd', 'meas_before')}
    print('两份 CSV 逐字节一致，时间、关节状态连续，参考与 R2 一致。')
    print('运动样本数：', len(data), 'IK 状态：', dict(Counter(row['ik_status'] for row in data)))
    for name, key in [('IK 残差', 'cmd'), ('跟踪误差', 'meas_before')]:
        distances = list(map(math.dist, positions['ref'], positions[key]))
        peak = distances.index(max(distances))
        print(f'{name}：RMS {rms(distances):.6f} mm，峰值 {distances[peak]:.6f} mm，'
              f'tick {data[peak]["tick"]}，t = {times[peak]:.3f} s')
        if key == 'meas_before':
            plot(output, times, positions, distances)
