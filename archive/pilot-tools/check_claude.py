import sys,io
sys.path.insert(0,'F:/AI/Wenlan/audit')
import studios_import as a
from studios_import import *
def check(group,key,header,body):
 files=[];start=0
 while start<len(body):
  end=min(len(body),start+56000)
  if end<len(body):end=max(body.rfind('\n',start+38000,end)+1,end if '\n' not in body[start+38000:end] else 0)
  path=P(group)/(key+'-%04d.md'%(len(files)+1))
  data=(header+'\n\n'+body[start:end]+'\n').encode('utf8')
  files.append([str(path),len(data),digest(data)]);start=end
 return files
a.save=check
prior={x['path']:x for x in map(js.loads,(M/'history.jsonl').open('rb'))}
def task(name):
 if '#' in name and not P(name).exists():
  z,entry=name.split('#',1)
  with zipfile.ZipFile(z) as f, f.open(entry) as st:return parse((name,P('export')/entry,st))
 return scan(P(name))
if __name__=='__main__':
 from multiprocessing import Pool
 paths=set(map(str,(C/'projects').rglob('*.jsonl')))
 known={k for k in prior if '#' not in k}
 rows=[k for k,r in prior.items() if r['files'] and ('#' in k or k in paths)]+list(paths-known)
 print('total',len(paths),'extra',len(paths-known),'to check',len(rows),flush=True)
 bad=[];new=[];ok=0;messages=0
 with Pool(6) as pool:
  for r in pool.imap_unordered(task,rows,8):
   old=prior.get(r['path'])
   if not old:
    if r['files']:new.append(r['path'])
   elif any(r[k]!=old[k] for k in ['messages','files','edits']):bad.append(r['path'])
   else:ok+=1;messages+=r['messages']
 print('exact',ok,'messages',messages,'changes',len(bad),'new',len(new))
 P('kb-audit-1216/claude-check.json').write_bytes(js.dumps(dict(exact=ok,messages=messages,changes=bad,new=new,missing=[k for k in known-paths if prior[k]['files']])))
