use super::*;

enumeration!(d::Role { Viewer = 1, Operator = 2, Owner = 3 });
enumeration!(d::Check { Readme = 1, Manifest = 2, Lockfile = 3 });
enumeration!(d::Finding { Pass = 1, Missing = 2, Empty = 3, Invalid = 4, Inconclusive = 5 });
enumeration!(d::Author { User = 1, Agent = 2, System = 3 });
enumeration!(d::AgentIssue { Missing = 1, SignIn = 2, Unknown = 3 });
enumeration!(d::State {
    Idle = 1, Queued = 2, Running = 3, Input = 4, Approval = 5, Complete = 6,
    Failed = 7, Blocked = 8, Unconfirmed = 9, Stopped = 10,
});

fields!(Capabilities {
    items: Vec<String> => (string, repeated, tag = "1"),
});
impl Convert<Capabilities> for BTreeSet<String> {
    fn pack(self) -> Capabilities {
        Capabilities { items: self.pack() }
    }
    fn unpack(value: Capabilities) -> Result<Self> {
        Convert::unpack(value.items)
    }
}
record!(Access => d::Grant {
    device: String => (string, required, tag = "1"),
    name: String => (string, required, tag = "2"),
    role: u32 => (uint32, required, tag = "3"),
    projects: Vec<String> => (string, repeated, tag = "4"),
    nodes: Vec<String> => (string, repeated, tag = "5"),
    capabilities: Option<Capabilities> => (message, optional, tag = "6"),
    until: u64 => (uint64, required, tag = "7"),
});

record!(Execution => d::Execution {
    node: Option<String> => (string, optional, tag = "1"),
    required: Vec<String> => (string, repeated, tag = "2"),
});

record!(Resources => d::Resources {
    version: u64 => (uint64, required, tag = "1"),
    declared: Vec<String> => (string, repeated, tag = "2"),
    disabled: Vec<String> => (string, repeated, tag = "3"),
});

record!(Target => d::Target {
    generation: u64 => (uint64, required, tag = "1"),
    turn: Option<String> => (string, optional, tag = "2"),
});

record!(Recipient => d::Recipient {
    project: String => (string, required, tag = "1"),
    bot: Option<String> => (string, optional, tag = "2"),
    node: Option<String> => (string, optional, tag = "3"),
    note: String => (string, required, tag = "4"),
});

record!(Delegation => d::Delegation {
    parent: String => (string, required, tag = "1"),
    common: String => (string, required, tag = "2"),
    recipients: Vec<Recipient> => (message, repeated, tag = "3"),
});

record!(Step => d::Step {
    project: String => (string, required, tag = "1"),
    bot: Option<String> => (string, optional, tag = "2"),
    node: Option<String> => (string, optional, tag = "3"),
    required: Vec<String> => (string, repeated, tag = "4"),
    goal: String => (string, required, tag = "5"),
    depends_on: Vec<u64> => (uint64, repeated, tag = "6"),
});

record!(Permit => d::Permit {
    node: String => (string, required, tag = "1"),
    name: String => (string, required, tag = "2"),
    projects: Vec<String> => (string, repeated, tag = "3"),
    checks: Vec<u32> => (uint32, repeated, tag = "4"),
    until: u64 => (uint64, required, tag = "5"),
});

record!(Assignment => d::Assignment {
    space: String => (string, required, tag = "1"),
    epoch: u64 => (uint64, required, tag = "2"),
    job: String => (string, required, tag = "3"),
    project: String => (string, required, tag = "4"),
    node: String => (string, required, tag = "5"),
    commit: String => (string, required, tag = "6"),
    check: u32 => (uint32, required, tag = "7"),
});

record!(Evidence => d::Evidence {
    task: Assignment => (message, required, tag = "1"),
    finding: u32 => (uint32, required, tag = "2"),
    blob: Option<String> => (string, optional, tag = "3"),
    finished: u64 => (uint64, required, tag = "4"),
});

record!(Receipt => d::Receipt {
    command: String => (string, required, tag = "1"),
    object: String => (string, required, tag = "2"),
    version: u64 => (uint64, required, tag = "3"),
    when: u64 => (uint64, required, tag = "4"),
});

record!(Project => d::Project {
    id: String => (string, required, tag = "1"),
    name: String => (string, required, tag = "2"),
    directory: String => (string, required, tag = "3"),
});

record!(Bot => d::Bot {
    id: String => (string, required, tag = "1"),
    project: String => (string, required, tag = "2"),
    name: String => (string, required, tag = "3"),
    background: String => (string, required, tag = "4"),
    decisions: Vec<String> => (string, repeated, tag = "5"),
    execution: Execution => (message, required, tag = "6"),
    main: Option<String> => (string, optional, tag = "7"),
    version: u64 => (uint64, required, tag = "8"),
});

record!(Node => d::Node {
    id: String => (string, required, tag = "1"),
    name: String => (string, required, tag = "2"),
    platform: String => (string, required, tag = "3"),
    available: bool => (bool, required, tag = "4"),
    capabilities: Vec<String> => (string, repeated, tag = "5"),
    preferred: bool => (bool, required, tag = "6"),
    last_seen: u64 => (uint64, required, tag = "7"),
    resources: Resources => (message, required, tag = "8"),
    agent_issue: Option<u32> => (uint32, optional, tag = "9"),
});

record!(ChatMessage => d::Message {
    id: String => (string, required, tag = "1"),
    seq: u64 => (uint64, required, tag = "2"),
    time: u64 => (uint64, required, tag = "3"),
    author: u32 => (uint32, required, tag = "4"),
    body: String => (string, required, tag = "5"),
    device: String => (string, required, tag = "6"),
});

record!(Draft => d::Draft {
    target: Target => (message, required, tag = "1"),
    version: u64 => (uint64, required, tag = "2"),
    device: String => (string, required, tag = "3"),
    body: String => (string, required, tag = "4"),
    time: u64 => (uint64, required, tag = "5"),
});

record!(Approval => d::Approval {
    id: String => (string, required, tag = "1"),
    turn: String => (string, required, tag = "2"),
    action: String => (string, required, tag = "3"),
    detail: String => (string, required, tag = "4"),
    expires: u64 => (uint64, required, tag = "5"),
    issued: u64 => (uint64, required, tag = "6"),
    epoch: u64 => (uint64, required, tag = "7"),
});

record!(Session => d::Session {
    id: String => (string, required, tag = "1"),
    project: String => (string, required, tag = "2"),
    node: String => (string, required, tag = "3"),
    title: String => (string, required, tag = "4"),
    bot: Option<String> => (string, optional, tag = "5"),
    manually_assigned: bool => (bool, required, tag = "6"),
    thread: Option<String> => (string, optional, tag = "7"),
    native: bool => (bool, required, tag = "8"),
    turn: Option<String> => (string, optional, tag = "9"),
    state: u32 => (uint32, required, tag = "10"),
    approval: Option<Approval> => (message, optional, tag = "11"),
    messages: Vec<ChatMessage> => (message, repeated, tag = "12"),
    drafts: Vec<Draft> => (message, repeated, tag = "13"),
    read: u64 => (uint64, required, tag = "14"),
    updated: u64 => (uint64, required, tag = "15"),
    archived: bool => (bool, required, tag = "16"),
    current_job: Option<String> => (string, optional, tag = "17"),
    generation: u64 => (uint64, required, tag = "18"),
});

record!(Proposal => d::Proposal {
    bot: String => (string, required, tag = "1"),
    version: u64 => (uint64, required, tag = "2"),
    steps: Vec<Step> => (message, repeated, tag = "3"),
});

record!(Job => d::Job {
    id: String => (string, required, tag = "1"),
    actor: String => (string, required, tag = "2"),
    epoch: u64 => (uint64, required, tag = "3"),
    session: String => (string, required, tag = "4"),
    node: String => (string, required, tag = "5"),
    prompt: String => (string, required, tag = "6"),
    target: String => (string, required, tag = "7"),
    dependencies: Vec<String> => (string, repeated, tag = "8"),
    required: Vec<String> => (string, repeated, tag = "9"),
    state: u32 => (uint32, required, tag = "10"),
    artifact: Option<String> => (string, optional, tag = "11"),
    evidence: Option<Evidence> => (message, optional, tag = "12"),
    proposal: Option<Proposal> => (message, optional, tag = "13"),
    summary: Option<String> => (string, optional, tag = "14"),
    start_seq: u64 => (uint64, required, tag = "15"),
    reason: String => (string, required, tag = "16"),
    group: String => (string, required, tag = "17"),
    parent: Option<String> => (string, optional, tag = "18"),
    created: u64 => (uint64, required, tag = "19"),
});

record!(View => d::View {
    id: String => (string, required, tag = "1"),
    name: String => (string, required, tag = "2"),
    revision: u64 => (uint64, required, tag = "3"),
    epoch: u64 => (uint64, required, tag = "4"),
    primary_bot: Option<String> => (string, optional, tag = "5"),
    retention_days: u64 => (uint64, required, tag = "6"),
    retention_version: u64 => (uint64, required, tag = "7"),
    protected: bool => (bool, required, tag = "8"),
    protected_at: u64 => (uint64, required, tag = "9"),
    projects: BTreeMap<String, Project> => (btree_map = "string, message", tag = "10"),
    nodes: BTreeMap<String, Node> => (btree_map = "string, message", tag = "11"),
    verifiers: BTreeMap<String, Permit> => (btree_map = "string, message", tag = "12"),
    bots: BTreeMap<String, Bot> => (btree_map = "string, message", tag = "13"),
    sessions: BTreeMap<String, Session> => (btree_map = "string, message", tag = "14"),
    devices: BTreeMap<String, Access> => (btree_map = "string, message", tag = "15"),
    jobs: BTreeMap<String, Job> => (btree_map = "string, message", tag = "16"),
    removed: Vec<String> => (string, repeated, tag = "17"),
});

record!(Patch => replica::Delta {
    view: View => (message, required, tag = "1"),
    retained: BTreeMap<String, u64> => (btree_map = "string, uint64", tag = "2"),
    jobs: Vec<String> => (string, repeated, tag = "3"),
    pending: Vec<link::Candidate> => (message, repeated, tag = "4"),
});
