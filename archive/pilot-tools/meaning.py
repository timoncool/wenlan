from verify_v3 import *
import os,subprocess,statistics
tests=__import__('local_fixtures').tests(globals())
env=dict(os.environ,WENLAN_DATA_DIR=str(b/'studios-giga'),WENLAN_HOME=str(b/'home'),HF_HOME=str(b/'models'))
env['PATH']=str(b/'bin')+';'+env['PATH']
def run():
 out=[]
 for q,checks in tests:
  p=subprocess.run([str(b/'bin/wenlan.exe'),'recall',q,'--all-spaces','-l','10'],capture_output=True,timeout=90,check=True,env=env)
  r=json.loads(p.stdout);hits=[row['content'] for row in r['results']]
  ranks=[next((i for i,t in enumerate(hits,1) if key in t.lower()),None) for key in checks]
  print(q[:18],ranks,r['took_ms'],flush=True)
  out.append(dict(q=q,ranks=ranks,keys=checks,hits=hits))
 (m/'meaning-results.json').write_text(json.dumps(out,ensure_ascii=False,indent=2),'utf8')
if __name__=='__main__':run()
