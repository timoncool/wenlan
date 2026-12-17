import numpy as np, json,sys
from pathlib import Path
d=Path('F:/AI/Wenlan/audit/giga-eval')
for name in ['RuBQRetrieval','NanoSciFact']:
 def read(a):return json.loads((d/(a+'-'+name+'.json')).read_text())
 a=read('q8_0')
 for variant in sys.argv[1:]:
  b=read(variant)
  assert set(a)==set(b)
  x,y=(np.array([m[i] for i in a]) for m in [a,b])
  delta=x-y
  rng=np.random.default_rng(470)
  ci=np.percentile(np.vstack([delta[rng.integers(0,len(x),(100,len(x)))].mean(1) for _ in range(100)]),[2.5,97.5],axis=0)
  print(name,'Q8 vs',variant,len(x),'hits',int(x[:,0].sum()),int(y[:,0].sum()),'ndcg',round(x[:,1].mean(),5),round(y[:,1].mean(),5),'only',sum(delta[:,0]>0),sum(delta[:,0]<0),'95% paired bootstrap CI',ci.round(5))
