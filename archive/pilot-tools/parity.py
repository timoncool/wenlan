from top5 import *
import onnxruntime as ort
from tokenizers import Tokenizer
path=root/'Kasya-embed-150M'
tok=Tokenizer.from_file(str(path/'tokenizer.json'))
tok.enable_padding(pad_id=tok.token_to_id('[PAD]'))
tok.enable_truncation(max_length=2048)
ref=np.load(b/'audit/kasya.npz')
for ep in ['CUDAExecutionProvider','CPUExecutionProvider']:
 opt=ort.SessionOptions();opt.intra_op_num_threads=1 if ep.startswith('CUDA') else 8;opt.log_severity_level=3
 s=ort.InferenceSession(str(path/'retrieval.onnx'),sess_options=opt,providers=[ep])
 assert s.get_providers()[0]==ep
 def enc(xs):
  seq=tok.encode_batch(xs)
  x={'input_ids':np.array([t.ids for t in seq],np.int64),'attention_mask':np.array([t.attention_mask for t in seq],np.int64)}
  return norm(s.run(None,x)[0][:,0])
 qs=['Instruct: Given a query, retrieve relevant passages\nQuery: '+q for q in questions[:16]]
 a=enc(qs)
 print(ep,'cosines',np.min((a*ref['q'][:16]).sum(1)),np.min((enc(docs[:16])*ref['d'][:16]).sum(1)))
 t=time.perf_counter()
 for q in qs:enc([q])
 print('mean latency ms',1000*(time.perf_counter()-t)/16)
