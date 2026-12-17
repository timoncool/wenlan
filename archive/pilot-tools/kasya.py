from top5 import *
from safetensors.numpy import load_file
from tokenizers import Tokenizer
import onnxruntime as ort
path=root/'Kasya-embed-150M'
tok=Tokenizer.from_file(str(path/'tokenizer.json'))
tok.enable_padding(pad_id=tok.token_to_id('[PAD]') or 0)
tok.enable_truncation(max_length=2048)
w=load_file(str(path/'2_Dense/model.safetensors'))
for gpu in (True,False):
 opt=ort.SessionOptions();opt.intra_op_num_threads=1 if gpu else 8;opt.log_severity_level=3
 f='model_fp16.onnx' if gpu else 'model_int8_weights.onnx'
 prov='CUDAExecutionProvider' if gpu else 'CPUExecutionProvider'
 s=ort.InferenceSession(str(path/'onnx'/f),sess_options=opt,providers=[prov])
 assert s.get_providers()[0]==prov
 def enc(xs):
  seq=tok.encode_batch(xs);ids=np.asarray([t.ids for t in seq],np.int64);mask=np.asarray([t.attention_mask for t in seq],np.int64)
  y=s.run(None,dict(input_ids=ids,attention_mask=mask))[0]
  v=np.einsum('ij,ijk->ik',mask.astype('f'),y.astype('f'))/mask.sum(axis=1,keepdims=True).astype('f')
  return norm(v@w['linear.weight'].T+w['linear.bias'])
 run('kasya',enc,gpu)
