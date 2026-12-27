import concurrent.futures as cf, csv, gzip, subprocess as sp, os
from pathlib import Path
import extended
out=Path('campaign')
out.mkdir(exist_ok=True)
labels=['cpp','rust','cpp_first','rust_first']
cases=dict(extended.scenarios())
if os.getenv('BASE'):
    cases={p.stem:p.read_text() for p in Path('../../cli-src/fuzz/results').glob('*.pdn')}
    out=Path('baseline')
    out.mkdir(exist_ok=True)
for name,data in cases.items():
    (out/(name+'.pdn')).write_text(data)
def run(task):
    name,i=task
    data=cases[name]
    n=1+data.count('add ')
    mask=(['CC','RR','CR','RC'][i]*16)[:n]
    file=out/(name+'-'+labels[i]+'.txt.gz')
    if not os.getenv('RESUME') or not file.exists():
        p=sp.run(['build/stress',mask],input=data,text=True,capture_output=True,timeout=500)
        with gzip.open(file,'wt') as f:f.write(p.stdout+p.stderr+f'\nexit {p.returncode}\n')
    lines=gzip.open(file,'rt').read().splitlines()
    errors=[l for l in lines if l.startswith(('FAIL','TIMEOUT'))]
    stats=next((l for l in lines if l.startswith('faults ')),'')
    if lines[-1]!='exit 0' or not stats:errors.append('ERROR '+lines[-1])
    checks=sum(l.startswith(('PASS','FAIL')) for l in lines)
    if not checks:errors.append('ERROR no checks')
    res='error' if any(e.startswith('ERROR') for e in errors) else 'fail' if errors else 'pass'
    print(name,mask,res,len(errors),flush=True)
    return [name,labels[i],mask,res,checks,len(errors),stats,' | '.join(errors[:4])]
tasks=[(name,i) for name in sorted(cases,key=lambda k:-len(cases[k])) for i in range(4)]
with cf.ThreadPoolExecutor(7) as pool:
    results=list(pool.map(run,tasks))
with (out/'details.csv').open('w') as f:
    w=csv.writer(f);w.writerow(['case','config','devices','result','checks','failures','counters','first_issues']);w.writerows(results)
with (out/'results.csv').open('w') as f:
    w=csv.writer(f);w.writerow(['case',*labels])
    for name in sorted(cases):w.writerow([name]+[r[3] for r in results if r[0]==name])
