from verify_v3 import *
path=s/'knowledge-v3/source-aliases/1.root.json-6115060a9190-0001-6115060a.md'
rows=read(m/'published-v3.json')
r,=[r for r in rows if path==s/'knowledge-v3'/r[0]]
assert hashlib.sha256(path.read_bytes()).hexdigest()==r[1]
t=path.read_text('utf8')
obj=json.loads(t.split('\n\n')[-1])['signed']
desc=f"YuE 2.5. Корневые метаданные канала обновлений компонентов. Версия {obj['version']}, срок действия до {obj['expires']}. Для подписания используются ключи Ed25519. Роли и пороги подписей: "+', '.join(k+': '+str(v['threshold']) for k,v in obj['roles'].items())+'.'
path.write_bytes(t.replace('\n\n','\n\n'+desc+'\n\n',1).encode())
r[1]=hashlib.sha256(path.read_bytes()).hexdigest()
(m/'published-v3.json').write_bytes(json.dumps(rows,ensure_ascii=False).encode())
