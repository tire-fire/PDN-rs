"""Check the identity of every scenario before counting passes."""
import csv
from collections import Counter
from pathlib import Path

COUNTS = {'power': 36, 'server': 30, 'ota': 24, 'network/campaign': 88,
          'network/baseline': 400, 'network/outages': 8}


def manifest():
    cases = {suite: [] for suite in COUNTS}
    with open('cases.csv') as f:
        for row in csv.DictReader(f):
            cases[row['suite']].append(row['case'])
    groups = 'cold staged isolate bracket loss blackout draw unplug support recovery'.split()
    cases['network/baseline'] = [
        f'{kind}-{47000 + 100 * i + j}' for i, kind in enumerate(groups) for j in range(40)
    ]
    cases['network/outages'] = [
        f'{src}-{1-src}-{first}-{hold}'
        for src in (0, 1) for first in (0, 1) for hold in (350, 3100)
    ]
    for suite, names in cases.items():
        if len(names) != len(set(names)) or len(names) != COUNTS[suite]:
            raise ValueError(f'Invalid scenario manifest for {suite}')
    return cases


def validate(suite, expected, rows):
    def name(row):
        if suite == 'network/outages':
            return '-'.join(row[k] for k in ('source', 'destination', 'first', 'hold_ms'))
        return row['case']

    actual = Counter(map(name, rows))
    wanted = Counter(expected)
    if actual != wanted:
        raise ValueError(f'{suite}: missing {wanted - actual}, extra {actual - wanted}')
    keys = ['cpp', 'rust']
    if suite == 'network/outages':
        keys = ['CC', 'RR', 'CR', 'RC']
    elif suite.startswith('network'):
        keys += ['cpp_first', 'rust_first']
    print(suite, len(rows), {k: sum(row[k] == 'pass' for row in rows) for k in keys})
    return {(suite, name(row), k) for row in rows for k in keys if row[k] != 'pass'}


def main():
    failures = set()
    for suite, expected in manifest().items():
        with (Path('field3') / suite / 'results.csv').open() as f:
            failures.update(validate(suite, expected, list(csv.DictReader(f))))
    with open('known-failures.csv') as f:
        known = set(map(tuple, list(csv.reader(f))[1:]))
    if failures - known:
        raise SystemExit('New failures ' + str(sorted(failures - known)))
    if known - failures:
        print('Fixed cases', sorted(known - failures))
    print(len(failures), 'known failures still observed')


if __name__ == '__main__':
    main()
