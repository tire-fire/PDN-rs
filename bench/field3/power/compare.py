"""Generate one manifest, drive both storage engines, and check full exported records."""
import csv
import json
from pathlib import Path
import subprocess
import sys


def record(i):
    return dict(match_id=f'aaaaaaaa-aaaa-4aaa-8aaa-{i:012}', hunter='1000',
                bounty='2000', winner_is_hunter=True, hunter_time=100+i, bounty_time=500+i)


def cases():
    for n in [0, 1, 16, 254]:
        for cut in ['before', 'prepared', 'published', 'returned', 'payload-io', 'commit-io']:
            yield n, 'append', cut, 'once'
        if n < 254:
            for cut in ['prepared', 'published']:
                yield n, 'append', cut, 'replay'
    for n in [1, 16]:
        for cut in ['before', 'published', 'returned']:
            yield n, 'ack', cut, 'once'


def expected(n, op, fault, retry):
    initial = [record(i) for i in range(1, n+1)]
    visible = fault in ('published', 'returned')
    first = initial.copy()
    if visible:
        first = initial + [record(n+1)] if op == 'append' else []
    second = initial + [record(n+1)] if retry == 'replay' else first.copy()
    # Simulate an acknowledged full drain on both sides before continuing.
    if len(second) == 255:
        second = []
    second.append(record(999))
    if fault.endswith('-io'):
        outcome = {'error'}
    elif fault == 'returned':
        outcome = {'ok', 'void'} if op == 'ack' else {'ok'}
    else:
        outcome = {'cut'}
    return outcome, first, second


def run(lang, args, expected):
    proc = subprocess.run([Path(sys.argv[1])/lang, *map(str, args)], text=True,
                          capture_output=True, timeout=20, check=True)
    outcome, a, b = proc.stdout.splitlines()
    a, b = json.loads(a)['matches'], json.loads(b)['matches']
    want, pre, post = expected
    errors = []
    if outcome not in want:
        errors.append(f"returned {outcome}, expected {'/'.join(sorted(want))}")
    if a != pre:
        errors.append('first reboot export differs')
    if b != post:
        errors.append('duplicate ID after replay' if len(set(r['match_id'] for r in b)) < len(b)
                      else 'second reboot export differs')
    return ('fail' if errors else 'pass'), f'{lang} {outcome} {len(a)}->{len(b)}' + (
        f" ({'; '.join(errors)})" if errors else '')


with open('results.csv', 'w', newline='') as f:
    w = csv.writer(f)
    w.writerow(['case','cpp','rust','expectation','detail'])
    for args in cases():
        n, op, fault, retry = args
        oracle = expected(*args)
        cpp, rust = [run(lang, args, oracle) for lang in ('cpp', 'rust')]
        behavior = 'report write failure and retain prior queue' if fault.endswith('-io') else (
            'retain one copy after same-ID resubmission' if retry == 'replay'
            else 'recover exact pending records at each reboot')
        name = f'power-{op}-{fault}-{n}-{retry}'
        w.writerow([name, cpp[0], rust[0],
                    f'{behavior} ({len(oracle[1])} then {len(oracle[2])})', cpp[1]+'; '+rust[1]])
        print(name, cpp[0], rust[0])
