import {createHash} from 'node:crypto'
import QRCode from 'qrcode'
import {newSecret,pair,seal} from './web/crypto.mjs'

export async function issue({origin,bot,code}) {
  const key=newSecret()
  const frame=await seal((await pair(key)).cache,code)
  const id=createHash('sha256').update(frame).digest('hex')
  const response=await fetch(origin+'/issue',{
    method:'POST',redirect:'error',signal:AbortSignal.timeout(10000),
    headers:{Authorization:'Bearer '+bot},body:id+'.'+key
  })
  if(response.status!==204) throw Error('Issue')
  return origin+'/scan#'+frame
}

if(import.meta.main) {
  try {
    let data=''
    for await(const chunk of process.stdin) data+=chunk
    const url=await issue(JSON.parse(data))
    const png=await QRCode.toBuffer(url,{scale:6,margin:4})
    process.stdout.write(png.toString('base64'))
  } catch {process.exitCode=1}
}
