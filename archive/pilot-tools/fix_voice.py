from verify_v3 import *
import re
path=s/'knowledge-v3/projects/RU_Female_zubanova_marina.txt-e52c635d1635-0001.md'
manifest=m/'published-v3.json';rows=read(manifest)
r,=[r for r in rows if path==s/'knowledge-v3'/r[0]]
raw=path.read_bytes()
assert hashlib.sha256(raw).hexdigest()==r[1]
voice,=re.findall(r'(?m)^Фу{222}\r?$',raw.decode().replace('\r',''))
text='Фраза для образца голоса: протяжное «Фу». В исходной реплике после «Ф» буква «у» повторяется 222 раза.'
replacement=raw.replace(voice.encode(),text.encode())
assert replacement.replace(text.encode(),voice.encode())==raw
backup=m/'voice-source-original.md'
if not backup.exists():backup.write_bytes(raw)
assert backup.read_bytes()==raw
path.write_bytes(replacement)
r[1]=hashlib.sha256(replacement).hexdigest()
tmp=manifest.with_suffix('.json.tmp')
tmp.write_bytes(json.dumps(rows,ensure_ascii=False).encode());tmp.replace(manifest)
print('voice annotation OK')
