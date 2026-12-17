from verify_v3 import *
import statistics,re
d=b/'audit/studio-test'
g=read(d/'gold.json')
key=['0.2|0,2|сомнит','fp32|ручн','четыр|4 ','muscrip|мускир','default.block|60 сек','minisign','downloadbootstrap','speaker_turns','токен.{0,20}длин|длин.{0,20}токен','по одному|два процесс','рекуррент|recurrent','48000|48 к','сложност','parakeet|ref_pick','припев','lrc','','','','speak_text','канал.{0,5}10|10.{0,5}канал','vocal','velocity','vst.host','cloudflare','studios.json','take_file|find_file','ace.train','demucs','json.спек|swing','gemma','09.10|9 октября','4.2.2','7 замкнутых|семь бриф','separated stems']
for f in [d/'run-20261216-075002/hits.json',sorted(d.glob('run-*/hits.json'))[-1]]:
 r=read(f)
 print(f.parent.name,statistics.median(x['elapsed'] for x in r))
 marks=[];proof={}
 for n,(q,res) in enumerate(zip(g,r)):
  hits=[h['content'] for h in res['hits']]
  if any(q['anchor'].casefold() in x.casefold() for x in hits):marks.append(q['id'])
  for rank,h in enumerate(hits,1):
   m=re.search(key[n] or re.escape(q['anchor']),h,re.I)
   if m:
    proof[q['id']]=[rank,' '.join(h[max(0,m.start()-72):m.end()+115].split())]
    break
 print(len(marks),marks)
 if f==sorted(d.glob('run-*/hits.json'))[-1]:
  P('kb-audit-1216/proof35.json').write_text(json.dumps(proof,ensure_ascii=False,indent=1),'utf8')
  for k,v in proof.items():
   if int(k[1:])>=30:print(k,*v)
