"""Every scripted exchange uses the same ordered faults and terminal oracle."""
import subprocess, csv
cases = [
# Last event repeats. 299 means HTTP 200 with a truncated protobuf.
("pin_valid","get","200:10","accepted"),
("pin_empty","get","204:10","retained"),
("pin_invalid","get","400:10","retained"),
("pin_unknown","get","404:10","retained"),
("pin_truncated","get","299:10","retained"),
("pin_503_persistent","get","503:10","retained"),
("pin_503_recovers","get","503:10 200:10","accepted"),
("pin_429_recovers","get","429:10 200:10","accepted"),
("pin_disconnect","get","0:10 200:10","accepted"),
("pin_two_disconnects","get","0:10 0:10 200:10","accepted"),
("pin_slow_3s","get","200:3000","accepted"),
("pin_late_10500ms","get","200:10500","retained"),
("pin_server_hangs","get","200:60000","retained"),
("upload_200","put","200:10","accepted"),
("upload_204","put","204:10","accepted"),
("upload_forbidden","put","403:10","retained"),
("upload_conflict","put","409:10","retained"),
("upload_503_persistent","put","503:10","retained"),
("upload_503_recovers","put","503:10 200:10","accepted"),
("upload_429_recovers","put","429:10 200:10","accepted"),
("upload_four_503","put","503:10 503:10 503:10 503:10 200:10","retained"),
("upload_three_503","put","503:10 503:10 503:10 200:10","accepted"),
("upload_disconnect","put","0:10 200:10","accepted"),
("upload_4_disconnects","put","0:10 0:10 0:10 0:10 200:10","accepted"),
("upload_9s","put","200:9000","accepted"),
("upload_after_timeout","put","200:12000","retained"),
("upload_server_hangs","put","200:60000","retained"),
("upload_503_then_hang","put","503:10 200:60000","retained"),
("upload_blackout_then_fast","put","200:60000 200:10","accepted"),
("pin_blackout_then_fast","get","200:60000 200:10","accepted"),
]
with open('results.csv','w') as f, open('traces.csv','w') as g:
 out=csv.writer(f); log=csv.writer(g)
 out.writerow(['case','cpp','rust','expectation','detail'])
 log.writerow(['case','implementation','script','outcome','attempts','time_ms'])
 for case,kind,script,want in cases:
  explanation={('get','accepted'):'Welcome with a validated profile',('get','retained'):'Return to PIN without login',('put','accepted'):'Clear the uploaded match after a 2xx',('put','retained'):'Sleep with the unacknowledged match pending'}[kind,want]
  verdicts=[];observations=[]
  for exe in ['cpp','rust']:
   actual,attempts,elapsed=subprocess.check_output(['build/'+exe,kind,*script.split()],timeout=5,text=True).strip().split()
   assert int(attempts)>0 and actual in ['accepted','retained','stuck']
   log.writerow([case,exe,script,actual,attempts,elapsed])
   verdicts.append('pass' if actual==want else 'fail')
   observations.append(f'{exe} {actual} / {attempts} attempts / {elapsed}ms')
  out.writerow([case,*verdicts,explanation,' | '.join(observations)])
  print(case,*verdicts,*observations)
