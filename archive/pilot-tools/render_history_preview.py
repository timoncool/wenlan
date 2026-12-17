"""Offline inspection only. This does not publish to Wenlan."""
import json,re,sys
from pathlib import Path
p=Path(__file__).parent
pages=json.loads(Path(sys.argv[1]).read_bytes())
out=p/"history-preview"
out.mkdir(exist_ok=True)
assert len(pages)==len({x["title"]for x in pages})
for i,page in enumerate(pages,1):
    text=page['content']
    marks=set(map(int,re.findall(r'(?<!\[)\[(\d+)\]',text)))
    assert marks==set(range(1,len(page['source_memory_ids'])+1))
    for j,link in enumerate(pages,1):
        text=text.replace("[["+link["title"]+"]]",f"[{link['title']}]({j:02}.md)")
    assert '[[' not in text
    text=re.sub(r'\[(\d+)\](?!\()',r'[^\1]',text)
    refs=[f'[^{n}]: '+src.split('::')[-2].split('\\')[-1]+' · раздел '+src.split('::')[-1] for n,src in enumerate(page['source_memory_ids'],1)]
    (out/f"{i:02}.md").write_text('# '+page['title']+'\n\n'+text+'\n\n'+'\n'.join(refs)+'\n','utf8')
    if 'MIDI' in page['title'] or 'ACE-Step-Studio #15**' in text:print(i,page['title'])
(out/'README.md').write_text('# История обращений — предварительная сборка\n\n'+'\n'.join(f'- [{x["title"]}]({i:02}.md)'for i,x in enumerate(pages,1))+'\n','utf8')
print(len(pages),"pages")
