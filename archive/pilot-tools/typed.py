from context import *
def call(task,mode,ref,limit=2400):
 think=mode not in ('off','legacy')
 body=dict(model='qwen4-35b-a3b',messages=[dict(role='user',content=task)],max_tokens=limit,temperature=(1.0 if think else .1 if mode=='legacy' else .7),top_p=.95 if think or mode=='legacy' else .80,top_k=20,chat_template_kwargs=dict(enable_thinking=think),response_format={'type':'json_object'})
 fields={k:{"type":"boolean" if type(v)==bool else "integer" if type(v)==int else "string"} for k,v in ref.items()}
 body["response_format"]={"type":"json_schema","json_schema":{"name":"facts","strict":True,"schema":{"type":"object","properties":fields,"required":list(fields),"additionalProperties":False}}}
 if think:body['reasoning_effort']=mode
 start=time.perf_counter()
 v=s.post('http://127.0.0.1:8181/v1/chat/completions',json=body,timeout=160,allow_redirects=False)
 if not v.ok:raise ValueError(v.status_code,v.text[:160])
 msg=v.json();elapsed=time.perf_counter()-start
 item=msg['choices'][0];m=item['message']
 return dict(tokens=msg['usage']['prompt_tokens'],seconds=round(elapsed,3),out=msg['usage']['completion_tokens'],finish=item['finish_reason'],thinking=bool(m.get('reasoning_content') or m.get('reasoning'))),m.get('content') or ''
