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
    sync::MutexGuard,
    time::Duration,
};
use tokio::{
    sync::mpsc,
    task::JoinSet,
    time::{interval, sleep},
};

async fn checked_codex(dir: &std::path::Path) -> Result<Codex, AgentIssue> {
    tokio::time::timeout(Duration::from_secs(12), async {
        let mut c = Codex::start(dir).await.map_err(|_| AgentIssue::Missing)?;
        match c.ready().await {
            Ok(true) => Ok(c),
            Ok(false) => Err(AgentIssue::SignIn),
            Err(_) => Err(AgentIssue::Unknown),
        }
    })
    .await
    .unwrap_or(Err(AgentIssue::Unknown))
}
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
struct Intervention {
    command: String,
    effect: Effect,
}
type Control = mpsc::UnboundedSender<Intervention>;
type Controls = mpsc::UnboundedReceiver<Intervention>;

impl Intervention {
    fn resolve(self, shared: &Shared, job: &Job) -> Result<Option<Effect>> {
        let mut station = guard(shared)?;
        let at = now();
        if station.ledger.check_control(&self.command, job, at).is_ok() {
            return Ok(Some(self.effect));
        }
        let Some(session) = station
            .ledger
            .view
            .sessions
            .get_mut(&job.session)
            .filter(|s| s.current_job.as_ref() == Some(&job.id))
        else {
            return Ok(None);
        };
        session.add(
            Author::System,
            "授权或操作已失效，未执行 · Authorization changed. Intervention skipped.".into(),
            "manager",
            at,
        );
        station.changed()?;
        Ok(match self.effect {
            Effect::Respond {
                session, approval, ..
            } => Some(Effect::Respond {
                session,
                approval,
                allow: false,
            }),
            Effect::Steer { .. } | Effect::Stop { .. } => None,
        })
    }
}

pub async fn run(shared: Shared) -> Result<()> {
    let mut controls: Map<String, Control> = Map::new();
    let mut workers = JoinSet::new();
    let mut poll = interval(Duration::from_millis(15));
    let mut checked = 0;
    let mut checked_workers = 0;
    let mut expired_through = 0;
    let mut checks = JoinSet::<Option<AgentIssue>>::new();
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
        if let Some(done) = checks.try_join_next() {
            let issue = done.unwrap_or(Some(AgentIssue::Unknown));
            let mut caps = Set::from([std::env::consts::OS.into()]);
            if issue.is_none() {
                caps.insert("codex".into());
            }
            let mut manager = guard(&shared)?;
            if manager.setup().synthetic {
                caps.insert("sample".into());
            }
            if !manager.setup().synthetic && crate::verifier::installed() {
                caps.insert(Check::Readme.capability().to_string());
            }
            manager.set_health(true, caps, issue)?;
        }
        if checks.is_empty() && now() > checked + 24 {
            checked = now();
            let (test, path) = {
                let manager = guard(&shared)?;
                (manager.setup().synthetic, manager.setup().root.clone())
            };
            checks.spawn(async move {
                if test {
                    return None;
                }
                checked_codex(&path).await.err()
            });
        }
        let mut station = guard(&shared)?;
        let m = &mut *station;
        if now() >= expired_through + 60 {
            expired_through = now();
            if m.ledger.view.expire_history(expired_through) > 0 {
                m.save()?;
            }
        }
        if checked_workers != now() {
            checked_workers = now();
            if m.ledger.view.expire_workers(checked_workers) {
                m.save()?;
            }
        }
        if !m.ledger.pending.is_empty() {
            let pending = std::mem::take(&mut m.ledger.pending);
            m.save()?;
            for (command, effect) in pending {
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
                    let _ = tx.send(Intervention { command, effect });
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
                let result = if job.proposal.is_some() {
                    suggest(task, &job, rx, synthetic).await
                } else if matches!(Check::required(&job.required), Ok(Some(_))) {
                    verify_job(task, &job).await
                } else if synthetic {
                    sample(task, &job, rx).await
                } else {
                    real(task, &job, rx).await
                };
                (job.session, job.id, result)
            });
        }
    }
}

async fn suggest(shared: Shared, job: &Job, mut commands: Controls, sample: bool) -> Result<()> {
    let context = update(&shared, |v| {
        v.check_job(job, now())?;
        let p = job.proposal.as_ref().context("missing plan")?;
        let b = v.bots.get(&p.bot).context("missing bot")?;
        ensure!(p.version == b.version, "bot changed");
        let digest = format!("{}\n{}", b.background, b.decisions.join("\n"));
        ensure!(digest.len() <= 65536, "reduce bot context");
        v.transition(&job.id, State::Running, "", None, now())?;
        v.sessions.get_mut(&job.session).unwrap().turn = Some(job.id.clone());
        Ok(digest)
    })?;
    let generate = async {
        if sample {
            return Ok::<_, anyhow::Error>(vec![
                Part {
                    goal: format!("核对范围 · Check scope — {}", job.prompt),
                    depends_on: vec![],
                },
                Part {
                    goal: format!("核对条件 · Check requirements — {}", job.prompt),
                    depends_on: vec![],
                },
                Part {
                    goal: "整理两项检查结论 · Summarize both checks".into(),
                    depends_on: vec![0, 1],
                },
            ]);
        }
        let dir = crate::codex::planning_dir()?;
        Codex::suggest(dir.path(), &context, &job.prompt).await
    };
    let planning = tokio::time::timeout(Duration::from_secs(100), generate);
    tokio::pin!(planning);
    loop {
        tokio::select! {
        result=&mut planning=>{
            return update(&shared,|v|{
                if let Ok(Ok(parts))=result && v.sessions.get(&job.session).is_some_and(|s|s.state==State::Running)
                    && v.publish_plan(&job.id,parts,now()).is_ok() {return Ok(())}
                v.transition(&job.id,State::Failed,"未获得有效方案，未创建子任务 · No verified plan. No tasks scheduled.",None,now())
            })
        }
        Some(request)=commands.recv()=>{
            if matches!(request.resolve(&shared,job)?,Some(Effect::Stop{..})) {return update(&shared,|v|v.transition(&job.id,State::Stopped,"已停止规划 · Planning stopped",None,now()));}
        }
        }
    }
}
async fn verify_job(shared: Shared, job: &Job) -> Result<()> {
    let (path, task) = {
        let m = guard(&shared)?;
        let view = &m.ledger.view;
        let task = view.assignment(&job.id, now())?;
        (m.checked_folder(&task.project)?, task)
    };
    let path = dunce::simplified(&path);
    if !crate::verifier::available(path, &task).await {
        return update(&shared, |v| {
            v.transition(
                &job.id,
                State::Blocked,
                "版本或工具不可用 · Commit or tool unavailable",
                None,
                now(),
            )
        });
    }
    update(&shared, |v| {
        v.confirm_assignment(&job.node, &task, now())?;
        v.transition(&job.id, State::Running, "", None, now())
    })?;
    guard(&shared)?.checked_folder(&task.project)?;
    let result = crate::verifier::verify(path, task).await;
    update(&shared, |v| v.report(&job.node, &result, now()))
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
            Some(request)=commands.recv()=>{
                let Some(effect)=request.resolve(&shared,j)? else {continue;};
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
fn execution_result(item: &Value) -> (State, String) {
    let code = item["exitCode"].as_i64();
    let status = item["status"].as_str();
    let state = match (status, code) {
        (Some("declined"), _) => State::Stopped,
        (Some("completed"), Some(0)) => State::Complete,
        (Some("failed"), _) | (Some("completed"), Some(_)) => State::Failed,
        _ => State::Unconfirmed,
    };
    let detail = match state {
        State::Complete => "命令完成 · Command completed",
        State::Stopped => "拒绝执行 · Command declined",
        State::Failed => "命令失败 · Command failed",
        _ => "命令状态待核对 · Command status unknown",
    };
    let text = item["aggregatedOutput"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let cause = if state != State::Failed {
        ""
    } else if text.contains("sandbox") {
        " · sandbox"
    } else if text.contains("access") || text.contains("denied") {
        " · permission"
    } else if text.contains("path") || text.contains("directory") {
        " · path"
    } else if text.contains("not recognized") {
        " · tool"
    } else {
        ""
    };
    let exit = code.map(|n| format!(" · exit {n}")).unwrap_or_default();
    (state, format!("{detail}{exit}{cause}"))
}
struct Question {
    rpc: Value,
    field: String,
}
async fn real(shared: Shared, j: &Job, mut commands: Controls) -> Result<()> {
    let (project, dir, existing, background, prompt) = {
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
            session.project.clone(),
            s.checked_folder(&session.project),
            session.thread.clone(),
            background,
            v.prompt_for(j, now())?,
        )
    };
    let Ok(dir) = dir else {
        return update(&shared, |v| {
            v.transition(
                &j.id,
                State::Blocked,
                "项目目录不可用 · Project directory unavailable",
                None,
                now(),
            )
        });
    };
    let mut c = match checked_codex(&dir).await {
        Ok(c) => c,
        Err(issue) => {
            let mut s = guard(&shared)?;
            let mut caps = s.ledger.view.nodes[s.node()].capabilities.clone();
            caps.remove("codex");
            return s.set_health(true, caps, Some(issue));
        }
    };
    guard(&shared)?.ledger.view.check_job(j, now())?;
    guard(&shared)?.checked_folder(&project)?;
    let thread = match c
        .open(&dir, existing.as_deref(), background.as_deref())
        .await
    {
        Ok(thread) => thread,
        Err(error) if error.is::<crate::codex::Occupied>() => {
            return update(&shared, |v| {
                v.transition(&j.id, State::Blocked,
                "原线程仍由其他客户端持有，消息未发出。请在原客户端继续，或释放后重试。 · Original thread in use. Message not sent.", None, now())
            });
        }
        Err(_) => {
            return update(&shared, |v| {
                v.transition(&j.id, State::Blocked, "无法核对原线程或项目隔离，消息未发送。请检查 Codex 和系统沙箱。 · Thread or project sandbox unverified. Message not sent.", None, now())
            });
        }
    };
    guard(&shared)?.checked_folder(&project)?;
    update(&shared, |view| start_job(view, j, thread.clone(), None))?;
    let turn = c.run(&thread, &prompt).await?;
    update(&shared, |v| {
        v.sessions.get_mut(&j.session).unwrap().turn = Some(turn.clone());
        Ok(())
    })?;
    let mut approval: Option<(String, Value, u64)> = None;
    let mut decisions = Set::<String>::new();
    let mut outcomes = Map::<String, State>::new();
    let mut question: Option<Question> = None;
    let mut expiry = interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _=expiry.tick()=>{
                let authorized={
                    let s=guard(&shared)?;
                    s.ledger.view.check_job(j,now()).is_ok() && s.checked_folder(&project).is_ok()
                };
                if !authorized {
                    if let Some((_,req,_))=approval.take(){
                        let _=c.reply(req,json!({"decision":"decline"})).await;
                    }
                    let _=c.interrupt(&thread,&turn).await;
                    anyhow::bail!("authorization changed");
                }
                if approval.as_ref().is_some_and(|(_,_,until)|*until<=now()) && let Some((_,req,_))=approval.take(){
                    c.reply(req,json!({"decision":"decline"})).await?;
                    update(&shared,|v|{
                        let s=v.sessions.get_mut(&j.session).unwrap();s.state=State::Running;s.approval=None;s.add(Author::System,"Expired · 已过期".into(),"manager",now());Ok(())
                    })?;
                }
            },
            Some(request)=commands.recv()=>{
                guard(&shared)?.checked_folder(&project)?;
                let Some(effect)=request.resolve(&shared,j)? else {continue;};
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
                            let _=guard(&shared)?.preview(&j.session,&turn,item,delta);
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
                    "item/completed" if p["item"]["type"]=="commandExecution"=>{
                        let item=&p["item"];
                        if let Some(key)=item["id"].as_str(){
                            let (result,detail)=execution_result(item);
                            outcomes.insert(key.to_string(),result);
                            update(&shared,|v|{
                                v.sessions.get_mut(&j.session).unwrap().add(Author::System,detail,"manager",now());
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
                        let key=p["itemId"].as_str().context("missing runtime item")?;
                        if !crate::codex::command_in_scope(p,&dir){
                            c.reply(request,json!({"decision":"decline"})).await?;
                            update(&shared,|v|{v.sessions.get_mut(&j.session).unwrap().add(Author::System,"超出项目范围，已拒绝 · Outside project".into(),"manager",now());Ok(())})?;
                            continue;
                        }
                        decisions.insert(key.to_string());
                        let detail=format!("{}\n{}\n{}",p["command"].as_str().unwrap_or_default(),p["reason"].as_str().unwrap_or_default(),p["cwd"].as_str().unwrap_or_default());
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
                        let state=match p["turn"]["status"].as_str(){
                            Some("completed") if decisions.iter().any(|id|outcomes.get(id).is_none_or(|s|*s==State::Unconfirmed))=>State::Unconfirmed,
                            Some("completed") if decisions.iter().any(|id|outcomes.get(id)==Some(&State::Failed))=>State::Failed,
                            Some("completed") if decisions.iter().any(|id|outcomes.get(id)==Some(&State::Stopped))=>State::Stopped,
                            Some("completed")=>State::Complete,
                            Some("interrupted")=>State::Stopped,
                            Some("failed")=>State::Failed,
                            _=>State::Unconfirmed
                        };
                        return update(&shared,|v|v.transition(&j.id,state,if state==State::Failed{"Codex execution failed"}else{""},None,now()));
                    },
                    _=>if let Some(r)=req{c.refuse(r).await?;},
                }
            }
        }
    }
}
