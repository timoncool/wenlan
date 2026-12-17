// Only loaded for this vault's CLI processes; no changes to node_modules.
const send=globalThis.fetch
let queue=Promise.resolve(),num=0
globalThis.fetch=async function(input,options={}){
 const u=new URL(input.url||input)
 if(u.origin!=='http://127.0.0.1:8181')throw Error('offline vault: non-local request denied')
 const task=queue.then(async()=>{
  const payload=JSON.parse(options.body)
  payload.enable_thinking=false
  payload.temperature=0.13
  let last
  for(let i=0;i<3;i++){
   try{
    const r=await send(input,{...options,body:JSON.stringify(payload),redirect:'error'})
    const raw=await r.text()
    if(!r.ok)throw Error('HTTP '+r.status)
    const completion=JSON.parse(raw).choices[0].message.content
    if(!completion)throw Error('empty response')
    if(payload.response_format)JSON.parse(completion)
    console.error('Qwen OK',++num,new Date().toISOString())
    return new Response(raw,{status:r.status,headers:{'content-type':'application/json'}})
   }catch(e){last=e;console.error('Seppia retry',i,e.name);await new Promise(r=>setTimeout(r,1000*(i+1)))}
  }
  throw last
 })
 queue=task.catch(()=>{})
 return task
}