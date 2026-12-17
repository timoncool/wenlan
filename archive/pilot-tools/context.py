from pathlib import Path
import json, time, re, random, requests, uuid,sys
s=requests.Session();s.trust_env=False
p=Path('music-studios/speech-studio/crates/speech-text/src')
log=Path('seppia/qwen/logs/server.log.err')
lines=(p/'stress.rs').read_text('utf8').splitlines()
blocks=['\n'.join(lines[a-1:b]) for a,b in [(1,23),(188,213),(285,295)]]
texts=[f.read_text('utf8') for f in sorted(p.glob('*.rs')) if f.name!='stress.rs']
prompt="""Прочитай фрагменты speech-text. Ответь строго JSON, без пояснений. Поля: margin (число порога), comparison (строка < или <= для d.doubt), variants (минимальное число вариантов для d.doubt), tag (открывающий тег слова контекста), yo (тип весов сети ё-омографов), manual (true если ручные метки сохраняются). /no_think"""
def ask(inp,max_tokens=350):
 start=time.perf_counter()
 v=s.post('http://127.0.0.1:8181/v1/chat/completions',json=dict(model='qwen4-35b-a3b',messages=[dict(role='user',content=inp)],max_tokens=max_tokens,temperature=0,chat_template_kwargs=dict(enable_thinking=False)),timeout=150,allow_redirects=False)
 v.raise_for_status();msg=v.json();elapsed=time.perf_counter()-start
 content=msg['choices'][0]['message']['content'] or ''
 time.sleep(.08)
 with log.open('rb') as f:
  f.seek(max(0,log.stat().st_size-2800));t=f.read().decode(errors='replace')
 rec=dict(tokens=msg['usage']['prompt_tokens'],seconds=round(elapsed,3),out=msg['usage']['completion_tokens'],**dict(re.findall(r'\b(reused|prefilled|prefill_s|decode_s|ttft_s|tok_s)=([\d.]+)',t)))
 return rec,content
def bench(n,j,mode):
 ctx='\n'.join(texts[j:]+texts[:j])[:n]
 inp='\n'.join([blocks[0],ctx[:n//2],blocks[1],ctx[n//2:],blocks[2],prompt])
 if mode=='cold':inp=f'Example #{j*103+int(n/100)}\n'+inp
 rec,content=ask(inp)
 try:d=json.loads(content[content.index('{'):content.rindex('}')+1])
 except Exception:d={}
 score=sum([d.get('margin')==.2,d.get('comparison')=='<',d.get('variants')==2,d.get('tag')=='<w>',str(d.get('yo')).lower() in ('f32','fp32','float32'),d.get('manual')==True])
 print(json.dumps(dict(trial=j,n=n,mode=mode,score=score,response=d,**rec)),flush=True)
if __name__=='__main__':
 for j in range(3):
  for n in random.Random(j).sample([0,5500,14500,31000,62000,115000],6):bench(n,j,'cold')
 for _ in range(2):bench(14500,0,'warm')
