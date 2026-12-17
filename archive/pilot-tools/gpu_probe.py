import onnxruntime as ort,numpy as np,time,pathlib,os,sys
from concurrent.futures import ThreadPoolExecutor
p=next(pathlib.Path('F:/AI/Wenlan/models').rglob('*.onnx'))
if 'CUDAExecutionProvider' in ort.get_available_providers():
 ort.preload_dlls()
def load(name):
 opt=ort.SessionOptions()
 opt.intra_op_num_threads=6
 opt.log_severity_level=3
 s=ort.InferenceSession(str(p),sess_options=opt,providers=[name+'ExecutionProvider'])
 print(s.get_providers(),flush=True)
 if s.get_providers()[0]!=name+'ExecutionProvider':raise RuntimeError('No '+name)
 return s
def batch(s,n,l):
 return {x.name:np.full((n,l),[2715,1,0][i],np.int64 if 'int64' in x.type else np.int32) for i,x in enumerate(s.get_inputs())}
def test(s,n,l,k,workers=1):
 d=batch(s,n,l)
 def run(i):return s.run(None,d)[0][0,0,:].copy()
 a=run(0)
 with ThreadPoolExecutor(workers) as pool:
  start=time.perf_counter()
  vals=list(pool.map(run,range(k)))
  print('tokens',l,'batch',n,'threads',workers,'rows/s',round(n*k/(time.perf_counter()-start),1),flush=True)
 return a
gpu=load('CUDA')
cpu=load('CPU')
for l in (128,512):
 ref=test(cpu,8,l,2)
 for n in (1,8,32):
  v=test(gpu,n,l,10)
  print('cosine',np.dot(ref,v)/np.linalg.norm(ref)/np.linalg.norm(v),flush=True)
 test(gpu,1,l,50,10)
