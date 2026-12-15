use crate::{
    codex::Codex,
    domain::*,
    station::{Shared, Station},
    transport::now,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    path::PathBuf,
    sync::MutexGuard,
    time::Duration,
};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{interval, sleep},
};

fn guard(shared: &Shared) -> Result<MutexGuard<'_, Station>> {
    shared
        .lock()
        .map_err(|_| anyhow::anyhow!("state unavailable"))
}
fn update<F, R>(shared: &Shared, f: F) -> Result<R>
where
    F: FnOnce(&mut View) -> Result<R>,
{
    let mut station = guard(shared)?;
    let next = f(&mut station.ledger.view)?;
    station.changed()?;
    Ok(next)
}
type Control = mpsc::UnboundedSender<Effect>;
type Controls = mpsc::UnboundedReceiver<Effect>;

pub async fn run(shared: Shared) -> Result<()> {
    let mut controls: Map<String, Control> = Map::new();
    let mut workers = JoinSet::new();
    let mut poll = interval(Duration::from_millis(60));
    let mut checked = 0;
    loop {
        poll.tick().await;
        while let Some(output) = workers.try_join_next() {
            let (sid, job, result): (String, String, Result<()>) = output?;
            controls.remove(&sid);
            if result.is_err() {
                let mut lock = guard(&shared)?;
                if let Some(state) = lock.ledger.view.jobs.get(&job).map(|j| j.state)
                    && state.busy()
                {
                    let next = if state == State::Queued {
                        State::Blocked
                    } else {
                        State::Unconfirmed
                    };
                    lock.ledger.view.transition(
                        &job,
                        next,
                        "Runtime unavailable or interrupted",
                        None,
                        now(),
                    )?;
                    lock.save()?;
                }
            }
        }
        if now() > checked + 30 {
            checked = now();
            let (test, path) = {
                let manager = guard(&shared)?;
                (manager.setup().synthetic, manager.setup().root.clone())
            };
            let ready = if test {
                true
            } else {
                match Codex::start(&path).await {
                    Ok(mut c) => c.ready().await.unwrap_or(false),
                    Err(_) => false,
                }
            };
            let mut caps = Set::from(["windows".into()]);
            if ready {
                caps.insert("codex".into());
            }
            if test {
                caps.insert("sample".into());
            }
            guard(&shared)?.set_node(ready, caps)?;
        }
        let mut station = guard(&shared)?;
        let m = &mut *station;
        if !m.ledger.pending.is_empty() {
            let pending = std::mem::take(&mut m.ledger.pending);
            m.save()?;
            for (_, effect) in pending {
                let s = match &effect {
                    Effect::Steer { session, .. }
                    | Effect::Respond { session, .. }
                    | Effect::Stop { session, .. } => session,
                };
                let ok = m
                    .ledger
                    .view
                    .sessions
                    .get(s)
                    .and_then(|s| s.current_job.as_ref())
                    .and_then(|k| m.ledger.view.jobs.get(k))
                    .is_some_and(|j| m.ledger.view.check_job(j, now()).is_ok());
                if ok && let Some(tx) = controls.get(s) {
                    let _ = tx.send(effect);
                }
            }
        }
        let list = m.ledger.view.runnable(m.node(), now());
        for key in list {
            if controls.len() >= 8 {
                break;
            }
            let job = m.ledger.view.jobs[&key].clone();
            if controls.contains_key(&job.session) {
                continue;
            }
            let (tx, rx) = mpsc::unbounded_channel();
            controls.insert(job.session.clone(), tx);
            let task = shared.clone();
            let synthetic = m.setup().synthetic;
            workers.spawn(async move {
                let result = if synthetic {
                    sample(task, &job, rx).await
                } else {
                    real(task, &job, rx).await
                };
                (job.session, job.id, result)
            });
        }
    }
}

fn start_job(view: &mut View, j: &Job, thread: String, turn: Option<String>) -> Result<()> {
    view.check_job(j, now())?;
    view.transition(&j.id, State::Running, "", None, now())?;
    let s = view
        .sessions
        .get_mut(&j.session)
        .context("unknown session")?;
    s.thread = Some(thread);
    s.turn = turn;
    Ok(())
}
async fn sample(shared: Shared, j: &Job, mut commands: Controls) -> Result<()> {
    let turn = id();
    let needs = j.prompt.contains("审批") || j.prompt.to_lowercase().contains("approve");
    let approval = update(&shared, |v| {
        let thread = v.sessions[&j.session].thread.clone().unwrap_or_else(id);
        start_job(v, j, thread, Some(turn.clone()))?;
        let session = v.sessions.get_mut(&j.session).unwrap();
        session.add(
            Author::Agent,
            "正在核对示例项目 · Synthetic check".into(),
            "fixture",
            now(),
        );
        if needs {
            Ok(Some(session.decide(
                &turn,
                "只在隔离的演示记录里创建一项报告。".into(),
                "生成测试报告".into(),
                v.epoch,
                now(),
            )?))
        } else {
            Ok(None)
        }
    })?;
    let deadline = if needs { 600 } else { 4 };
    let expiry = sleep(Duration::from_secs(deadline));
    tokio::pin!(expiry);
    loop {
        tokio::select! {
            _=&mut expiry=>{
                return update(&shared,|v|{
                    if needs{v.transition(&j.id,State::Stopped,"Approval expired",None,now())}
                    else{v.transition(&j.id,State::Complete,"测试检查已完成 · Sample complete",Some(checksum(j.id.as_bytes())),now())}
                });
            },
            Some(effect)=commands.recv()=>{
                match effect{
                    Effect::Respond{approval:aid,allow,..}=>{
                        ensure!(approval.as_ref()==Some(&aid),"wrong approval");
                        return update(&shared,|v|{
                            v.check_job(j,now())?;
                            if allow{v.transition(&j.id,State::Complete,"已生成一次测试报告 · Sample report created",Some(checksum(j.id.as_bytes())),now())}
                            else{v.transition(&j.id,State::Stopped,"已拒绝，未写入 · No change",None,now())}
                        });
                    },
                    Effect::Stop{..}=>return update(&shared,|v|v.transition(&j.id,State::Stopped,"已停止",None,now())),
                    Effect::Steer{text,..}=>update(&shared,|v|{v.sessions.get_mut(&j.session).unwrap().add(Author::User,text,"client",now());Ok(())})?,
                }
            }
        }
    }
}
struct Question {
    rpc: Value,
    field: String,
}
async fn real(shared: Shared, j: &Job, mut commands: Controls) -> Result<()> {
    let (dir, existing, background) = {
        let s = guard(&shared)?;
        let v = &s.ledger.view;
        v.check_job(j, now())?;
        let session = &v.sessions[&j.session];
        let background = session
            .bot
            .as_ref()
            .and_then(|id| v.bots.get(id))
            .map(|bot| format!("{}\n{}", bot.background, bot.decisions.join("\n")))
            .filter(|s| !s.trim().is_empty());
        (
            PathBuf::from(&v.projects[&session.project].directory),
            session.thread.clone(),
            background,
        )
    };
    ensure!(dir.is_dir(), "project missing");
    let mut c = Codex::start(&dir).await?;
    ensure!(c.ready().await?, "Codex needs sign in");
    let thread = c
        .open(&dir, existing.as_deref(), background.as_deref())
        .await?;
    update(&shared, |view| start_job(view, j, thread.clone(), None))?;
    let turn = c.run(&thread, &j.prompt).await?;
    update(&shared, |v| {
        v.sessions.get_mut(&j.session).unwrap().turn = Some(turn.clone());
        Ok(())
    })?;
    let mut approval: Option<(String, Value, u64)> = None;
    let mut question: Option<Question> = None;
    let mut expiry = interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _=expiry.tick()=>{
                if approval.as_ref().is_some_and(|(_,_,until)|*until<=now()) && let Some((_,req,_))=approval.take(){
                    c.reply(req,json!({"decision":"decline"})).await?;
                    update(&shared,|v|{
                        let s=v.sessions.get_mut(&j.session).unwrap();s.state=State::Running;s.approval=None;s.add(Author::System,"Expired · 已过期".into(),"manager",now());Ok(())
                    })?;
                }
            },
            Some(effect)=commands.recv()=>{
                guard(&shared)?.ledger.view.check_job(j,now())?;
                match effect{
                    Effect::Respond{approval:key,allow,..}=>{
                        let (expected,req,until)=approval.take().context("no live approval")?;
                        ensure!(expected==key && until>now(),"stale approval");
                        c.reply(req,json!({"decision":if allow{"accept"}else{"decline"}})).await?;
                        update(&shared,|v|{v.sessions.get_mut(&j.session).unwrap().state=State::Running;Ok(())})?;
                    }
                    Effect::Stop{turn:expected,..}=>{ensure!(expected==turn,"wrong turn");c.interrupt(&thread,&turn).await?;},
                    Effect::Steer{text,turn:expected,..}=>{
                        ensure!(expected==turn,"wrong turn");
                        if let Some(q)=question.take(){
                            c.reply(q.rpc,json!({"answers":{(q.field):{"answers":[text]}}})).await?;
                        }else{c.steer(&thread,&turn,&text).await?;}
                        update(&shared,|v|{let s=v.sessions.get_mut(&j.session).unwrap();s.state=State::Running;s.add(Author::User,text,"client",now());Ok(())})?;
                    }
                }
            },
            result=c.next()=>{
                let msg=result?;
                let method=msg["method"].as_str().unwrap_or_default();
                let p=&msg["params"];
                let req=msg.get("id").cloned();
                if p["threadId"]!=thread || (p.get("turnId").is_some() && p["turnId"]!=turn){
                    if let Some(r)=req{c.refuse(r).await?;}continue;
                }
                match method{
                    "item/agentMessage/delta"=>{
                        if let (Some(item),Some(delta))=(p["itemId"].as_str(),p["delta"].as_str()){
                            let mut station=guard(&shared)?;
                            let v=&mut station.ledger.view;
                            v.sessions.get_mut(&j.session).unwrap().append_stream(item,delta,now());v.revision+=1;
                        }
                    },
                    "item/completed" if p["item"]["type"]=="agentMessage"=>{
                        let item=&p["item"];
                        if let (Some(key),Some(body))=(item["id"].as_str(),item["text"].as_str()){
                            update(&shared,|v|{
                                let s=v.sessions.get_mut(&j.session).unwrap();
                                if let Some(m)=s.messages.iter_mut().find(|m|m.id==key && m.author==Author::Agent){m.body=body.into();}
                                else{s.append_stream(key,body,now());}
                                Ok(())
                            })?;
                        }
                    },
                    "item/commandExecution/requestApproval"|"item/fileChange/requestApproval"=>{
                        let request=req.context("request id required")?;
                        if approval.is_some() || p["turnId"]!=turn || method.contains("fileChange") || p["command"].as_str().is_none(){
                            c.reply(request,json!({"decision":"decline"})).await?;
                            update(&shared,|v|{v.sessions.get_mut(&j.session).unwrap().add(Author::System,"已拒绝无法完整核对的变更 · Unverified scope".into(),"manager",now());Ok(())})?;
                            continue;
                        }
                        let detail=format!("{}\n{}",p["command"].as_str().unwrap_or_default(),p["reason"].as_str().unwrap_or_default());
                        let key=update(&shared,|v|{
                            let s=v.sessions.get_mut(&j.session).unwrap();
                            s.decide(&turn,detail,"Codex · 执行命令".into(),v.epoch,now())
                        })?;
                        approval=Some((key,request,now()+600));
                    },
                    "item/tool/requestUserInput"=>{
                        let q=&p["questions"][0];
                        let rpc=req.context("missing request")?;
                        if question.is_some() || p["questions"].as_array().is_none_or(|qs|qs.len()!=1) || q["isSecret"]==true{
                            c.refuse(rpc).await?;continue
                        }
                        question=Some(Question{rpc,field:q["id"].as_str().context("missing field")?.to_string()});
                        update(&shared,|v|{let s=v.sessions.get_mut(&j.session).unwrap();s.state=State::Input;s.add(Author::Agent,q["question"].as_str().unwrap_or_default().into(),"codex",now());Ok(())})?;
                    },
                    "turn/completed" if p["turn"]["id"]==turn=>{
                        let state=match p["turn"]["status"].as_str(){Some("completed")=>State::Complete,Some("interrupted")=>State::Stopped,Some("failed")=>State::Failed,_=>State::Unconfirmed};
                        return update(&shared,|v|v.transition(&j.id,state,if state==State::Failed{"Codex execution failed"}else{""},None,now()));
                    },
                    _=>if let Some(r)=req{c.refuse(r).await?;},
                }
            }
        }
    }
}
