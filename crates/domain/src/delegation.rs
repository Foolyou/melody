use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recipient {
    pub project: String,
    pub bot: Option<String>,
    pub node: Option<String>,
    pub note: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Delegation {
    pub parent: String,
    pub common: String,
    pub recipients: Vec<Recipient>,
}

pub struct Preview {
    pub digest: String,
    pub steps: Vec<Step>,
}

impl Delegation {
    pub fn preview(&self, view: &View, actor: &str, now: u64) -> Result<Preview> {
        let grant = view.grant(actor, now)?;
        ensure!(
            grant.role != Role::Viewer
                && grant.permits("codex")
                && view.can_access(grant, &self.parent),
            "unauthorized source"
        );
        let origin = view
            .sessions
            .get(&self.parent)
            .filter(|s| !s.archived)
            .context("missing source")?;
        let lead = origin
            .bot
            .as_ref()
            .filter(|id| view.primary_bot.as_ref() == Some(*id))
            .and_then(|id| view.bots.get(id))
            .context("lead bot required")?;
        ensure!(
            lead.execution.visible(grant) && lead.execution.compatible(&origin.node),
            "lead outside scope"
        );
        ensure!((1..=24).contains(&self.recipients.len()), "select projects");
        if !self.common.is_empty() {
            valid_text(&self.common, 8192)?;
        }
        let mut projects = Set::new();
        let mut steps = Vec::new();
        let mut bindings = Vec::new();
        for target in &self.recipients {
            let project = view
                .projects
                .get(&target.project)
                .filter(|p| grant.may_project(&p.id) && projects.insert(&p.id))
                .context("unauthorized or repeated project")?;
            let bot = match &target.bot {
                Some(id) => Some(
                    view.bots
                        .get(id)
                        .filter(|b| b.project == project.id && b.id != lead.id)
                        .context("invalid project bot")?,
                ),
                None => None,
            };
            let cfg = view.execution(target.bot.as_deref(), grant, target.node.as_deref())?;
            let required = cfg.needs();
            let desired = target.node.as_ref().or(cfg.node.as_ref());
            let node = view.select_node(
                grant,
                &project.id,
                desired.map(String::as_str),
                &required,
                now,
            )?;
            ensure!(!view.verifiers.contains_key(&node), "not an agent");
            let station = &view.nodes[&node];
            bindings.push((
                &project.name,
                bot.map(|b| (&b.id, &b.name, b.version)),
                &station.id,
                &station.name,
                grant.admin().then_some(station.resources.version),
            ));
            let goal = [self.common.trim(), target.note.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n");
            valid_text(&goal, 16384)?;
            steps.push(Step {
                project: project.id.clone(),
                bot: target.bot.clone(),
                node: Some(node),
                required,
                goal,
                depends_on: vec![],
            });
        }
        let digest = checksum(&serde_json::to_vec(&(
            &view.id,
            view.epoch,
            actor,
            &lead.id,
            lead.version,
            &self.parent,
            &bindings,
            &steps,
        ))?);
        Ok(Preview { digest, steps })
    }
}
