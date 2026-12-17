// Transient manifest lookup for a single local SwarmVault 3.20.0 ingest process.
import {registerHooks} from 'node:module'
import {resolve} from 'node:path'
if(resolve('.').toLowerCase()!=='f:\\ai\\swarmvault-vault'||!process.argv.includes('ingest'))throw Error('Wrong scope')
function localCache(){
 const pathsIndex=new Map,hashIndex=new Map
 let loaded=false
 function record(m,remove=false){
  if(!m)return
  for(const [index,k] of [[pathsIndex,toPosix(m.originalPath||'')],[hashIndex,m.contentHash]]){
   if(!index.has(k))index.set(k,new Map)
   if(remove)index.get(k).delete(m.sourceId)
   else index.get(k).set(m.sourceId,{...m,semanticHash:m.semanticHash??m.contentHash})
  }
 }
 async function loadOnce(dir){
  if(loaded)return
  const names=await fs8.readdir(dir)
  for(const name of names)if(name.endsWith('.json'))record(await readJsonFile(path9.join(dir,name)))
  loaded=true
  console.error('Manifest cache:',names.length)
 }
 async function readManifestByHash(dir,h){
  await loadOnce(dir)
  return hashIndex.get(h)?.values().next().value??null
 }
 async function readManifestsByOrigin(dir,p){
  if(p.originType==='url')throw Error('Use standard URL ingest')
  await loadOnce(dir)
  return [...(pathsIndex.get(toPosix(p.originalPath||''))?.values()||[])].filter(m=>manifestMatchesOrigin(m,p))
 }
}
registerHooks({load(url,ctx,next){
 const r=next(url,ctx)
 if(!url.includes('/@swarmvaultai/engine/dist/')||!url.endsWith('.js'))return r
 let s=Buffer.from(r.source).toString('utf8')
 const start=s.indexOf('async function readManifestByHash('),end=s.indexOf('async function readManifestByOrigin(')
 if(start<0||end<start)return r
 const save=s.match(/await writeJsonFile\(path9\.join\(paths\.manifestsDir, [^\n]+?, manifest\);/)?.[0]
 if(!save||!s.includes('const existingByOrigin = await readManifestByOrigin('))throw Error('Unexpected engine version')
 const code=localCache.toString()
 s=s.slice(0,start)+code.slice(code.indexOf('{')+1,-1)+s.slice(end)
 s=s.replace(save,save+' record(existingByOrigin,true);record(manifest);').replace('async function removeManifestArtifacts(rootDir, manifest, paths) {','async function removeManifestArtifacts(rootDir, manifest, paths) {record(manifest,true);')
 return {...r,source:s}
}})
