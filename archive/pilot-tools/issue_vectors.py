from expand_local import *
import numpy as np,requests
cards=j.loads((meta/'issue-cards.json').read_bytes())
root=b.parent
key=(root/'studios-giga/giga.key').read_text().strip()
alias=j.loads((root/'cuda/giga.json').read_bytes())['sha']
http=requests.Session();http.trust_env=False
def enc(xs):
 v=[]
 for i in range(0,len(xs),24):
  r=http.post('http://127.0.0.1:18547/v1/embeddings',json={'model':alias,'input':xs[i:i+24],'encoding_format':'float'},headers={'Authorization':'Bearer '+key},allow_redirects=False,timeout=45)
  r.raise_for_status();data=r.json()
  assert data['model']==alias
  v.extend([r['embedding'] for r in sorted(data['data'],key=lambda x:x['index'])])
 a=np.array(v,dtype='f');assert a.shape==(len(xs),1024)
 return a/np.linalg.norm(a,axis=1,keepdims=True)
def cleanbody(body):
 return re.sub('https?://\\S+|[#*_]+|(?i:what happened|steps to reproduce|expected behavior|actual behavior|describe the bug|system info|version of the studio)',' ',body).strip()[:420]
def title(r):return re.sub(r'(?i)^\s*\[(?:bug|feature|enhancement|question)\]\s*','',r['title'])[:250] or r['title']
cache=meta/'similarity.npy'
if not cache.exists():
 t=enc([title(r) for r in cards]);a=enc([title(r)+'\n'+cleanbody(r['text']) for r in cards])
 np.save(cache,(t@t.T)*.55+(a@a.T)*.45)
mat=np.load(cache)
pairs=sorted([(float(mat[i,k]),i,k) for i,r in enumerate(cards) for k in range(i) if cards[k]['repo']==r['repo']],reverse=True)
for cut in [.90,.85,.80,.75,.70,.65]:print(cut,sum(sc>=cut for sc,i,k in pairs))
for sc,i,k in pairs[:20]:
 print(round(sc,3),cards[i]['repo'],cards[i]['id'],title(cards[i])[:43],cards[k]['id'],title(cards[k])[:43])
