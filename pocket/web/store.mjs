function request(r){
  return new Promise((resolve,reject)=>{
    r.onsuccess=()=>resolve(r.result)
    r.onerror=()=>reject(r.error)
  })
}
const dbRequest=indexedDB.open('melody-pocket-v1',1)
dbRequest.onupgradeneeded=()=>dbRequest.result.createObjectStore('local')
const db=await request(dbRequest)
const storage=()=>db.transaction('local','readwrite').objectStore('local')
export function savePending(mid,frame) {
  return new Promise((resolve,reject)=>{
    const store=storage()
    store.transaction.oncomplete=resolve
    store.transaction.onabort=()=>reject(store.transaction.error)
    store.put(frame,mid)
  })
}
export {request,storage}
