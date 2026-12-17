from pathlib import Path as P
import json,hashlib,re,orjson
b=P('F:/AI/Wenlan');s=b/'studios';w=json.loads((b/'audit/work.json').read_text('utf8'));root=P('music-studios').resolve()
out=P(__file__).parent/'studio-test';out.mkdir(exist_ok=True)
sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
serena=json.loads((P(__file__).parent/'verified.json').read_text('utf8'))
rows=[];md=['# Студии: контроль поиска','Эталоны зафиксированы независимо от выдачи Wenlan. Номера строк с единицы. Историческая переписка не доказывает текущее поведение кода. Для вопросов с несколькими источниками оценивается и полнота.']
for num,line in enumerate((P(__file__).parent/'questions.txt').read_text('utf8').splitlines(),1):
 spec,kind,q,answer,anchor=line.split('|');refs=[]
 for item in spec.split(';'):
  ix,key=item.split(':',1)
  if ix.startswith('D'):
   pref,part=ix[1:].split('-')
   [p]=(s/'dialogs').glob(pref+'*-'+part+'.md')
   [src]=(P.home()/'.claude/projects').glob('*/'+p.name[:36]+'.jsonl')
   with src.open('rb') as f:
    n=next((n for n,l in enumerate(f,1) if key in str(orjson.loads(l).get('message',{}).get('content',''))),None)
   assert n,(num,key)
   how='Claude Code JSONL'
  else:
   if ix=='C':
    src=root/'CONTRACT.md';p=s/'projects/studio-contract.md'
    assert src.read_text('utf8')==p.read_text('utf8')
   else:
    a,h,parts=w[int(ix)];src=P(a);assert sha(src)==h,(num,h)
    p=next(s/u[0] for u in parts if key in (s/u[0]).read_text('utf8'))
   n=next(i for i,l in enumerate(src.read_text('utf8').splitlines(),1) if key in l)
   rel=str(src.relative_to(root))
   assert any(key in t for t in serena[rel]),(num,rel,key)
   how='Serena + исходный файл'
  doc=p.read_text('utf8')
  m=next(i for i,l in enumerate(doc.splitlines(),1) if key in l)
  assert anchor.lower() in doc.lower(),(num,anchor)
  refs.append(dict(file=str(p),line=m,sha256=sha(p),original=str(src),original_line=n,anchor=key,check=how))
 tag=f'S{num:02d}'
 rows.append(dict(id=tag,kind=kind,query=q,answer=answer,anchor=anchor,refs=refs))
 md.extend(['',f'## {tag} · {kind}',q,'',answer,'']+[f"- [{P(r['file']).name}:{r['line']}]({P(r['file']).as_uri()}#L{r['line']}) · [{how}, строка {r['original_line']}]({P(r['original']).as_uri()}#L{r['original_line']})" for r in refs])
(out/'answers.md').write_text('\n'.join(md),'utf8')
for name,data in [('gold',rows),('queries',[{'id':r['id'],'query':r['query']} for r in rows])]:
 (out/(name+'.json')).write_text(json.dumps(data,ensure_ascii=False,indent=2),'utf8')
(out/'gold.sha256').write_text(sha(out/'gold.json'),'ascii')
print(len(rows),sum(len(r['refs']) for r in rows),sha(out/'gold.json'))