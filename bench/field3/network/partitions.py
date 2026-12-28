"""Additional asymmetric outages after the handshake. No campaign scoring changes."""
from pathlib import Path
import subprocess, csv
p=Path('outages')
p.mkdir(exist_ok=True)
with (p/'results.csv').open('w') as out:
 w=csv.writer(out)
 w.writerow(['source','destination','first','hold_ms','CC','RR','CR','RC'])
 for source in (0,1):
    for hold in (350,3100):
        for first in (0,1):
            data=(f'add bounty\ncable 0 1\nadvance-to 0 14 10000\nwait 120\nedge {source} {1-source} 100\n'
                  f'b {first}\nwait 200\nb {1-first}\nwait {hold}\nedge {source} {1-source} 0\n')
            if hold==350:
                data+=f'wait 1800\nassert duel 0 1\nexpect {first} wins 1\n'
            else:
                data+='assert clean 0,1\n'
            name=f'{source}-{hold}-{first}'
            (p/(name+'.pdn')).write_text(data)
            row=[source,1-source,first,hold]
            for mask in ('CC','RR','CR','RC'):
                run=subprocess.run(['build/stress',mask],input=data,text=True,capture_output=True,check=True)
                (p/(name+'-'+mask+'.txt')).write_text(run.stdout)
                assert 'assert' in run.stdout
                row.append('fail' if 'FAIL' in run.stdout or 'TIMEOUT' in run.stdout else 'pass')
            w.writerow(row)
