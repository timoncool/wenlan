// Read only: query Wenlan's own FTS5 index. No other index or process.
const {DatabaseSync}=require('node:sqlite');
const path=require('node:path');
const args=process.argv.slice(2);
const groups=['dialogs','agents','work','drafts','extra','projects','00-sessions'];
const group=groups.includes(args[0])?args.shift():null;
const words=args.join(' ').trim().split(/\s+/).filter(w=>/[\p{L}\p{N}]/u.test(w));
if (!words.length) {console.error('exact.cmd [dialogs|agents|work|drafts|extra|projects] <words>');process.exit(1)}
const expr=words.map(w=>'"'+w.replaceAll('"','""')+'"').join(' AND ');
const db=new DatabaseSync(path.join(__dirname,'studios-giga','memorydb','origin_memory.db'),{readOnly:true,timeout:10000});
try {
 const rows=db.prepare(`SELECT m.source_id, m.chunk_index,
 snippet(memories_fts,0,'[',']','…',38) AS excerpt
 FROM memories_fts JOIN memories m ON m.rowid=memories_fts.rowid
 WHERE memories_fts MATCH ? AND m.source_id LIKE ?
 ORDER BY rank LIMIT 10`).all(expr,'obsidian-studios::'+path.join(__dirname,'studios')+'\\'+(group?group+'\\':'')+'%');
 for(const r of rows)console.log(r.source_id.split('::')[1]+' #'+r.chunk_index+'\n'+r.excerpt+'\n');
 if(!rows.length)console.log('Нет точных совпадений в одном фрагменте.');
}finally{db.close()}
