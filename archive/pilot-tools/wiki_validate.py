from wiki_test import *
assert P(api('GET','/health')['data_root'])==root
page=json.loads((root/'auto.json').read_text())['id']
uri='/pages/'+page
q=api('GET',uri)
assert q['page']['version']==2 and 'ФОНОГРАММАБЕТА' in str(q['body']) and 'ФОНОГРАММААЛЬФА' not in str(q['body'])
print('Page v2, latest text only',list(q['body']))
c=sqlite3.connect((root/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
print('chunks',c.execute("select page_version,count(*) from page_chunks where page_id=? group by 1",(page,)).fetchall())
c.close()
out={}
for key in ['ФОНОГРАММААЛЬФА','ФОНОГРАММАБЕТА','Когда программа попросит меня проверить ударение?']:
 r=api('POST','/pages/search',dict(query=key))
 print(key,str(r).count('ФОНОГРАММААЛЬФА'),str(r).count('ФОНОГРАММАБЕТА'),page in str(r))
 out[key]=r
try:
 copy=repo/rel
 assert copy.read_bytes()==source.read_bytes()
 lines=copy.read_text('utf8').splitlines()
 print(lines[18]);lines[18]='const DOUBT_MARGIN: f32 = 0.451;'
 copy.write_text('\n'.join(lines),'utf8')
 time.sleep(3)
 print('recheck',str(api('POST','/pages/code-basis/recheck',{}))[:280])
 print(api('GET',uri)['code_basis'][1])
finally:
 shutil.copyfile(source,copy)
 api('POST','/pages/code-basis/recheck',{})
(root/'verified.json').write_text(json.dumps(out,ensure_ascii=False),'utf8')
