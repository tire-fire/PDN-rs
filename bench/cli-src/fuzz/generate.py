import random, pathlib, sys
P=pathlib.Path
out=P('fuzz')/(sys.argv[1] if len(sys.argv)>1 else 'results')
out.mkdir(exist_ok=True)
def check(n,k,v):return [f'expect {i} {k} {v}' for i in range(n)]
def gen(kind,seed):
 r=random.Random(seed)
 ms=lambda a,b:5*r.randint(a//5,b//5)
 wait=lambda a,b:f'wait {ms(a,b)}'
 pair=['add bounty']; link=['cable 0 1']
 if kind=='unplug':
  return pair+link+[wait(300,5550),'disconnect 0','wait 6000']+check(2,'links',0)+check(2,'state',8)+check(2,'queued',0)
 if kind=='support':
  p=['add hunter','add bounty','add bounty','duplicate on','cable 0 1','cable 1 2','cable 2 3',wait(550,1800),'b 0',wait(100,1600),'b 3','advance-to 1 14 8000',wait(80,250),'b 1',wait(100,350),'b 2','wait 600']
  return p+['expect 1 wins 1','expect 2 losses 1','expect 1 boost 15','expect 2 boost 15','expect 0 queued 0','expect 3 queued 0']
 if kind in ['cold','staged','isolate','bracket']:
  p=['add hunter']*3
  edges=[f'cable {i} {(i+1)%4}' for i in range(4)]
  if kind=='cold':
   r.shuffle(edges); p+=['reverse on',f'drop {r.randint(0,5)}',r.choice(['duplicate on','duplicate off'])]+edges
  else:
   p+=edges[:3]+[wait(500,2400),edges[3]]
   if kind=='staged':p+= [wait(0,200),'radio offline',wait(50,1000),'radio online']
   if kind=='isolate':p+= [wait(2500,5000),'disconnect 0',wait(200,3000),edges[0],edges[3]]
  order=list(range(4));r.shuffle(order)
  p+=['wait 6500']+check(4,'state',22)+[f'b {i}' for i in order]+['wait 1500']+check(4,'state',23)
  if kind=='bracket':p+=[wait(2700,4500),'radio offline',wait(50,1200),'radio online']
  return p+['play 60000']+check(4,'state',26)+check(4,'winner',0)
 p=pair
 if kind=='loss':p+=['duplicate on',f'drop {r.randint(1,8)}']
 if kind=='blackout':p+=['radio offline']
 p+=link
 if kind=='blackout':p+=[wait(200,2900),'radio online']
 p+=['advance-to 0 14 12000',wait(80,325)]
 a=r.randrange(2);b=1-a
 if kind=='draw':p+=['radio offline',f'b {a}',wait(25,600),'radio online',wait(20,100),f'b {b}']
 else:p+=[f'b {a}',wait(90,380),f'b {b}']
 p+=['wait 2000',f'expect {a} wins 1',f'expect {b} losses 1']+check(2,'queued',1)
 if kind=='recovery':p+=['http offline','disconnect 0',wait(10500,19000)]+check(2,'queued',1)+['reboot 0','reboot 1']+check(2,'queued',1)+['http online','upload 0','upload 1']+check(2,'queued',0)
 return p
kinds='cold staged isolate bracket loss blackout draw unplug support recovery'.split()
for i,kind in enumerate(kinds):
    for j in range(40):
        seed=47000+i*100+j
        (out/f'{kind}-{seed}.pdn').write_text('\n'.join(gen(kind,seed))+'\n')
