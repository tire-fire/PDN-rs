"""Generate identical input streams once per scenario. Model the common bootloader only after native selection."""
from pathlib import Path
import csv,struct,subprocess,sys
w=Path(sys.argv[1])
def image(day):
 data=bytearray(8192)
 data[0]=0xe9
 data[1]=1
 struct.pack_into('<II',data,28,256,0xabcd5432)
 data[112:120]=b'09:10:11'
 data[128:139]=f'Jun {day:02} 2026'.encode()
 data[176:208]=b'A'*32
 data[4096:4098]=b'\xe7\x02'
 return data
def pack(img,idx):
 return struct.pack('<B32sIH',16,b'A'*32,len(img),idx)+img[idx*1400:(idx+1)*1400]
def run(name,expect,order=range(6),day=11,fault='none',reset=16000,corrupt=False):
 ref=image(day)
 (w/'expected').write_bytes(ref)
 blob=bytearray(ref)
 if corrupt:blob[2400]^=1
 trace=bytearray()
 now=0
 for i in order:
  if i=='pause':now+=5100;trace.extend(f'{now} -2\n'.encode())
  elif i=='leave':trace.extend(f'{now} -1\n'.encode())
  else:
   frame=pack(blob,i)
   trace.extend(f'{now} {len(frame)}\n'.encode()+frame)
  now+=10
 results=[]
 observations=[]
 for lang in ['cpp','rust']:
  out=subprocess.check_output([w/lang,w/'expected',fault],input=trace,timeout=5)
  selected,erases,header,guard,confirmed=map(int,out.split())
  # An unconfirmed trial falls back on the next boot. A stall gets no further loop ticks.
  slot='prior' if not selected else ('candidate' if confirmed and confirmed<=reset else 'prior')
  if fault=='hang' and not guard:slot='stuck'
  ok={
   'reject before erase':not erases and not selected,
   'leave prior selected':not selected,
   'discard without bootable header':not selected and not header,
   'accept after exactly one erase':selected and erases==1 and slot=='candidate',
   'trial then rollback':selected and slot=='prior',
   'confirm and retain':selected and slot=='candidate',
   'suppress repeated refused image':not selected and erases==1,
  }[expect]
  results.append('pass' if ok else 'fail')
  observations.append(f'{lang}: selected={selected} erases={erases} header={header} next={slot} confirm_ms={confirmed if confirmed and confirmed<=reset else "-"}')
 rows.append([name,*results,expect,' | '.join(observations)])
rows=[]
run('ordered','confirm and retain')
run('reorder-duplicate','confirm and retain',[0,4,2,3,1,1,5])
run('late-join','confirm and retain',[4,5,0,1,2,3,4,5])
for n in range(1,6):run(f'cut-after-{n}-of-6','discard without bootable header',range(n))
run('pin-exit','discard without bootable header',[0,1,'leave',2,3,4,5])
run('stall-5100ms','discard without bootable header',[0,1,'pause',2,3,4,5])
run('resume-new-pass','confirm and retain',[0,1,'pause',0,1,2,3,4,5])
run('older-authorized','reject before erase',day=9)
run('same-build-time','reject before erase',day=10)
run('trial-receives-update','reject before erase',fault='pending')
run('untrusted-verdict','discard without bootable header',fault='reject')
run('corrupt-body','discard without bootable header',corrupt=True)
run('refused-image-repeated','suppress repeated refused image',list(range(6))*3,fault='reject')
run('selector-write-failure','leave prior selected',fault='select')
run('trial-crash-500ms','trial then rollback',reset=500)
run('trial-stall-4s','trial then rollback',fault='hang',reset=4000)
run('trial-power-cut-9999ms','trial then rollback',reset=9999)
run('trial-power-cut-12000ms','confirm and retain',reset=12000)
run('confirmation-write-failure','trial then rollback',fault='confirm')
run('trial-power-cut-15001ms','confirm and retain',reset=15001)
with open('results.csv','w',newline='') as f:
 writer=csv.writer(f);writer.writerow(['case','cpp','rust','expectation','detail']);writer.writerows(rows)
print('OTA',len(rows),'cpp',sum(r[1]=='pass' for r in rows),'rust',sum(r[2]=='pass' for r in rows))
