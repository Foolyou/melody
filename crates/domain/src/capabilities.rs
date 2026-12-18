use super::*;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resources {
    pub version: u64,
    pub declared: Set<String>,
    pub disabled: Set<String>,
}
impl Resources {
    pub(crate) fn empty(&self) -> bool {
        self.version == 0 && self.declared.is_empty() && self.disabled.is_empty()
    }
    pub fn valid_label(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 32
            && s.as_bytes()[0].is_ascii_lowercase()
            && s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && !matches!(s, "codex" | "windows" | "linux" | "sample")
    }
    fn validate(&self, node: &Node) -> Result<()> {
        ensure!(
            self.version == node.resources.version,
            "configuration changed"
        );
        ensure!(
            self.declared.len() <= 24 && self.declared.iter().all(|s| Self::valid_label(s)),
            "invalid resource labels"
        );
        ensure!(
            self.disabled
                .iter()
                .all(|key| node.capabilities.contains(key)
                    || node.resources.disabled.contains(key)
                    || key == "codex"),
            "unknown resource"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AgentIssue {
    Missing,
    SignIn,
    Unknown,
}
impl AgentIssue {
    pub fn message(self) -> &'static str {
        match self {
            Self::Missing => "找不到 Codex 或未能启动 · Codex could not start",
            Self::SignIn => "请在工作站登录 Codex · Sign in to Codex on the workstation",
            Self::Unknown => "无法核对 Codex 状态 · Codex status unknown",
        }
    }
}

impl Node {
    pub fn configured(&self, capability: &str) -> bool {
        !self.resources.disabled.contains(capability)
    }
    pub fn usable(&self) -> Set<String> {
        self.capabilities
            .difference(&self.resources.disabled)
            .cloned()
            .collect()
    }
    pub fn current(&self, at: u64) -> bool {
        self.available
            && self.last_seen <= at.saturating_add(30)
            && self.last_seen.saturating_add(60) >= at
    }
    pub fn unavailable(&self, required: &Set<String>, at: u64) -> Option<&'static str> {
        if !self.available {
            return Some("设备离线或资源不可用 · Node offline or unavailable");
        }
        if !self.current(at) {
            return Some("设备状态过旧，等待重新核对 · Stale node status");
        }
        if !required.is_disjoint(&self.resources.disabled) {
            return Some("所需能力在此工作区已停用 · Capability disabled in this space");
        }
        if required.contains("codex")
            && let Some(issue) = self.agent_issue
        {
            return Some(issue.message());
        }
        if required
            .difference(&self.capabilities)
            .any(|cap| self.resources.declared.contains(cap))
        {
            return Some("手动登记的资源尚未验证 · Declared resource not verified");
        }
        if !required.is_subset(&self.capabilities) {
            return Some("当前设备缺少所需能力 · Required capabilities unavailable together");
        }
        None
    }
    pub fn ready(&self, required: &Set<String>, at: u64) -> bool {
        self.unavailable(required, at).is_none()
    }
}

impl View {
    pub(crate) fn configure_node(
        &mut self,
        id: &str,
        settings: &Resources,
        preferred: bool,
        at: u64,
    ) -> Result<String> {
        let node = self.nodes.get(id).context("unknown node")?;
        settings.validate(node)?;
        ensure!(
            !self.verifiers.contains_key(id) || !settings.disabled.contains("codex"),
            "not an agent endpoint"
        );
        ensure!(
            !self.jobs.values().any(|job| job.node == id
                && job.state.busy()
                && job.state != State::Queued
                && !job.required.is_disjoint(&settings.disabled)),
            "resource in use"
        );
        if preferred && !node.preferred {
            for other in self.nodes.values_mut().filter(|other| other.preferred) {
                other.preferred = false;
                other.resources.version = other
                    .resources
                    .version
                    .checked_add(1)
                    .context("configuration limit")?;
            }
        }
        let node = self.nodes.get_mut(id).context("unknown node")?;
        node.preferred = preferred;
        node.resources = settings.clone();
        node.resources.version = settings
            .version
            .checked_add(1)
            .context("configuration limit")?;
        self.expire_workers(at);
        Ok(id.into())
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Execution {
    pub node: Option<String>,
    pub required: Set<String>,
}
impl Execution {
    pub(crate) fn empty(&self) -> bool {
        self.node.is_none() && self.required.is_empty()
    }
    pub fn visible(&self, grant: &Grant) -> bool {
        self.node.as_ref().is_none_or(|key| grant.may_node(key))
            && grant.permits_all(&self.required)
    }
    pub fn compatible(&self, node: &str) -> bool {
        self.node.as_ref().is_none_or(|key| key == node)
    }
    pub fn needs(&self) -> Set<String> {
        let mut set = self.required.clone();
        set.insert("codex".into());
        set
    }
}

impl View {
    pub fn execution_choices(&self, selected: Option<&str>) -> Set<String> {
        self.nodes
            .values()
            .filter(|n| !self.verifiers.contains_key(&n.id) && selected.is_none_or(|k| k == n.id))
            .flat_map(|n| n.capabilities.union(&n.resources.declared))
            .filter(|c| c.as_str() != "codex" && !c.starts_with("verify:"))
            .cloned()
            .collect()
    }
    pub(crate) fn set_execution(
        &mut self,
        id: &str,
        version: u64,
        next: &Execution,
    ) -> Result<String> {
        let current = self.bots.get(id).context("unknown bot")?;
        ensure!(version == current.version, "bot settings changed");
        ensure!(
            next.node
                .as_ref()
                .is_none_or(|k| self.nodes.contains_key(k) && !self.verifiers.contains_key(k)),
            "agent not available on verifier"
        );
        ensure!(
            next.required.len() <= 15
                && next
                    .required
                    .is_subset(&self.execution_choices(next.node.as_deref())),
            "unsupported requirements"
        );
        ensure!(
            !self
                .sessions
                .values()
                .any(|s| s.bot.as_deref() == Some(id) && s.state.busy()),
            "bot in use"
        );
        let bot = self.bots.get_mut(id).unwrap();
        bot.execution = next.clone();
        bot.version += 1;
        Ok(id.to_owned())
    }
    pub(crate) fn execution(
        &self,
        bot: Option<&str>,
        grant: &Grant,
        desired: Option<&str>,
    ) -> Result<Execution> {
        let Some(id) = bot else {
            return Ok(Execution::default());
        };
        let config = self.bots.get(id).context("missing bot")?;
        ensure!(
            grant.may_project(&config.project) && config.execution.visible(grant),
            "bot outside grant"
        );
        ensure!(
            desired.is_none_or(|n| config.execution.compatible(n)),
            "requested node conflicts with bot"
        );
        Ok(config.execution.clone())
    }
}
