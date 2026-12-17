import subprocess,orjson as j,os,time,re,concurrent.futures as cf,sys
from pathlib import Path as P
b=P('F:/AI/Wenlan/expanded');d=b/'metadata/github';d.mkdir(exist_ok=True,parents=True)
repos="art-studio pixoo-studio speech-studio YuE2-Studio MiniMax-Music3-Studio ACE-Step-Studio dub-studio Bulka dungeon-ultimate videosos studio-hub studio-hub-client music-studio-core audio.cpp game-dub drama-rs speech-studio-voice DotsTTS-Studio HiggsAudio-Studio".split()
def clean(t):
 if not isinstance(t,str):return t
 return re.sub(r'(?i)(?:\b(?:sk[-_]|oc_sk_|github_pat_|gh[pousr]_|xox[baprs]-|AIza|hf_)[\w-]{12,}|(?:bearer\s+|(?:password|passwd|api[_-]?key|access[_-]?token|secret|auth_token|private_key)\s*["\x27]?\s*[:=]\s*["\x27]?)[^\s"\x27,]{5,}|[a-z0-9_+/=-]{160,}|https?://[^\s?]+\?[^\s]*?(?:token|signature)=[^\s]+)','[redacted]',t)
def keep(x):
 z={k:clean(x[k]) for k in ('number','title','name','body','html_url','state','state_reason','created_at','updated_at','closed_at','published_at','tag_name','prerelease','draft','event','commit_id','issue_url','comments','merged_at','merge_commit_sha') if k in x}
 z['by']=(x.get('user') or x.get('author') or x.get('actor') or {}).get('login')
 if 'labels'in x:z['labels']=[v['name'] for v in x['labels']]
 if 'issue'in x:z['number']=x['issue']['number']
 if 'pull_request'in x:z['pr']=True;z['merged_at']=x['pull_request'].get('merged_at')
 if 'source'in x:
  y=x['source'].get('issue') or {};z['via']=y.get('html_url');z['merged_at']=y.get('pull_request',{}).get('merged_at')
 return z
def get(repo,what):
 p=d/repo/(what.split('?')[0].replace('/','-')+'.json');p.parent.mkdir(exist_ok=True)
 if p.exists():return j.loads(p.read_bytes())
 url='repos/timoncool/'+repo+'/'+what+('&' if '?' in what else '?')+'per_page=100'
 for retry in range(3):
  r=subprocess.run(['gh','api','--paginate','--slurp',url],capture_output=True,timeout=240)
  if not r.returncode:
   data=[keep(x) for page in j.loads(r.stdout) for x in page]
   p.write_bytes(j.dumps(data));return data
  time.sleep(3+retry*4)
 print('FAIL',repo,what,r.stderr.decode(errors='replace')[:110],flush=True);return []
def collect(repo):
 issues=get(repo,'issues?state=all'); rel=get(repo,'releases');com=get(repo,'issues/comments')
 real=[v for v in issues if not v.get('pr')]
 print(repo,len(real),len(rel),len(com),len(issues)-len(real),flush=True)
 return [(repo,"issues/%s/timeline"%i["number"]) for i in real]
if __name__=='__main__':
 with cf.ThreadPoolExecutor(3) as pool:
  jobs=sum(pool.map(collect,repos),[])
  print('timelines',len(jobs),flush=True)
  if len(jobs)<2100:
   for i,_ in enumerate(pool.map(lambda x:get(*x),jobs)):
    if i%50==0: print('done',i,flush=True)
