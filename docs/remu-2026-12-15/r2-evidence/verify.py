"""核对两次内置 Panda 路径回放。参数为两份原始日志。"""

import csv
import json
import math
import sys
from pathlib import Path


def app_output(path):
    lines = Path(path).read_text().splitlines()
    return lines[lines.index('robot_arm: Menagerie Panda (nu=8, nq=9)'):]


first, second = map(app_output, sys.argv[1:])
assert first == second, '两次应用输出不一致（已排除构建日志）'
for prefix in ('initial commits=0 time_s=0', 'settled commits=125 time_s=2'):
    line = next(line for line in first if line.startswith(prefix + ' qpos_rad='))
    q = json.loads(line.split('qpos_rad=')[1])
    assert len(q) == 7 and all(map(math.isfinite, q)), line

source = Path(__file__).resolve().parents[3] / 'remu_app/bins/robot_arm/waypoints.csv'
with source.open() as file:
    points = list(csv.reader(line for line in file if not line.startswith('#')))[1:]
assert len(points) == 4
header = next(i for i, line in enumerate(first) if line.startswith('tick,phase,'))
rows = list(csv.reader(first[header + 1:]))
assert len(rows) == 475
ids, refs = [], []
for k, (tick, phase, waypoint, start, end, x, y, z) in enumerate(rows):
    assert int(tick) == k and phase == ('settle' if k < 125 else 'motion'), k
    assert abs(float(start) - k * 0.016) <= 1e-6, k
    assert abs(float(end) - (k + 1) * 0.016) <= 1e-6, k
    ids.append(int(waypoint))
    refs.append((float(x), float(y), float(z)))
assert ids[:125] == [0] * 125 and len(set(refs[:125])) == 1
assert ids[125:] == sorted(ids[125:]) and set(ids[125:]) == {1, 2, 3, 4}
for i, (waypoint, *xyz) in enumerate(points, 1):
    assert int(waypoint) == i
    goal = tuple(map(float, xyz))
    reached = next(k for k in range(125, 475) if ids[k] == i and refs[k] == goal)
    print(f'路径点 {i}：参考坐标首次到达于 tick {reached}')
length = sum(math.dist(a, b) for a, b in zip(refs, refs[1:]))
assert math.isfinite(length) and length > 0
print(f'通过：两次应用输出完全一致，125 + 350 个周期，参考路径长 {length:.6f} m。')
