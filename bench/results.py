import csv
from pathlib import Path
failures=[]
for suite,n in [('power',36),('server',30),('ota',24),('network/campaign',88),('network/baseline',400),('network/outages',8)]:
    with (Path('field3')/suite/'results.csv').open() as f:
        rows=list(csv.DictReader(f))
    assert len(rows)==n
    keys=['cpp','rust']
    if suite.endswith('outages'):
        keys=['CC','RR','CR','RC']
    elif suite.startswith('network'):
        keys+=['cpp_first','rust_first']
    print(suite,n,{k:sum(row[k]=='pass' for row in rows) for k in keys})
    for r in rows:
        for k in keys:
            if r[k]!='pass':
                failures.append((suite,r.get('case',str(r)),k))
with open('known-failures.csv') as f:
    known=set(map(tuple,list(csv.reader(f))[1:]))
unexpected=set(failures)-known
if unexpected:raise SystemExit('New failures '+str(sorted(unexpected)))
if known-set(failures):print('Fixed cases',sorted(known-set(failures)))
print(len(failures),'known failures still observed')
