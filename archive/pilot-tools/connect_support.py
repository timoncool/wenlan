from pathlib import Path
import shutil
root=Path('F:/AI/Wenlan/fork/crates/wenlan-core/src')
shutil.copyfile(Path(__file__).with_name('wiki_support.rs'),root/'db/wiki_support.rs')
for name,a,b in [('citations.rs','\nfn process_with_chunks(', '\npub(crate) fn process_with_chunks('),
                 ('db.rs','\nmod citation_sources;', '\nmod citation_sources;\npub mod wiki_support;')]:
    f=root/name
    data=f.read_text('utf8')
    if b in data:continue
    assert data.count(a)==1
    f.write_text(data.replace(a,b),'utf8',newline='\n')
