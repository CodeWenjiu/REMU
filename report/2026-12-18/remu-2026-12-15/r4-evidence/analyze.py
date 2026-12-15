"""复核 R4 指令回放，在原采样时刻比较末端跟踪误差。"""

import csv
import math
import struct
import sys
from pathlib import Path


N, START, DT = 475, 125, 8 * 0.002
IDS = ('tick', 'waypoint_id', 'issued_id', 'applied_id')


def joints(name):
    return tuple(f'q_{name}_{i}_rad' for i in range(1, 8))


def xyz(name):
    return tuple(f'{axis}_{name}_m' for axis in 'xyz')


REF = xyz('ref')
MEASURED = xyz('meas_before')
BEFORE = joints('meas_before') + MEASURED
AFTER = joints('meas_after') + xyz('meas_after')
CMD = joints('cmd') + ('gripper_ctrl',)
CTRL = joints('applied') + ('gripper_applied_ctrl',)


def check(ok, message):
    if not ok:
        raise ValueError(message)


def read(path, replay):
    fields = IDS + ('t_sample_s', 't_end_s') + REF + CMD + BEFORE + AFTER
    if replay:
        fields += ('t_issue_s', 't_apply_s') + CTRL
    with path.open(encoding='utf-8-sig', newline='') as f:
        reader = csv.DictReader(f, strict=True)
        header = reader.fieldnames or []
        missing = set(fields + ('phase',)) - set(header)
        check(not missing, f'{path} 缺列：{sorted(missing)}')
        check(len(header) == len(set(header)), f'{path} 列名重复')
        rows = list(reader)
    check(len(rows) == N, f'{path} 应有 {N} 个周期，实际 {len(rows)}')
    for k, row in enumerate(rows):
        where = f'{path} 周期 {k}'
        check(None not in row and None not in row.values(), f'{where} 列数不符')
        for key in fields:
            try:
                value = (int if key in IDS else float)(row[key])
            except ValueError:
                raise ValueError(f'{where} {key} 数值无效：{row[key]!r}') from None
            check(math.isfinite(value), f'{where} {key} 不是有限数')
            row[key] = value
    return rows


def f32(value):
    return struct.unpack('<f', struct.pack('<f', value))[0]


def verify(name, rows, base, lag):
    for k, (row, ref) in enumerate(zip(rows, base)):
        where = f'{name} 周期 {k}'

        def expect(key, expected, tol=0):
            check(abs(row[key] - expected) <= tol,
                  f'{where} {key}：实为 {row[key]}，应为 {expected}')

        expect('tick', k)
        expect('issued_id', k)
        expect('applied_id', k - lag)
        check(row['phase'] == ('settle' if k < START else 'motion'), f'{where} 阶段错误')
        t = row['t_sample_s']
        expect('t_sample_s', k * DT, 1e-6)
        expect('t_end_s', (k + 1) * DT, 1e-6)
        expect('t_end_s', t + DT, 1e-6)
        if k:
            prev = rows[k - 1]
            expect('t_sample_s', prev['t_end_s'], 1e-6)
            for before, after in zip(BEFORE, AFTER):
                expect(before, prev[after])
        if rows is base:
            continue
        for key in ('t_sample_s', 't_end_s'):
            expect(key, ref[key], 1e-6)
        for key in ('waypoint_id',) + REF + CMD:
            expect(key, ref[key])
        if not lag or not k:
            for key in BEFORE + (AFTER if not lag else ()):
                expect(key, ref[key])
        expect('t_issue_s', t, 1e-6)
        expect('t_apply_s', t, 1e-6)
        if k >= lag:
            expect('t_apply_s', rows[k - lag]['t_issue_s'] + lag * DT, 1e-6)
        source = base[max(0, k - lag)]  # 初始保持用 HOME 指令，不是复位关节读数。
        for ctrl, cmd in zip(CTRL, CMD):
            check(f32(row[ctrl]) == f32(source[cmd]),
                  f'{where} {ctrl} 回读 {row[ctrl]}，应为 {source[cmd]}')


def transition(base, zero, delay):
    k = START
    j = max(range(7), key=lambda i: abs(base[k][CMD[i]] - base[k - 1][CMD[i]]))
    key = CTRL[j]
    old, new = delay[k][key], delay[k + 1][key]
    check(f32(old) != f32(new), '指令 125 未改变关节目标')
    print(f'指令 125：{delay[k]["t_issue_s"]:.3f} s 发出，零延迟于 {zero[k]["t_apply_s"]:.3f} s 生效；'
          f'延迟组此时仍保持指令 124，至 {delay[k + 1]["t_apply_s"]:.3f} s 生效。'
          f'关节 {j + 1} 回读：{old:.9g} → {new:.9g} rad。')


def point(row, keys):
    return tuple(row[key] * 1000 for key in keys)


def measure(name, rows, refs, times):
    errors = [math.dist(ref, point(row, MEASURED)) for ref, row in zip(refs, rows[START:])]
    rms = math.sqrt(math.fsum(e * e for e in errors) / len(errors))
    check(math.isfinite(rms), f'{name} 误差非有限')
    peak = max(errors)
    i = errors.index(peak)
    print(f'{name}：RMS {rms:.6f} mm，峰值 {peak:.6f} mm（周期 {i + START}，{times[i]:.3f} s）')
    return errors, rms, peak


def plot(path, times, results, summary):
    ink, muted, blue, orange = '#172941', '#50647a', '#1958ac', '#c24c16'
    svg = ['<svg xmlns="http://www.w3.org/2000/svg" width="1120" height="600" viewBox="0 0 1120 600">',
           '<rect width="100%" height="100%" fill="white"/>',
           '<g font-family="Source Han Sans SC, Noto Sans CJK SC, sans-serif">']

    def label(x, y, text, size=17, color=muted, anchor='start'):
        svg.append(f'<text x="{x}" y="{y}" fill="{color}" font-size="{size}" text-anchor="{anchor}">{text}</text>')

    def tx(t):
        return 80 + (t - 2) / 5.6 * 990

    step = max(1, math.ceil(max(peak for _, _, peak in results.values()) / 5))

    def ty(v):
        return 510 - 64 * v / step

    label(48, 46, 'Panda 末端跟踪误差：指令延迟对比', 29, ink)
    label(48, 81, 'Host + MuJoCo   /   位置伺服开环指令回放   /   350 个运动样本   /   步进前同刻比较，不平移曲线')
    label(48, 164, '三维误差（mm）', 17, ink)
    label(1070, 164, summary, 17, muted, 'end')
    for i in range(6):
        y = ty(i * step)
        svg.append(f'<path d="M80 {y} H1070" stroke="#dae3ed"/>')
        label(65, y + 6, i * step, 16, muted, 'end')
    for t in (2, 3, 4, 5, 6, 7, 7.6):
        svg.append(f'<path d="M{tx(t)} 190 V510" stroke="#dae3ed"/>')
        label(tx(t), 538, t, 16, muted, 'middle')
    styles = [(50, blue, 'none'), (560, orange, '8 5')]
    for (name, (values, rms, peak)), (x, color, dash) in zip(results.items(), styles):
        title = f'{name}   RMS {rms:.3f} mm   峰值 {peak:.3f} mm'
        style = f'fill="none" stroke="{color}" stroke-width="2.8" stroke-dasharray="{dash}"'
        svg.append(f'<path d="M{x} 117 h40" {style}/>')
        label(x + 54, 123, title, 18, color)
        points = ' '.join(f'{tx(t):.2f},{ty(v):.2f}' for t, v in zip(times, values))
        svg.append(f'<polyline points="{points}" {style} stroke-linejoin="round"/>')
    label(575, 578, '仿真采样时间（s）', 18, ink, 'middle')
    path.write_text('\n'.join(svg + ['</g></svg>\n']), encoding='utf-8')


if __name__ == '__main__':
    if len(sys.argv) != 5:
        sys.exit('用法：python3 analyze.py <R3.csv> <zero.csv> <delay.csv> <out.svg>')
    try:
        r3, a, b, output = map(Path, sys.argv[1:])
        base, zero, delay = read(r3, False), read(a, True), read(b, True)
        check(not output.exists() or not any(output.samefile(p) for p in (r3, a, b)), '输出不能覆盖输入')
        verify('R3', base, base, 0)
        verify('零延迟', zero, base, 0)
        verify('延迟一周期', delay, base, 1)
        refs = [point(row, REF) for row in base[START:]]
        check(len(set(refs)) > 1, '运动窗口内参考位置未变化')
        transition(base, zero, delay)
        print('三组各 475 个周期，时钟（容差 1 µs）、输入、状态连续性及零延迟复现检查通过。')
        print('关节与夹爪回读按 f32 核对，无提前生效；延迟组从 −1（HOME）保持开始，末条指令 474 未生效。')
        times = [row['t_sample_s'] for row in base[START:]]
        print('步进前跟踪误差：周期 125–474，350 个同刻样本，不平移时间。')
        runs = {'零延迟': zero, '延迟一周期（16 ms）': delay}
        results = {name: measure(name, rows, refs, times) for name, rows in runs.items()}
        (_, r0, p0), (_, r1, p1) = results.values()
        dr, dp = r1 - r0, p1 - p0
        delta = f'延迟组 − 零延迟组：RMS {dr:+.6f} mm，峰值 {dp:+.6f} mm'
        print(delta)
        plot(output, times, results, delta)
    except (OSError, ValueError, OverflowError, csv.Error) as exc:
        sys.exit(f'分析失败：{exc}')
