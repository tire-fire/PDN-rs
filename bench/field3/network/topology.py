"""Deterministic fixtures for the PDN network broker. Index 0 is always a hunter.

Use one fresh process per yielded script. Assertions encode expected behavior
independently of the stock CLI outcome. A chain counts both challengers.
"""
def script(lines):
    return '\n'.join(lines) + '\n'


def ids(players):
    return ','.join(map(str, players))


def posse(n, crowded=False, simultaneous=False):
    # Supporters plug their primary into the next player's auxiliary.
    # Hunters primary=OUT, bounties primary=IN. The central cable joins primaries.
    a, b = n // 2 - 1, n // 2
    helpers = [k for k in range(n) if k not in (a, b)]
    lines = ['add hunter'] * a + ['add bounty'] * (n - b)
    lines += [f'cable {i} {i+1}' for i in range(a)]
    if simultaneous:
        lines.append(f'cable {a} {b}')
    lines += [f'cable {i+1} {i}' for i in range(b, n-1)]
    if not simultaneous:
        lines += ['wait 2200', f'cable {a} {b}']
    lines.append('wait 1900')
    lines += [f'expect {i} state 21' for i in helpers]
    for i in helpers:
        lines.append(f'b {i}')
        if not crowded:
            lines.append('wait 75')
    lines += [f'advance-to {a} 14 8500', 'wait 350', f'b {a}', 'wait 250',
              f'b {b}', 'wait 600', f'assert duel {a} {b}', f'expect {a} wins 1',
              f'expect {a} boost {15*a}', f'expect {b} boost {15*(n-b-1)}',
              f'assert clean {ids(helpers)}']
    return script(lines)


def ring(n):
    # The championship is sequential. Give each of n-1 matches 15 seconds.
    lines = ['add hunter'] * (n - 1)
    lines += [f'cable {i} {i+1}' for i in range(n-1)]
    lines += ['wait 3000', f'cable {n-1} 0', 'wait 8000']
    lines += [f'expect {i} state 22' for i in range(n)]
    lines += [f'b {i}' for i in range(n)]
    lines += ['wait 1500', *[f'expect {i} state 23' for i in range(n)],
              f'play {15000*n}', f'assert ring {ids(range(n))}']
    return script(lines)


def parallel(pairs):
    # Alternating winners detect cross-match result contamination, including
    # when adjacent groups use the same two device roles in a crowded room.
    lines = ['add bounty' if i % 2 else 'add hunter' for i in range(1, pairs*2)]
    lines += [f'cable {i} {i+1}' for i in range(0, pairs*2, 2)]
    lines += ['wait 6600', *[f'expect {i} state 14' for i in range(pairs*2)]]
    winners = [2*i + i%2 for i in range(pairs)]
    lines += [f'b {i}' for i in winners] + ['wait 300']
    lines += [f'b {i^1}' for i in winners] + ['wait 800']
    for i in winners:
        lines += [f'assert duel {i} {i^1}', f'expect {i} wins 1', f'expect {i^1} losses 1']
    return script(lines)


def cases():
    for n in (6, 8, 10, 12, 14, 16, 32):
        yield f'posse-{n:02d}', posse(n)
    for n in (6, 8, 16):
        yield f'posse-cold-{n:02d}', posse(n, simultaneous=True)
    yield 'posse-rapid-08', posse(8, crowded=True)
    for n in (5, 8, 12, 16, 32):
        yield f'ring-{n:02d}', ring(n)
    for pairs in (2, 4, 16):
        yield f'parallel-{pairs:02d}-duels', parallel(pairs)

    start = ['add bounty', 'cable 0 1', 'wait 750', 'expect 0 state 13']
    draw = ['advance-to 0 14 8500', 'wait 150']
    finish = ['b 0', 'wait 220', 'b 1', 'wait 900', 'assert duel 0 1', 'expect 0 wins 1']
    # Two early presses cost 150 ms, outweighing a physical lead of 80 ms.
    yield 'human-early-penalty', script(start + ['b 0', 'wait 160', 'b 0'] + draw +
                                        ['b 0', 'wait 75', 'b 1', 'wait 900',
                                         'assert duel 0 1', 'expect 1 wins 1'])
    yield 'human-accidental-repeat', script(start + draw + ['b 0'] * 4 + ['wait 180'] +
                                            ['b 1'] * 4 + ['wait 900', 'assert duel 0 1',
                                                           'expect 0 wins 1'])
    yield 'human-no-draw', script(start + draw + ['wait 4500', 'disconnect 0', 'wait 6000',
                                                 'assert clean 0,1', 'assert idle 0,1'])
    yield 'human-no-response', script(start + draw + ['b 1', 'wait 3200', 'assert duel 0 1',
                                                      'expect 1 wins 1'])
    yield 'human-abandon-rechallenge', script(start + ['disconnect 0', 'wait 6000',
                                                       'assert clean 0,1', 'assert idle 0,1',
                                                       'cable 0 1'] + draw + finish)
    yield 'human-impatient-replug', script(start + ['disconnect 0', 'wait 120', 'cable 0 1',
                                                    'wait 200', 'disconnect 0', 'wait 180',
                                                    'cable 0 1'] + draw + finish)

    # A hunter supporter joins or leaves an ongoing countdown. No points or
    # pending upload belong to the onlooker. The challengers must still finish.
    for join in (True, False):
        lines = ['add bounty', 'add hunter']
        if not join:
            lines += ['cable 2 0', 'wait 1800']
        lines += ['cable 0 1', 'wait 1200', 'expect 0 state 13',
                  'cable 2 0' if join else 'disconnect 2', 'wait 1500']
        if join:
            lines += ['expect 2 state 21', 'b 2']
        lines += draw + finish + ['assert clean 2']
        if not join:
            lines += ['assert idle 2']
        yield 'topology-supporter-' + ('joins' if join else 'leaves'), script(lines)
