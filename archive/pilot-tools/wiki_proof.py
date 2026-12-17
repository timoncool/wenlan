from wiki_test import *
page=json.loads((root/'create.json').read_text())['id']
uri='/pages/'+page
assert P(api('GET','/health')['data_root'])==root
def check():
 time.sleep(1.2)
 print(str(api('POST','/pages/code-basis/recheck',{}))[:120])
 r=api('GET',uri);print(list(r.keys())[:12],[(k['line_start'],k['state']) for k in r.get('code_basis',[])],flush=True)
 return r
def find(q):
 r=api('POST','/pages/search',dict(query=q,limit=10))
 print(q,str(r)[:120],flush=True)
 return r
copy=repo/rel
try:
 check()
 find('Когда выбор ударения сомнителен?')
 find('ТЕСТРАННИЙ')
 original=source.read_text('utf8')
 assert 'DOUBT_MARGIN: f32 = 0.2;' in original
 copy.write_text(original.replace('DOUBT_MARGIN: f32 = 0.2;', 'DOUBT_MARGIN: f32 = 0.45;'),'utf8')
 check()
 copy.write_text('// temporary line\n'+original,'utf8')
 moved=check()
 copy.write_text('// temporary line\n'+original.replace('DOUBT_MARGIN: f32 = 0.2;', 'DOUBT_MARGIN: f32 = 0.4;'),'utf8')
 changed=check()
finally:
 shutil.copyfile(source,copy)
 check()
version=api('GET',uri)['page']['version']
r=api('PUT',uri,dict(expected_version=version,content=article+'\n\nМетка ревизии: ТЕСТПОЗДНИЙ.'))
print('update',str(r)[:190])
find('ТЕСТРАННИЙ');find('ТЕСТПОЗДНИЙ')
final=check()
assert 'ТЕСТПОЗДНИЙ' in final['body'] and 'ТЕСТРАННИЙ' not in final['body']
