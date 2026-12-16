from collections import Counter, defaultdict
from hashlib import sha256
from pathlib import Path
import json
import sys

OUT = Path("build/control")


def branch(inst):
    opcode, rd, rs = inst & 127, inst >> 7 & 31, inst >> 15 & 31
    if opcode == 0x63:
        return "conditional"
    if opcode not in (0x67, 0x6f):
        raise ValueError(f"redirect at non-branch {inst:08x}")
    push = rd in (1, 5)
    pop = opcode == 0x67 and rs in (1, 5) and rd != rs
    if pop:
        return "coroutine" if push else "return"
    if push:
        return "call"
    return "jalr" if opcode == 0x67 else "jal"


def stats(values):
    return dict(count=len(values), minimum=min(values), maximum=max(values), total=sum(values),
                histogram=Counter(v.bit_length() - 1 for v in values), cycles=values)


def analyze(name):
    path = OUT / name
    steps = [list(map(int, row.split()[1:])) for row in (path / "run.log").read_text().splitlines()
             if row.startswith("step ")]
    if [row[0] for row in steps] != list(range(8)):
        raise ValueError(f"{name} incomplete run")
    trace = (path / "commit.txt").read_bytes()
    expected = (OUT / "expected.txt").read_bytes()
    if len(expected.splitlines()) != 56 or (path / "outputs.txt").read_bytes() != expected:
        raise ValueError(f"{name} numeric mismatch")
    execute = iter((path / "execute.txt").read_text().splitlines())
    pc = 0x80000000
    previous = None
    losses = defaultdict(list)
    counts = Counter()
    for row in trace.splitlines():
        for issued in execute:
            cycle, address, miss, inst = issued.split()
            if int(address, 16) == pc:
                break
        else:
            raise ValueError(f"{name} missing execute for {pc:08x}")
        cycle, inst = int(cycle), int(inst, 16)
        if previous:
            kind, last = previous
            losses[kind].append(cycle - last - 1)
        previous = (branch(inst), cycle) if int(miss) else None
        opcode = inst & 127
        if inst & 3 != 3:
            raise ValueError(f"compressed encoding at {pc:08x}")
        if opcode in (7, 39, 67, 71, 75, 79, 83):
            counts['F'] += 1
        elif opcode == 51 and inst >> 25 == 1:
            counts['M'] += 1
        else:
            counts['other'] += 1
        pc = int(row.split()[0], 16)
    if bool(counts['F']) != (name == 'f'):
        raise ValueError(f"{name} unexpected ISA mix {counts}")
    return dict(sha256=sha256(trace).hexdigest(), instructions=counts,
                foc=stats([v[-1] for v in steps[1:4]]), contact=stats([v[-1] for v in steps[5:]]),
                redirects={k: dict(misses=len(v), lost=sum(v)) for k, v in losses.items()})


if __name__ == '__main__':
    runs = {name: analyze(name) for name in sys.argv[1:]}
    if not runs or len({r['sha256'] for n, r in runs.items() if n != 'f'}) > 1:
        raise ValueError('retirement mismatch or no runs')
    for name, run in runs.items():
        print(name, run['instructions'], run['foc']['total'], run['contact']['total'], run['redirects'])
    (OUT / 'summary.json').write_text(json.dumps(runs, indent=2) + chr(10))
