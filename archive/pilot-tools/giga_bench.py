from pathlib import Path
s=Path('kb-audit-1216/kvu5.py').read_text('utf8')
s=s[:s.index("if __name__")].replace(" f=next(p for p in root.rglob", " f=weight #").replace("name=='giga'","True").replace("for n in [4,8,16,32]:","for n in [8,16,32]:").replace("for i in range(0,96,n)","for i in range(0,192,n)").replace("round(96/","round(192/").replace(" t=time.perf_counter();d=batched(ds);r=round(len(ds)/(time.perf_counter()-t),2)", """ print('MiB GPU total',subprocess.check_output(['nvidia-smi','--query-gpu=memory.used','--format=csv,noheader,nounits']).decode().strip(),flush=True)
 rates=[]
 for _ in range(3):
  t=time.perf_counter();d=batched(ds);rates.append(round(len(ds)/(time.perf_counter()-t),2))
 r=statistics.median(rates);print('rates',rates,flush=True)""")
exec(s)
weights=[root/'giga-embeddings-480m-0826-q8_0.gguf']+sorted((root/'giga-test').glob('*.gguf'))
for weight in weights:
 print('baseline MiB',subprocess.check_output(['nvidia-smi','--query-gpu=memory.used','--format=csv,noheader,nounits']).decode().strip(),weight.name,weight.stat().st_size,flush=True)
 try:gg(weight.stem,True)
 except Exception as e:print('error',repr(e),flush=True)
