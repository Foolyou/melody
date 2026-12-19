import { spawn } from 'node:child_process'
import { createInterface } from 'node:readline'
import { join } from 'node:path'
import { existsSync } from 'node:fs'

export async function connectCodex({cwd, threadId, saveThread, message, state, end}, launch=spawn) {
  const win = process.platform === 'win32'
  const stable = win && join(process.env.APPDATA, 'npm/node_modules/@openai/codex/node_modules/@openai/codex-win32-x64/vendor/x86_64-pc-windows-msvc/bin/codex.exe')
  const cli = process.env.POCKET_CODEX || (win ? existsSync(stable) ? stable : 'codex.exe' : 'codex')
  const env = {...process.env}
  for (const k in env) if (/^(CF_|CLOUDFLARE_|POCKET_|CODEX_(APP|THREAD|SESSION|INTERNAL|TOOL|MCP|CI|SHELL|WINDOWS|VERSION|TASK))/.test(k)) delete env[k]
  const disabled = ['hooks','apps','plugins','browser_use','in_app_browser','shell_tool','unified_exec','multi_agent','multi_agent_v2','image_generation','view_image','browser_use_external','skill_mcp_dependency_install']
  const cp = launch(cli, ['app-server','--listen','stdio://',...disabled.flatMap(f=>['--disable',f]),
    '-c','web_search="disabled"','-c','project_doc_max_bytes=0','-c','check_for_update_on_startup=false',
    '-c','mcp_servers.node_repl.enabled=false','-c','features.memories=false'],{env,cwd,windowsHide:true,stdio:['pipe','pipe','ignore']})
  let n=0, active=null, closed=false
  const pending=new Map()
  process.once('SIGINT',()=>cp.stdin.end())
  process.once('SIGTERM',()=>cp.stdin.end())
  const send = obj => cp.stdin.write(JSON.stringify(obj)+'\n')
  function rpc(method,params) {
    return new Promise((resolve,reject)=>{
      const id=++n
      pending.set(id,{resolve,reject,method})
      send({id,method,params})
    })
  }
  function exit() {
    if (closed) return
    closed=true
    for (const {reject,method} of pending.values()) reject(Error(method))
    end()
  }
  cp.once('exit',exit)
  cp.once('error',exit)
  cp.stdin.on('error',exit)
  const visible = new Set()
  createInterface({input:cp.stdout}).on('line',line=>{
    let m
    try { m=JSON.parse(line) } catch { return }
    if (!m.method) {
      const p=pending.get(m.id)
      if (!p) return
      pending.delete(m.id)
      if (m.error) p.reject(Error(p.method==='thread/resume' && /already has an active writer/i.test(m.error.message)?'thread-in-use':p.method))
      else p.resolve(m.result)
      return
    }
    const p=m.params || {}
    if (m.id!=null) {
      if (m.method!=='item/tool/call'||p.tool!=='send_message'||!threadId||p.threadId!==threadId)
        return send({id:m.id,error:{code:-32601,message:'Unavailable'}})
      const text=p.arguments?.text
      const success=typeof text==='string' && text.trim().length>0 && text.length<=6000
      if (success) {
        message(p.callId,text)
        visible.add(p.turnId)
      }
      return send({id:m.id,result:{success:!!success,contentItems:[{type:'inputText',text:success?'Sent':'Please split into shorter messages.'}]}})
    }
    if (p.threadId!==threadId || !threadId) return
    if (m.method==='turn/started') {
      active=p.turn.id
      state('busy')
    }
    if (m.method==='turn/completed') {
      if (active===p.turn.id) active=null
      const replied=visible.delete(p.turn.id)
      if (!active) state(p.turn.status==='completed' && replied?'ready':'silent')
    }
  })
  await rpc('initialize',{clientInfo:{name:'melody_pocket',version:'0.1.0'},capabilities:{experimentalApi:true}})
  send({method:'initialized'})
  const {config}=await rpc('config/read',{includeLayers:false})
  const servers=await rpc('mcpServerStatus/list',{})
  if (Object.values(config.mcp_servers || {}).some(s=>s.enabled!==false) ||
      servers.nextCursor || servers.data.some(s=>Object.keys(s.tools).length)) throw Error('MCP-enabled')
  const common={cwd,sandbox:'read-only',approvalPolicy:'never',config:{model_reasoning_effort:'low',web_search:'disabled'}}
  const tool={type:'function',name:'send_message',description:'Send one visible plain text chat message. Use once or multiple times.',deferLoading:false,
    inputSchema:{type:'object',properties:{text:{type:'string'}},required:['text'],additionalProperties:false}}
  const baseInstructions='You are Melody, a private conversational assistant. Answer in the user language. Only send_message tool calls reach the user. Always call send_message to answer, then finish with DONE privately. Never use any other tools or access files, projects, devices, network or secrets. Do not claim you performed external actions.'
  const r=threadId ? await rpc('thread/resume',{...common,threadId,baseInstructions})
    : await rpc('thread/start',{...common,baseInstructions,dynamicTools:[tool]})
  if (threadId && threadId!==r.thread.id) throw Error('thread/resume')
  threadId=r.thread.id
  saveThread(threadId)
  active=r.thread.turns?.find(t=>t.status==='inProgress')?.id || null
  state(active?'busy':'ready')
  return async text=>{
    const input=[{type:'text',text}]
    const expected=active
    if (expected) {
      try {
        await rpc('turn/steer',{threadId,input,expectedTurnId:expected})
        return 'steer'
      } catch (e) {
        if (active || closed) throw e
      }
    }
    const {turn}=await rpc('turn/start',{threadId,input,effort:'low'})
    active=turn.id
    state('busy')
    return 'start'
  }
}
