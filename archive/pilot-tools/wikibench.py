from settings import *
b=Path('F:/AI/Wenlan')
template=Path('kb-audit-1216/wiki_local.rs').read_text("utf8").split('let task=format!(r#"')[1].split('"#);')[0].replace('/no_think','')
sources=[('Studio Issues',b/'studios/knowledge-v3/issue-history/events-0001.md'),('Speech Studio',p/'stress.rs'),('Dub Studio',Path('music-studios/dub-studio/crates/acpp-server/src/higgs.rs'))]
for j in range(2):
 for mode in random.Random(8+j).sample(['off','legacy','low','high','xhigh'],5):
  for i,(project,path) in enumerate(sources):
   t=path.read_text('utf8')[:14500];inp=template.format(project=project,name=path.name,why='',t=t)
   rec,ans=call(inp,mode,3200)
   try:d=json.loads(ans);facts=d['facts'];assert isinstance(facts,list);ok=[f for f in facts if 6<=len(f['quote'].strip())<=440 and t.count(f['quote'].strip())==1 and 8<=len(f['text'])<=380]
   except Exception:facts=[];ok=[]
   print(json.dumps(dict(j=j,i=i,mode=mode,claims=len(facts),verified=len(ok),valid=bool(facts) and len(ok)==len(facts),facts=ok,**rec),ensure_ascii=False),flush=True)
