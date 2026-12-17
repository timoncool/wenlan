from corpus import B,sqlite3,P,os,sys,re,time
import numpy as np
os.environ['HF_HUB_OFFLINE']='1'
os.environ['TOKENIZERS_PARALLELISM']='false'
import torch,torch.nn.functional as F
from safetensors.torch import load_file
from tokenizers import Tokenizer
base=P('F:/AI/SwarmVault-Data/e5-small')
device='cuda' if torch.cuda.is_available() else 'cpu'
token=Tokenizer.from_file(str(base/'tokenizer.json'))
token.enable_truncation(max_length=512);token.enable_padding(pad_id=1,pad_token='<pad>',pad_to_multiple_of=8)
w={k:t.to(device,dtype=torch.float16 if device=='cuda' else torch.float32) for k,t in load_file(base/'model.safetensors').items()}
def norm(x,p):return F.layer_norm(x,(384,),w[p+'.weight'],w[p+'.bias'],1e-12)
def lin(x,p):return F.linear(x,w[p+'.weight'],w[p+'.bias'])
@torch.inference_mode()
def encode(texts):
 b=token.encode_batch(texts)
 ids=torch.tensor([x.ids for x in b],device=device); m=torch.tensor([x.attention_mask for x in b],device=device).bool()
 n,l=ids.shape
 x=norm(w['embeddings.word_embeddings.weight'][ids]+w['embeddings.token_type_embeddings.weight'][0]+w['embeddings.position_embeddings.weight'][:l],'embeddings.LayerNorm')
 for i in range(12):
  p='encoder.layer.'+str(i)+'.'
  a=[lin(x,p+'attention.self.'+k).reshape(n,l,12,32).transpose(1,2) for k in ('query','key','value')]
  y=F.scaled_dot_product_attention(*a,attn_mask=m[:,None,None,:]).transpose(1,2).reshape(n,l,384)
  x=norm(x+lin(y,p+'attention.output.dense'),p+'attention.output.LayerNorm')
  x=norm(x+lin(F.gelu(lin(x,p+'intermediate.dense')),p+'output.dense'),p+'output.LayerNorm')
 return F.normalize((x.float()*m[:,:,None]).sum(1),dim=-1).cpu().numpy()
def connect():
 c=sqlite3.connect(B/'memory.sqlite',timeout=120)
 c.execute('create table if not exists vec(hash text primary key,v blob)');return c
def build():
 c=connect();n=0;start=time.monotonic()
 while True:
  a=c.execute('select distinct hash,body from part where not exists(select 1 from vec where vec.hash=part.hash) limit 4096').fetchall()
  if not a:break
  a.sort(key=lambda x:len(x[1]))
  for k in range(0,len(a),48):
   batch=a[k:k+48];vv=encode(['passage: '+x[1] for x in batch])
   if not np.isfinite(vv).all():raise ValueError('invalid vector')
   c.executemany('insert or ignore into vec values (?,?)',[(x[0],v.astype('f2').tobytes()) for x,v in zip(batch,vv)])
   n+=len(batch)
   if k%480==0:c.commit();print(device,n,round(n/(time.monotonic()-start),1),'parts/sec',flush=True)
  c.commit()
 print('indexed',c.execute('select count(*) from vec').fetchone(),flush=True)
if __name__=='__main__':
 print(device,torch.cuda.get_device_name() if device=='cuda' else '',flush=True)
 if 'test' in sys.argv:
  print(encode(['query: как озвучить книгу','passage: синтез речи для аудиокниг','passage: ремонт автомобиля'])@encode(['query: как озвучить книгу'])[0])
 else:build()
