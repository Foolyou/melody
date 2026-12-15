use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Check {
    Readme,
    Manifest,
    Lockfile,
}
impl Check {
    pub const ALL: [Self; 3] = [Self::Readme, Self::Manifest, Self::Lockfile];
    pub fn capability(self) -> &'static str {
        match self {
            Self::Readme => "verify:readme",
            Self::Manifest => "verify:manifest",
            Self::Lockfile => "verify:lockfile",
        }
    }
    pub fn path(self) -> &'static str {
        match self {
            Self::Readme => "README.md",
            Self::Manifest => "Cargo.toml",
            Self::Lockfile => "Cargo.lock",
        }
    }
    pub fn parse(value: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|c| c.capability() == value)
            .context("unknown check")
    }
    pub fn required(caps: &Set<String>) -> Result<Option<Self>> {
        let mut found = None;
        for task in caps.iter().filter(|name| name.starts_with("verify:")) {
            ensure!(found.is_none() && caps.len() == 1, "one check per step");
            found = Some(Self::parse(task)?);
        }
        Ok(found)
    }
    pub fn step(self, project: &str, bot: Option<String>, node: Option<String>) -> Step {
        Step {
            project: project.to_string(),
            bot,
            node,
            goal: format!("{} · {}", self.capability(), self.path()),
            required: Set::from([self.capability().into()]),
            depends_on: vec![],
        }
    }
}
pub fn valid_commit(version: &str) -> bool {
    matches!(version.len(), 40 | 64)
        && version
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Permit {
    pub node: String,
    pub name: String,
    pub projects: Set<String>,
    pub checks: Set<Check>,
    pub until: u64,
}
impl Permit {
    pub fn validate(&self, v: &View, at: u64) -> Result<()> {
        valid_text(&self.name, 64)?;
        ensure!(
            self.node.len() == 43
                && URL_SAFE_NO_PAD.decode(&self.node)?.len() == 32
                && !v.nodes.contains_key(&self.node)
                && !v.devices.contains_key(&self.node)
                && !v
                    .nodes
                    .values()
                    .any(|n| n.name.eq_ignore_ascii_case(&self.name))
                && !self.projects.is_empty()
                && self.projects.iter().all(|key| v.projects.contains_key(key))
                && !self.checks.is_empty()
                && self.until > at
                && self.until <= at.saturating_add(90 * 86400),
            "invalid verifier grant"
        );
        Ok(())
    }
    pub fn allows(&self, project: &str, check: Check, at: u64) -> bool {
        self.until > at && self.projects.contains(project) && self.checks.contains(&check)
    }
    pub fn capabilities(&self) -> Set<String> {
        self.checks
            .iter()
            .map(|c| c.capability().to_string())
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Assignment {
    pub space: String,
    pub epoch: u64,
    pub job: String,
    pub project: String,
    pub node: String,
    pub commit: String,
    pub check: Check,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Finding {
    Pass,
    Missing,
    Empty,
    Invalid,
    Inconclusive,
}
impl Finding {
    pub fn state(self) -> State {
        match self {
            Self::Pass => State::Complete,
            Self::Inconclusive => State::Unconfirmed,
            _ => State::Failed,
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Self::Pass => "通过 · Passed",
            Self::Missing => "目标版本缺少文件 · Missing from commit",
            Self::Empty => "文件为空 · Empty file",
            Self::Invalid => "内容验证未通过 · Invalid content",
            Self::Inconclusive => "未取得可验证的结果 · Result unconfirmed",
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub task: Assignment,
    pub finding: Finding,
    pub blob: Option<String>,
    pub finished: u64,
}
impl Evidence {
    pub fn digest(&self) -> String {
        checksum(&serde_json::to_vec(self).expect("serializable evidence"))
    }
}

impl View {
    pub fn register(&mut self, permit: Permit, at: u64) -> Result<String> {
        permit.validate(self, at)?;
        let node = permit.node.clone();
        self.nodes.insert(
            node.clone(),
            Node {
                id: node.clone(),
                name: permit.name.clone(),
                platform: "Windows".into(),
                available: false,
                preferred: false,
                capabilities: permit.capabilities(),
                last_seen: 0,
                resources: Default::default(),
                agent_issue: None,
            },
        );
        self.verifiers.insert(node.clone(), permit);
        Ok(node)
    }
    pub fn permits(&self, node: &str, project: &str, required: &Set<String>, at: u64) -> bool {
        let Ok(check) = Check::required(required) else {
            return false;
        };
        self.verifiers
            .get(node)
            .is_none_or(|p| check.is_some_and(|c| p.allows(project, c, at)))
    }
    pub fn assignment(&self, id: &str, at: u64) -> Result<Assignment> {
        let job = self.jobs.get(id).context("unknown check")?;
        self.check_job(job, at)?;
        ensure!(valid_commit(&job.target), "commit required");
        let session = &self.sessions[&job.session];
        Ok(Assignment {
            space: self.id.clone(),
            epoch: self.epoch,
            job: job.id.clone(),
            project: session.project.clone(),
            node: job.node.clone(),
            commit: job.target.clone(),
            check: Check::required(&job.required)?.context("not a verification")?,
        })
    }
    pub fn confirm_assignment(&self, node: &str, task: &Assignment, at: u64) -> Result<()> {
        ensure!(
            task.node == node
                && self.assignment(&task.job, at)? == *task
                && self.runnable(node, at).contains(&task.job),
            "assignment no longer eligible"
        );
        Ok(())
    }
    pub fn report(&mut self, actor: &str, result: &Evidence, at: u64) -> Result<()> {
        let task = &result.task;
        ensure!(
            task.node == actor
                && self.assignment(&task.job, at)? == *task
                && result.finished <= at.saturating_add(30)
                && result.finished.saturating_add(30) >= self.jobs[&task.job].created
                && result.blob.as_ref().is_none_or(|hash| valid_commit(hash))
                && (result.finding != Finding::Pass || result.blob.is_some()),
            "report outside assignment"
        );
        let job = &self.jobs[&task.job];
        if let Some(existing) = &job.evidence {
            ensure!(existing == result, "conflicting report");
            return Ok(());
        }
        ensure!(
            matches!(job.state, State::Running | State::Unconfirmed),
            "check not started"
        );
        let detail = format!(
            "{} · {} · {}",
            task.check.path(),
            &task.commit[..12],
            result.finding.description()
        );
        self.transition(
            &task.job,
            result.finding.state(),
            &detail,
            Some(result.digest()),
            at,
        )?;
        self.jobs.get_mut(&task.job).unwrap().evidence = Some(result.clone());
        Ok(())
    }
    pub fn expire_workers(&mut self, at: u64) -> bool {
        let mut changed = false;
        for (key, permit) in &self.verifiers {
            let Some(node) = self.nodes.get_mut(key) else {
                continue;
            };
            if node.available && (node.last_seen.saturating_add(8) < at || permit.until <= at) {
                node.available = false;
                changed = true;
            }
        }
        let mut shifts = vec![];
        for job in self.jobs.values() {
            let denied = self.epoch != job.epoch || self.grant(&job.actor, at).is_err();
            let cause = self
                .nodes
                .get(&job.node)
                .map_or(Some("找不到设备 · Missing node"), |n| {
                    n.unavailable(&job.required, at)
                });
            let offline = cause.is_some()
                && (self.verifiers.contains_key(&job.node) || job.state == State::Queued);
            let blocked_dependency = job.dependencies.iter().any(|k| {
                self.jobs
                    .get(k)
                    .is_none_or(|prior| matches!(prior.state, State::Stopped | State::Failed))
            });
            if job.state == State::Approval
                && job.proposal.is_some()
                && (denied
                    || self
                        .sessions
                        .get(&job.session)
                        .and_then(|s| s.approval.as_ref())
                        .is_none_or(|a| a.expires <= at))
            {
                shifts.push((job.id.clone(), State::Stopped, "方案已失效 · Plan expired"));
            } else if job.state == State::Queued && (denied || offline || blocked_dependency) {
                let reason = if denied {
                    "授权已变化 · Authorization changed"
                } else {
                    cause.unwrap_or("依赖步骤未通过 · Dependency failed")
                };
                shifts.push((job.id.clone(), State::Blocked, reason));
            } else if job.state == State::Running && (denied || offline) {
                shifts.push((
                    job.id.clone(),
                    State::Unconfirmed,
                    "执行记录待核对 · Reconcile original run",
                ));
            }
        }
        for (key, state, message) in shifts {
            if self.transition(&key, state, message, None, at).is_ok() {
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
        }
        changed
    }
}
