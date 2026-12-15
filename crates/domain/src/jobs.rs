use super::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Step {
    pub project: String,
    pub bot: Option<String>,
    pub node: Option<String>,
    pub required: Set<String>,
    pub goal: String,
    pub depends_on: Vec<usize>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub actor: String,
    pub epoch: u64,
    pub session: String,
    pub node: String,
    pub prompt: String,
    pub target: String,
    pub dependencies: Set<String>,
    pub required: Set<String>,
    pub state: State,
    pub artifact: Option<String>,
    #[serde(default)]
    pub evidence: Option<Evidence>,
    #[serde(default)]
    pub proposal: Option<Proposal>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub start_seq: u64,
    pub reason: String,
    pub group: String,
    pub parent: Option<String>,
    pub created: u64,
}
impl Job {
    pub fn direct(session: &Session, actor: &str, epoch: u64, prompt: String, at: u64) -> Self {
        Self {
            id: id(),
            actor: actor.into(),
            epoch,
            session: session.id.clone(),
            node: session.node.clone(),
            prompt,
            target: String::new(),
            dependencies: Set::new(),
            required: Set::from(["codex".into()]),
            state: State::Queued,
            artifact: None,
            evidence: None,
            proposal: None,
            summary: None,
            start_seq: session.messages.last().map_or(0, |m| m.seq),
            reason: String::new(),
            group: id(),
            parent: None,
            created: at,
        }
    }
}
impl View {
    pub fn select_node(
        &self,
        grant: &Grant,
        project: &str,
        desired: Option<&str>,
        required: &Set<String>,
        at: u64,
    ) -> Result<String> {
        ensure!(
            grant.may_project(project) && grant.permits_all(required),
            "capability outside grant"
        );
        let candidates = self.nodes.values().filter(|n| {
            grant.may_node(&n.id)
                && desired.is_none_or(|d| d == n.id)
                && self.permits(&n.id, project, required, at)
        });
        Ok(candidates
            .min_by_key(|n| {
                (
                    !n.ready(required, at),
                    !required.is_subset(&n.capabilities),
                    !required.is_disjoint(&n.resources.disabled),
                    !n.preferred,
                    &n.id,
                )
            })
            .context("no authorized execution node")?
            .id
            .clone())
    }
    pub(crate) fn plan(
        &mut self,
        grant: &Grant,
        parent: &str,
        version: &str,
        steps: &[Step],
        at: u64,
    ) -> Result<String> {
        valid_text(version, 160)?;
        ensure!((1..=24).contains(&steps.len()), "invalid step count");
        ensure!(self.can_access(grant, parent), "unknown origin");
        let source = self
            .sessions
            .get(parent)
            .filter(|s| !s.archived)
            .context("unknown origin")?;
        let bot = source.bot.as_ref().context("delegation requires a bot")?;
        let multi = self.primary_bot.as_ref() == Some(bot);
        self.execution(Some(bot), grant, Some(&source.node))?;
        let project = source.project.clone();
        let group = id();
        let mut deps: Vec<String> = vec![];
        for (i, step) in steps.iter().enumerate() {
            valid_text(&step.goal, 32768)?;
            ensure!(
                (multi || project == step.project)
                    && grant.may_project(&step.project)
                    && self.projects.contains_key(&step.project),
                "delegation exceeds project"
            );
            ensure!(
                step.depends_on.iter().all(|idx| *idx < i),
                "invalid dependency"
            );
            if let Some(b) = &step.bot {
                ensure!(
                    self.bots
                        .get(b)
                        .is_some_and(|bot| bot.project == step.project),
                    "bot outside project"
                );
            }
            let mut required = step.required.clone();
            ensure!(
                required.len() <= 16 && required.iter().all(|x| valid_text(x, 80).is_ok()),
                "invalid capability"
            );
            let mut desired = step.node.clone();
            if Check::required(&required)?.is_some() {
                ensure!(valid_commit(version), "verification needs a full commit");
                if let Some(bot) = &step.bot {
                    self.execution(Some(bot), grant, None)?;
                }
            } else {
                let cfg = self.execution(step.bot.as_deref(), grant, desired.as_deref())?;
                required.extend(cfg.needs());
                ensure!(required.len() <= 16, "excessive requirements");
                desired = desired.or(cfg.node);
            }
            let node = self.select_node(grant, &step.project, desired.as_deref(), &required, at)?;
            let mut child = Session::new(
                &step.project,
                &node,
                &step.goal.chars().take(52).collect::<String>(),
                at,
            );
            child.bot = step.bot.clone();
            child.add(Author::User, step.goal.clone(), &grant.device, at);
            let mut job = Job::direct(&child, &grant.device, self.epoch, step.goal.clone(), at);
            job.target = version.into();
            job.required = required;
            job.group = group.clone();
            job.parent = Some(parent.into());
            job.dependencies = step
                .depends_on
                .iter()
                .map(|idx| deps[*idx].clone())
                .collect();
            if let Some(reason) = self.nodes[&node].unavailable(&job.required, at) {
                job.state = State::Blocked;
                job.reason = reason.into();
            }
            child.generation = 1;
            child.current_job = Some(job.id.clone());
            child.state = job.state;
            deps.push(job.id.clone());
            self.sessions.insert(child.id.clone(), child);
            self.jobs.insert(job.id.clone(), job);
        }
        Ok(group)
    }
    pub fn runnable(&self, node: &str, at: u64) -> Vec<String> {
        self.jobs
            .values()
            .filter(|job| {
                job.node == node
                    && job.state == State::Queued
                    && job.dependencies.iter().all(|key| {
                        self.jobs.get(key).is_some_and(|prior| {
                            prior.state == State::Complete && prior.target == job.target
                        })
                    })
                    && self.check_job(job, at).is_ok()
            })
            .map(|j| j.id.clone())
            .collect()
    }
    pub fn check_job(&self, job: &Job, at: u64) -> Result<()> {
        let grant = self.grant(&job.actor, at)?;
        let session = self
            .sessions
            .get(&job.session)
            .context("session unavailable")?;
        ensure!(
            grant.role != Role::Viewer
                && self.epoch == job.epoch
                && grant.allows(session)
                && grant.permits_all(&job.required)
                && job.node == session.node
                && self.permits(&job.node, &session.project, &job.required, at)
                && job.parent.as_ref().is_none_or(|parent| self
                    .sessions
                    .get(parent)
                    .is_some_and(|origin| grant.allows(origin))),
            "permission changed"
        );
        ensure!(
            self.nodes
                .get(&job.node)
                .is_some_and(|n| n.ready(&job.required, at)),
            "environment unavailable"
        );
        if job.required.contains("codex") {
            let cfg = self.execution(session.bot.as_deref(), grant, Some(&job.node))?;
            ensure!(
                cfg.required.is_subset(&job.required),
                "bot requirements changed"
            );
        }
        ensure!(session.current_job.as_ref() == Some(&job.id), "stale job");
        Ok(())
    }
    pub fn transition(
        &mut self,
        job: &str,
        next: State,
        reason: &str,
        artifact: Option<String>,
        at: u64,
    ) -> Result<()> {
        let j = self.jobs.get_mut(job).context("unknown job")?;
        ensure!(
            j.state.busy() || j.state == State::Blocked && next == State::Queued,
            "job already terminated"
        );
        let session = self
            .sessions
            .get_mut(&j.session)
            .context("unknown session")?;
        ensure!(
            session.current_job.as_deref() == Some(job),
            "target changed"
        );
        if next == State::Blocked {
            ensure!(
                matches!(j.state, State::Queued | State::Blocked),
                "attempted work cannot become unstarted"
            );
        }
        if next == State::Queued {
            ensure!(j.state == State::Blocked, "only blocked work can retry");
        }
        if next == State::Complete && j.parent.is_some() {
            j.summary = session
                .messages
                .iter()
                .rev()
                .find(|m| m.seq > j.start_seq && m.author == Author::Agent)
                .map(|m| m.body.chars().take(4096).collect());
        }
        j.state = next;
        j.reason = reason.into();
        j.artifact = artifact;
        session.state = next;
        session.updated = at;
        if !next.busy() || next == State::Unconfirmed {
            session.turn = None;
            session.approval = None;
            if !reason.is_empty() {
                session.add(Author::System, reason.into(), &j.node, at);
            }
        }
        self.revision += 1;
        Ok(())
    }
    pub fn recover_uncertain(&mut self, at: u64) {
        let jobs: Vec<_> = self
            .jobs
            .values()
            .filter(|j| matches!(j.state, State::Running | State::Input | State::Approval))
            .map(|j| j.id.clone())
            .collect();
        for job in jobs {
            if let Some(s) = self.sessions.get_mut(&self.jobs[&job].session) {
                s.approval = None;
            }
            let _ = self.transition(
                &job,
                State::Unconfirmed,
                "lost runtime connection",
                None,
                at,
            );
        }
    }
}
