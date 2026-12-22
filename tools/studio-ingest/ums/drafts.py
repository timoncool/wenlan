from check import merge
from verify import connect
from chats import clean
from files import *
from audit import native_parse, helpers
import io,sys
sys.path.insert(0,str(P(__file__).resolve().parents[3]/'archive/pilot-tools'))
from studios_import import draft_parts
words=UM
variants=re.compile('ю[эе][- ]2',re.I)
variants_b=tuple(t.encode() for k in ('юэ-2','юе-2','юэ 2','юе 2') for t in (k,k.capitalize(),k.upper()))
def examine(job):
    path,verdict=job;p=P(path);cod='.codex' in p.parts;out=[];new=False;z=zs.ZstdCompressor(level=2);errors=0
    with p.open('rb') as f:
        stream=io.BufferedReader(zs.ZstdDecompressor().stream_reader(f),1048576) if p.suffix=='.zst' else f
        for no,b in enumerate(stream,1):
            if cod:
                if any(x in b[:300] for x in (b'"user_message"',b'"agent_message"',b'"message"',b'"item_completed"')) and verdict=='other' and any(k in b for k in variants_b):new=True
                if b'"apply_patch"' not in b[:800] or b'"custom_tool_call"' not in b[:200]:continue
                try:m=j.loads(b)
                except ValueError:errors+=1;continue
                a=m.get('payload',{})
                if a.get('name')!='apply_patch' or not isinstance(a.get('input'),str):continue
                for i,section in enumerate(re.split(r'(?m)(?=^\*\*\* (?:Add|Update|Delete) File: )',a['input'])):
                    mt=re.match(r'^\*\*\* (?:Add|Update|Delete) File: ([^\r\n]+)',section)
                    if not mt:continue
                    dest=mt[1]
                    if (UM.search(dest) or words.search(dest) or UM.search(section)) and not PRIVATE.search(norm(dest)):
                        out.append((no,i,dest,m.get('timestamp'),prepare(section,'review','proposed-patch','',z)))
                continue
            if b'"message"' not in b[:8192] and b'"tool_use"' not in b:continue
            if verdict=='other' and not new and b'"tool_result"' not in b[:512] and any(k in b for k in variants_b):new=True
            if b'"tool_use"' not in b or not (b'"Edit"' in b or b'"Write"' in b or b'"MultiEdit"' in b):continue
            try:m=j.loads(b)
            except ValueError:errors+=1;continue
            if m.get('type')!='assistant':continue
            for part in (m.get('message') or {}).get('content') or []:
                if not isinstance(part,dict):continue
                for dest,edit in draft_parts(part):
                    abs_path=str(P(m.get('cwd') or '.')/dest)
                    if not (UM.search(abs_path) or words.search(abs_path)) or (PRIVATE.search(norm(dest)) and not name_is_source(P(dest))):continue
                    text=j.dumps({k:v for k,v in edit.items() if k in ('old_string','new_string','content','replace_all')},option=j.OPT_INDENT_2).decode()
                    out.append((no,len(out),abs_path,m.get('timestamp'),prepare(text,'review','proposed-'+part['name'],'',z)))
    if new:
        _,h,rows,_,bad=native_parse(path)
        if any(variants.search(r[3]) for r in rows):
            for no,ts,role,s,raw,via,uid in rows:out.append((no,role,uid,ts,prepare(s,'review','old-alias:'+via,raw,z)))
        errors+=len(bad)
    return path,out,errors
def main():
    if (OUT/'drafts.sqlite').exists():merge('drafts');return
    idx=Index('drafts');db=connect('rust')
    jobs=list(db.execute('select path,verdict from inventory'))
    with cf.ProcessPoolExecutor(max_workers=min(os.cpu_count() or 1,61)) as pool:
        for path,rows,errors in pool.map(examine,jobs,chunksize=2):
            idx.inv(path,'drafts-or-alias' if rows else 'checked',d=len(rows))
            if errors:idx.alert(path,'check-repair',errors)
            for no,seq,meta,stamp,body in rows:
                alias=isinstance(seq,str)
                idx.insert('alias-turn' if alias else 'draft',path,body,f'{no}:{seq}',stamp,seq if alias else 'assistant',meta)
    idx.finish();merge('drafts')
