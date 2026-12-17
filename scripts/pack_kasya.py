"""Join the published ONNX backbone and the model author's final Dense layer (no quantization)."""
from pathlib import Path
import sys
import onnx
from onnx import helper as h, numpy_helper as nh
from safetensors.numpy import load_file
import numpy as np

root=Path(sys.argv[1])
m=onnx.load(root/'onnx/model_fp16.onnx')
g=m.graph
assert g.output[0].name=='last_hidden_state' and g.output[0].type.tensor_type.elem_type==1
weights=load_file(str(root/'2_Dense/model.safetensors'))
for name,v in [('axis1',np.array([1],dtype='int64')),('axis2',np.array([2],dtype='int64')),
               ('linear_w',weights['linear.weight']),('linear_b',weights['linear.bias'])]:
    g.initializer.append(nh.from_array(v,name))
g.node.extend([
    h.make_node('Cast',['attention_mask'],['mask_f'],to=1),
    h.make_node('Unsqueeze',['mask_f','axis2'],['mask_exp']),
    h.make_node('Mul',['last_hidden_state','mask_exp'],['masked_tokens']),
    h.make_node('ReduceSum',['masked_tokens','axis1'],['token_sum'],keepdims=0),
    h.make_node('ReduceSum',['mask_exp','axis1'],['token_count'],keepdims=0),
    h.make_node('Div',['token_sum','token_count'],['masked_mean']),
    h.make_node('Gemm',['masked_mean','linear_w','linear_b'],['projected'],transB=1),
    h.make_node('Unsqueeze',['projected','axis1'],['pooled_token'])
])
del g.output[:]
g.output.append(h.make_tensor_value_info('pooled_token',1,['batch_size',1,768]))
onnx.checker.check_model(m)
onnx.save(m,root/'retrieval.onnx')
