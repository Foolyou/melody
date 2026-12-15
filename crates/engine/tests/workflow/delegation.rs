use super::*;
use melody_engine::{
    domain::{Delegation, Execution, Job, Recipient, View},
    station::Shared,
    transport::now,
};

async fn configure(a: &mut Sdk, title: &str, marker: &str, decision: &str) -> Result<String> {
    let v = &a.current()?.view;
    let bot = v
        .bots
        .values()
        .find(|b| b.name == title)
        .context("missing bot")?;
    let key = bot.id.clone();
    let node = v.sessions[bot.main.as_ref().unwrap()].node.clone();
    let version = bot.version;
    a.execute(Action::ConfigureBot {
        bot:key.clone(),version,name:title.into(),
        background:format!("This is a synthetic text test. No tools or files. The private project word is {marker}."),
    }).await?;
    a.execute(Action::Remember {
        bot: key.clone(),
        version: version + 1,
        decision: format!("The saved decision word is {decision}."),
    })
    .await?;
    a.execute(Action::SetExecution {
        bot: key.clone(),
        version: version + 2,
        execution: Execution {
            node: Some(node),
            required: ["windows".into()].into(),
        },
    })
    .await?;
    Ok(key)
}

async fn wait_group(client: &mut Sdk, group: &str, count: usize) -> Result<Vec<Job>> {
    let mut parallel = false;
    loop {
        client.sync(false).await?;
        let v = &client.current()?.view;
        let jobs = v
            .jobs
            .values()
            .filter(|j| j.group == group)
            .cloned()
            .collect::<Vec<_>>();
        ensure!(jobs.len() == count, "unexpected group size");
        parallel |= jobs.iter().filter(|j| j.state == State::Running).count() >= 2;
        for job in &jobs {
            ensure!(
                matches!(job.state, State::Running | State::Complete | State::Queued),
                "unexpected task state {:?}",
                job.state
            );
            if job.state != State::Queued {
                ensure!(
                    job.dependencies
                        .iter()
                        .all(|d| v.jobs[d].state == State::Complete),
                    "premature execution"
                );
            }
        }
        if jobs.iter().all(|j| j.state == State::Complete) {
            ensure!(parallel, "parallel execution not observed");
            return Ok(jobs);
        }
        sleep(Duration::from_millis(90)).await;
    }
}

fn target(v: &View, key: &str, note: &str) -> Recipient {
    let bot = &v.bots[key];
    Recipient {
        project: bot.project.clone(),
        bot: Some(key.into()),
        node: None,
        note: note.into(),
    }
}

pub(super) async fn exercise(
    real: bool,
    a: &mut Sdk,
    b: &mut Sdk,
    shared: &Shared,
    base: &Path,
    password: &str,
) -> Result<()> {
    a.sync(true).await?;
    let lead = a
        .current()?
        .view
        .primary_bot
        .clone()
        .context("no lead bot")?;
    let left = configure(a, "Alpha", "ALMOND", "PEACH").await?;
    let right = configure(a, "Beta", "COCOA", "BANANA").await?;
    a.execute(Action::Primary { bot: None }).await?;
    b.sync(true).await?;
    ensure!(
        b.current()?.view.primary_bot.is_none(),
        "lead still present"
    );
    let main = b.current()?.view.bots[&left]
        .main
        .clone()
        .context("main conversation missing")?;
    a.execute(Action::Primary {
        bot: Some(lead.clone()),
    })
    .await?;
    {
        let mut station = shared.lock().unwrap();
        let node = station.node().to_owned();
        let resumed = Station::resume(Store::open(&base.join("station"), password)?)?;
        ensure!(resumed.node() == node, "manager identity changed");
        *station = resumed;
    }
    b.sync(true).await?;
    let state = &b.current()?.view;
    ensure!(
        state.primary_bot.as_ref() == Some(&lead) && state.bots[&left].main.as_ref() == Some(&main),
        "role changed"
    );
    for (key, word, decision) in [(&left, "ALMOND", "PEACH"), (&right, "COCOA", "BANANA")] {
        let bot = &state.bots[key];
        ensure!(
            bot.background.contains(word)
                && bot.decisions.len() == 1
                && bot.decisions[0].contains(decision)
                && bot.execution.required.contains("windows")
                && bot.execution.node.is_some(),
            "incomplete bot settings"
        );
    }
    println!("Manager identity, project settings, decisions and main sessions survived reload");
    let parent = state.bots[&lead].main.clone().unwrap();
    let request=Delegation{
        parent:parent.clone(),
        common:"Without tools, reply with exactly three uppercase words in order: your private project word, your saved decision word and the note below.".into(),
        recipients:vec![target(state,&left,"ALTO"),target(state,&right,"BASS")],
    };
    let reviewed = request.preview(state, &b.id(), now())?.digest;
    let group = b
        .execute(Action::Delegate { request, reviewed })
        .await?
        .object;
    let jobs = wait_group(a, &group, 2).await?;
    let state = &a.current()?.view;
    let mut thread_ids = std::collections::BTreeSet::new();
    for j in &jobs {
        let s = &state.sessions[&j.session];
        ensure!(
            j.actor == b.id()
                && j.parent.as_ref() == Some(&parent)
                && j.required.contains("windows"),
            "assignment broadened"
        );
        ensure!(
            thread_ids.insert(s.thread.as_ref().context("missing runtime thread")?),
            "thread reused"
        );
        let words = if s.bot.as_ref() == Some(&left) {
            "ALMOND PEACH ALTO"
        } else {
            ensure!(s.bot.as_ref() == Some(&right), "wrong project bot");
            "COCOA BANANA BASS"
        };
        if real {
            ensure!(
                j.summary.as_deref().is_some_and(|s| s.trim() == words),
                "wrong or mixed project response"
            );
        }
        ensure!(
            j.prompt.ends_with(words.split_whitespace().last().unwrap()),
            "wrong goal"
        );
    }
    ensure!(
        state.bots[&left].main.as_ref() == Some(&main)
            && state.bots[&lead].main.as_ref() == Some(&parent),
        "subtask took over main conversation"
    );
    println!(
        "Overlapping project sessions remained separate, and returned only their own expected words"
    );
    let prompt = "Create exactly three tasks with these exact instructions. Task 1: Without tools, reply only FIG. Task 2: Without tools, reply only PLUM. Task 3: Without tools, reply with the two prerequisite words separated by one space. The first two are independent. The third depends on both. Do not introduce any other activity.";
    let plan = b
        .execute(Action::Propose {
            session: main.clone(),
            goal: prompt.into(),
        })
        .await?
        .object;
    let proposal = read_until(a, &main, |s| s.approval.is_some() || !s.state.busy()).await?;
    let state = &a.current()?.view;
    let steps = &state.jobs[&plan]
        .proposal
        .as_ref()
        .context("missing proposal")?
        .steps;
    ensure!(
        steps.len() == 3
            && steps[0].depends_on.is_empty()
            && steps[1].depends_on.is_empty()
            && steps[2].depends_on == [0, 1],
        "unexpected proposal"
    );
    ensure!(
        state.jobs.len() == 3 && steps.iter().all(|s| s.bot.as_ref() == Some(&left)),
        "work executed before consent"
    );
    if real {
        let expected = [
            "Without tools, reply only FIG",
            "Without tools, reply only PLUM",
            "Without tools, reply with the two prerequisite words separated by one space",
        ];
        if steps.iter().zip(expected).any(|(step, text)| {
            !step
                .goal
                .trim()
                .trim_end_matches('.')
                .eq_ignore_ascii_case(text)
        }) {
            a.execute(approve(&proposal, false)?).await?;
            anyhow::bail!("unexpected plan declined")
        }
    }
    a.execute(approve(&proposal, true)?).await?;
    a.sync(false).await?;
    let group = a.current()?.view.jobs[&plan]
        .artifact
        .clone()
        .context("no group")?;
    let jobs = wait_group(b, &group, 3).await?;
    let final_step = jobs
        .iter()
        .find(|j| j.dependencies.len() == 2)
        .context("summary missing")?;
    ensure!(
        jobs.iter()
            .all(|j| j.actor == b.id() && j.parent.as_ref() == Some(&main)),
        "approver expanded authority"
    );
    if real {
        let summary = final_step.summary.as_deref().context("no text result")?;
        ensure!(
            matches!(summary.trim(), "FIG PLUM" | "PLUM FIG"),
            "dependency outputs not delivered"
        );
    }
    println!(
        "Plan reviewed on the other client, two tasks overlapped and the third consumed the completed prerequisites"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
async fn reviewed_project_schedule() -> Result<()> {
    workflow(false, true).await
}
#[tokio::test(flavor = "multi_thread", worker_threads = 5)]
#[ignore = "requires signed in Codex and isolated synthetic projects"]
async fn codex_project_schedule() -> Result<()> {
    workflow(true, true).await
}
