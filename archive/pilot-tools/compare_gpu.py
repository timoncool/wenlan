from pathlib import Path
import sqlite3,numpy as np,onnxruntime as ort, time, concurrent.futures
from tokenizers import Tokenizer
b=Path('F:/AI/Wenlan')
p=next((b/'models').rglob('*.onnx'))
db=sqlite3.connect((b/'snapshot/origin_memory.db').as_uri()+'?immutable=1',uri=True)
texts=[x[0] for x in db.execute('select content from memories where embedding is null order by id limit 1024')]
tok=Tokenizer.from_file(str(p.parent/'tokenizer.json'))
tok.enable_truncation(max_length=512)
tokens=tok.encode_batch([t for i in range(0,len(texts),128) for t in sorted(texts[i:i+128],key=len)])
def create():
 opt=ort.SessionOptions(); opt.intra_op_num_threads=1; opt.log_severity_level=3
 s=ort.InferenceSession(str(p),sess_options=opt,providers=['CUDAExecutionProvider'])
 assert s.get_providers()[0]=='CUDAExecutionProvider'
 return s
sessions=[create(),create()]
def run(job):
 idx,data=job
 return sessions[idx].run(None,data)[0][:,0].copy()
for n in (16,32,64,128):
 batches=[]
 for start in range(0,len(tokens),n):
  seq=tokens[start:start+n]
  size=max(len(t.ids) for t in seq)
  ids=np.zeros((len(seq),size),dtype=np.int64)
  for row,t in enumerate(seq): ids[row,:len(t.ids)]=t.ids
  batches.append(dict(input_ids=ids,attention_mask=(ids!=0).astype(np.int64),token_type_ids=np.zeros_like(ids)))
 for workers in [1,2]:
  with concurrent.futures.ThreadPoolExecutor(workers) as ex:
   for i in range(workers):run((i,batches[0]))
   t=time.perf_counter()
   for i in range(0,len(batches),workers):list(ex.map(run,enumerate(batches[i:i+workers])))
   print(n,workers,round(len(tokens)/(time.perf_counter()-t)),flush=True)
