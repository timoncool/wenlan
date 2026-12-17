import {registerHooks} from 'node:module'
import {pathToFileURL} from 'node:url'
import fs from 'node:fs/promises'
import path from 'node:path'
import {readFileSync} from 'node:fs'
if(path.resolve('.').toLowerCase()!=='f:\\ai\\swarmvault-vault')throw Error('Wrong vault')
registerHooks({resolve(id,ctx,next){
 if(/^[a-z]:[\\/]/i.test(id)&&id.includes('tree-sitter-wasm'))return next(pathToFileURL(id).href,ctx)
 return next(id,ctx)
}})
const read=fs.readFile.bind(fs)
const bad=new Set()
if(process.argv.includes('compile'))for(const name of await fs.readdir('state/analyses')){
 if(name.endsWith('.json')&&readFileSync('state/analyses/'+name,'utf8').includes('Tree-sitter support for'))bad.add(name.slice(0,-5))
}
console.error('Retry failed parser cache entries:',bad.size)
let n=0;const pending=[]
fs.readFile=async function(file,...opts){
 const p=typeof file==='string'?path.resolve(file):''
 if(bad.size&&path.dirname(p)===path.resolve('state/analyses')&&bad.has(path.basename(p,'.json'))){
   bad.delete(path.basename(p,'.json'))
   throw Object.assign(new Error('retry failed tree-sitter analysis'),{code:'ENOENT'})
 }
 if(n>=48)await new Promise(ok=>pending.push(ok));else n++
 try{
  const b=await read(file,...opts)
  if(bad.size&&p===path.resolve('state/compile-state.json')){
   const state=JSON.parse(b)
   for(const id of bad)delete state.analyses[id]
   const result=JSON.stringify(state)
   return typeof b==='string'?result:Buffer.from(result)
  }
  return b
 }finally{if(pending.length)pending.shift()();else n--}
}
