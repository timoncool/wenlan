from check_claude import *
r=js.loads(P('kb-audit-1216/claude-check.json').read_bytes())
def compare(group,key,header,body):
 files=check(group,key,header,body)
 old=''.join((S/p).read_bytes().decode().split('\n\n',1)[1][:-1] for p,_,_ in files)
 assert old==body
 return files
a.save=compare
for k in r['changes']:
 assert task(k)['messages']==prior[k]['messages']
r.update(verified_bodies=r['exact']+len(r['changes']),total_messages=r['messages']+sum(prior[k]['messages'] for k in r['changes']))
print(r['verified_bodies'],r['total_messages'])
P('kb-audit-1216/claude-final.json').write_bytes(js.dumps(r))
