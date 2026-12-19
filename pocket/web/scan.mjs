const initial=location.pathname.endsWith('/scan')
const fragment=location.hash.slice(1)
history.replaceState(null,'',location.pathname)
const status=document.querySelector('p')
async function scan() {
  const expired='二维码已失效或已使用，请在电脑上刷新后再扫。'
  const frame=initial?fragment:sessionStorage.getItem('invitation')
  sessionStorage.removeItem('invitation')
  if(!/^[\w-]{98}$/.test(frame)) return expired
  if(initial){
    sessionStorage.setItem('invitation',frame)
    location.replace('./finish')
    return '正在跳转至 Authelia…'
  }
  const bytes=await crypto.subtle.digest('SHA-256',new TextEncoder().encode(frame))
  const id=Array.from(new Uint8Array(bytes),b=>b.toString(16).padStart(2,'0')).join('')
  const result=await fetch('./redeem',{method:'POST',headers:{'Content-Type':'application/octet-stream'},body:id,redirect:'error'})
  if(result.status===410) return expired
  if(!result.ok) throw Error()
  const {open,pair}=await import('./crypto.mjs')
  const {storage,request}=await import('./store.mjs')
  const keys=await pair(await open((await pair(await result.text())).cache,frame))
  const store=storage()
  const previous=await request(store.get('keys'))
  if(previous && previous.room!==keys.room) return '此浏览器已配对其他密钥。请先回首页断开旧配对，再刷新二维码。'
  await new Promise((resolve,reject)=>{
    store.transaction.oncomplete=resolve
    store.transaction.onabort=reject
    store.put(keys,'keys')
  })
  location.replace('./')
  return '已配对，正在进入对话…'
}
try { status.textContent=await scan() }
catch { status.textContent='配对失败，请允许 Cookie 和本地存储，在电脑上刷新二维码后重试。' }
