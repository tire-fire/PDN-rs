"""Separate the compound checks from the independent case generators."""
import re
import topology, faults, endurance

def scenarios():
    for name,script in [*topology.cases(), *faults.cases()]:
        # Reboot every scored pair offline. Never infer a successful transfer
        # merely from an empty queue. Both sides must have an HTTP receipt.
        pairs=re.findall(r'^assert duel (\d+) (\d+)$',script,re.M)
        if pairs:
            script+='http offline\n'
            for a,b in pairs:
                script+=f'disconnect {a}\ndisconnect {b}\n'+endurance.reboot(a,b)
            script+='wait 3000\nhttp online\n'
            for pair in pairs:
                for k in pair:
                    script+=f'upload {k}\nsynced {k}\n'
        yield name,script
    yield from endurance.cases()
    for i in range(2):
        for state in (13,14):
            yield f'brownout-{state}-{i}',(
                'add bounty\nhttp offline\ncable 0 1\n'
                f'advance-to 0 {state} 12000\nwait 100\nbrownout {i}\n'
                'wait 900\ndisconnect 0\nwait 9000\nassert clean 0,1\nassert idle 0,1\n'
                +endurance.play(0)+'assert duel 0 1\n')
    for i in (0,1):
        # Unrelated pair stays in range during other pair's power loss.
        yield f'parallel-power-{i}',(
            'add bounty\nadd hunter\nadd bounty\ncable 0 1\ncable 2 3\n'
            f'wait 1300\npower {i}\nadvance-to 2 14 12000\nwait 200\nb 2\nwait 180\nb 3\n'
            'wait 2600\nassert duel 2 3\nexpect 2 wins 1\nassert clean 0,1\nassert idle 0,1\n')
