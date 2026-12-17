from wiki_test import *
assert P(api('GET','/health')['data_root'])==root
lines=source.read_text('utf8').splitlines()
basis=[dict(repo_root=str(repo),path=rel,line_start=i,line_end=j) for i,j in [(3,11),(19,19),(194,208)]]
mem=[]
for i,j in [(3,11),(18,23),(194,208),(215,232),(285,295)]:
 try:r=api('POST','/memory/store',dict(content=f'Speech Studio stress.rs {i}-{j}\n'+'\n'.join(lines[i-1:j])))
 except RuntimeError as e:
  if 'Duplicate:' not in str(e):raise
  continue
 print(str(r)[:98])
 c=sqlite3.connect((root/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
 mem.extend(x for x, in c.execute('SELECT id FROM memories WHERE source_id=?',(r['source_id'],)))
 c.close()
c=sqlite3.connect((root/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
mem=[x for x, in c.execute("SELECT DISTINCT source_id FROM memories WHERE source_id like 'mem_%'")]
c.close()
notes=[lines[2]+lines[3]+' '+lines[4], ' '.join(lines[5:9]), (b/'studios/dialogs/00000000-0000-0000-0000-000000000000-0011.md').read_text('utf8').splitlines()[628], 'Speech Studio. Условие для сомнительного ударения в слове: есть несколько вариантов омографа и разница оценок первого и второго меньше 0,2. Код: '+lines[206]]
mem=[]
for text in notes:
 try:mem.append(api('POST','/memory/store',dict(content=text))['source_id'])
 except RuntimeError as e:
  if 'Duplicate:' not in str(e):raise
  c=sqlite3.connect((root/'memorydb/origin_memory.db').as_uri()+'?mode=ro',uri=True)
  mem.append(c.execute('select source_id from memories where content=? or source_text=?',(text,text)).fetchone()[0]);c.close()
print(len(mem))
r=api('POST','/pages',dict(title='Speech Studio: автоматическая проверка омографов',content=article+'\n\nМетка ревизии: ФОНОГРАММААЛЬФА.',code_basis=basis,creation_kind='distilled',source_memory_ids=mem))
(root/'auto.json').write_text(json.dumps(r))
page='/pages/'+r['id']
v=api('GET',page)['page']['version']
print('created',v)
try:
 (repo/rel).write_text(source.read_text('utf8').replace('DOUBT_MARGIN: f32 = 0.2;', 'DOUBT_MARGIN: f32 = 0.45;'),'utf8')
 print('change',str(api('POST','/pages/code-basis/recheck',{}))[:180])
 print([r['state'] for r in api('GET',page)['code_basis']])
finally:shutil.copyfile(source,repo/rel)
api('POST','/pages/code-basis/recheck',{})
r=api('PUT',page,dict(expected_version=v,content=article+'\n\nМетка ревизии: ФОНОГРАММАБЕТА.',source_memory_ids=mem))
print('result',r['write_outcome'])
q=api('GET',page)
print('updated',q['page']['version'],str(q['body'])[-59:])
for name in ['ФОНОГРАММААЛЬФА','ФОНОГРАММАБЕТА','Когда вариант ударения считается сомнительным?']:
 print(name,[(row['id']==page[7:],row.get('score')) for row in api('POST','/pages/search',dict(query=name))['pages']])
assert 'ФОНОГРАММАБЕТА' in q['body'] and 'ФОНОГРАММААЛЬФА' not in q['body']
