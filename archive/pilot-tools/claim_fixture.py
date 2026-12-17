import json,sys,re
from pathlib import Path
preview=json.loads(Path(sys.argv[1]).read_bytes())['pages']
with open(sys.argv[2],encoding='utf8') as rows,open(sys.argv[3],'x',encoding='utf8') as dest:
    for page,row in zip(preview,rows,strict=True):
        data=json.loads(row)
        assert data['title']==page['title']
        if page['title'].startswith(('Обращения ·','Связи релизов ·')):continue
        lines=[l for l in page['content'].splitlines() if l.startswith('- ')]
        for key,line in zip(page['claims'],lines,strict=True):
            chunks=[]
            def remap(match):
                chunks.append(data['chunks'][int(match[1])-1])
                return f'[{len(chunks)}]'
            content=re.sub(r'\[(\d+)\]',remap,line)
            assert chunks
            print(json.dumps(dict(title=key,chunks=chunks,content=content),ensure_ascii=False),file=dest)
