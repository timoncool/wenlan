const {DatabaseSync}=require('node:sqlite');
const path=require('node:path');
const db=new DatabaseSync(path.join(__dirname,'studios-giga','memorydb','origin_memory.db'),{readOnly:true,timeout:20000});
try{
 const stats=db.prepare('SELECT count(*) AS total, count(embedding) AS done FROM memories').get();
 console.log('Смысловой индекс: '+stats.done+' / '+stats.total+' ('+(100*stats.done/stats.total).toFixed(2)+'%)');
 const find=db.prepare(`SELECT m.title FROM memories_fts JOIN memories m ON m.rowid=memories_fts.rowid
 WHERE memories_fts MATCH ? AND m.source_id LIKE ? AND instr(lower(m.content),?)>0 LIMIT 1`);
 for (const [group,term,expected] of [
  ['work','omograph_context','fn omograph_context('],
  ['dialogs','омографы','омографы'],
  ['dialogs','дубляж','дубляж'],
  ['dialogs','Strudel','strudel'],
  ['dialogs','YuE2','yue2'],
  ['dialogs','MiniMax','minimax'],
  ['work','speech-studio','speech-studio'],
  ['extra','Claude-history-backup','claude-history-backup']
 ]) {
  const row=find.get('"'+term+'"','obsidian-studios::'+path.join(__dirname,'studios',group)+'\\%',expected);
  console.log(group+' / '+term+': '+(row?.title??'нет совпадений'));
 }
}finally{db.close()}
