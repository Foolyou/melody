use crate::{
    codex::{Codex, belongs},
    domain::{Author, Session, checksum},
    link::{NativeThread, Reply, Request},
    sdk::Sdk,
    station::{Shared, Station},
    transport::now,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

fn thread_card(item: &Value) -> Option<NativeThread> {
    let id = item["id"].as_str()?;
    if id.len() != 36 || !id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return None;
    }
    let title = item["name"]
        .as_str()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| item["preview"].as_str())
        .unwrap_or("Codex");
    let title = title
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|ch| !ch.is_control())
        .take(80)
        .collect::<String>();
    let updated = item["updatedAt"].as_u64()?;
    Some(NativeThread {
        id: id.into(),
        updated,
        version: checksum(&serde_json::to_vec(&(id, &title, updated)).ok()?),
        title: if title.is_empty() {
            "Codex".into()
        } else {
            title
        },
    })
}
fn project_path(station: &Station, actor: &str, project: &str) -> Result<PathBuf> {
    let v = &station.ledger.view;
    ensure!(
        station.online && !station.setup().synthetic && v.grant(actor, now())?.admin(),
        "owner confirmation required"
    );
    Ok(PathBuf::from(
        &v.projects
            .get(project)
            .context("unknown project")?
            .directory,
    ))
}
fn read_messages(s: &mut Session, history: &Value) -> Result<()> {
    let turns = history["turns"]
        .as_array()
        .context("no history available")?;
    for turn in turns {
        let items = turn["items"].as_array().context("incomplete history")?;
        let start = turn["startedAt"].as_u64().unwrap_or(s.updated);
        let end = turn["completedAt"].as_u64().unwrap_or(start);
        for item in items {
            let (author, body, at) = match item["type"].as_str() {
                Some("userMessage") => {
                    let body = item["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|c| c["type"] == "text")
                        .filter_map(|part| part["text"].as_str())
                        .filter(|text| {
                            !text.trim_start().starts_with("<environment_context>")
                                && !text.trim_start().starts_with("# AGENTS.md instructions")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    (Author::User, body, start)
                }
                Some("agentMessage") => (
                    Author::Agent,
                    item["text"].as_str().unwrap_or_default().into(),
                    end,
                ),
                _ => continue,
            };
            if !body.trim().is_empty() {
                s.add(author, body, "codex", at);
                if let Some(key) = item["id"].as_str() {
                    s.messages.last_mut().unwrap().id = key.to_owned();
                }
            }
        }
    }
    ensure!(!s.messages.is_empty(), "no text history");
    s.generation = turns.len() as u64;
    Ok(())
}
pub(crate) async fn access(
    shared: &Shared,
    actor: &str,
    project: &str,
    selection: Option<(String, String)>,
) -> Result<Reply> {
    let (path, epoch) = {
        let s = shared.lock().map_err(|_| anyhow::anyhow!("unavailable"))?;
        (project_path(&s, actor, project)?, s.ledger.view.epoch)
    };
    let mut c = Codex::start(&path).await?;
    ensure!(c.ready().await?, "sign in required");
    let threads = c
        .list(&path)
        .await?
        .iter()
        .filter_map(thread_card)
        .collect::<Vec<_>>();
    let chosen = if let Some((key, stamp)) = selection {
        let card = threads
            .iter()
            .find(|card| card.id == key && card.version == stamp)
            .context("thread changed")?;
        let history = c.read_thread(&path, &key).await?;
        ensure!(
            belongs(&history, &path) && history["updatedAt"].as_u64() == Some(card.updated),
            "thread changed"
        );
        Some((card.clone(), history))
    } else {
        None
    };
    let mut s = shared.lock().map_err(|_| anyhow::anyhow!("unavailable"))?;
    ensure!(
        epoch == s.ledger.view.epoch && project_path(&s, actor, project)? == path,
        "authorization changed"
    );
    let Some((card, history)) = chosen else {
        return Ok(Reply::NativeList(threads));
    };
    if let Some(existing) = s
        .ledger
        .view
        .sessions
        .values()
        .find(|x| x.thread.as_ref() == Some(&card.id))
    {
        ensure!(
            existing.project == project,
            "already linked in another project"
        );
        return Ok(Reply::Attached(existing.id.clone()));
    }
    let mut conversation = Session::new(project, s.node(), &card.title, card.updated);
    conversation.thread = Some(card.id);
    conversation.native = true;
    read_messages(&mut conversation, &history)?;
    conversation.updated = card.updated;
    let sid = conversation.id.clone();
    let prior = s.ledger.view.clone();
    s.ledger.view.sessions.insert(sid.clone(), conversation);
    s.ledger.view.associate(&sid)?;
    if let Err(err) = s.changed() {
        s.ledger.view = prior;
        return Err(err);
    }
    Ok(Reply::Attached(sid))
}
impl Sdk {
    async fn local_history(
        &mut self,
        project: &str,
        selection: Option<(String, String)>,
    ) -> Result<Reply> {
        let cache = self.current()?;
        ensure!(
            cache.link.ipc.is_some() && cache.view.grant(&self.id(), now())?.admin(),
            "local owner required"
        );
        let request = Request::Native {
            project: project.into(),
            selection,
        };
        let client = self.connection()?;
        ensure!(!client.force_relay, "requires local Manager");
        tokio::time::timeout(Duration::from_secs(20), client.call(request)).await?
    }
    pub async fn discover(&mut self, project: &str) -> Result<Vec<NativeThread>> {
        let Reply::NativeList(list) = self.local_history(project, None).await? else {
            anyhow::bail!("history unavailable")
        };
        Ok(list)
    }
    pub async fn adopt(&mut self, project: &str, card: &NativeThread) -> Result<String> {
        let Reply::Attached(id) = self
            .local_history(project, Some((card.id.clone(), card.version.clone())))
            .await?
        else {
            anyhow::bail!("cannot link history")
        };
        self.sync(false).await?;
        let session = self
            .current()?
            .view
            .sessions
            .get(&id)
            .context("session unavailable")?;
        ensure!(
            session.thread.as_ref() == Some(&card.id) && session.project == project,
            "thread changed"
        );
        Ok(id)
    }
}
