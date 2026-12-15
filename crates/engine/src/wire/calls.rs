use super::*;
use link::{Reply, Request, WorkerRequest};
use recovery::Change;

fields!(Selection {
    thread: String => (string, required, tag = "1"),
    version: String => (string, required, tag = "2"),
});
fields!(Native {
    project: String => (string, required, tag = "1"),
    selection: Option<Selection> => (message, optional, tag = "2"),
});
fields!(Poll {
    installed: bool => (bool, required, tag = "1"),
    active: Option<String> => (string, optional, tag = "2"),
});
fields!(Join {
    proof: String => (string, required, tag = "1"),
    name: String => (string, required, tag = "2"),
});
fields!(Invite {
    proof: String => (string, required, tag = "1"),
    until: u64 => (uint64, required, tag = "2"),
});
fields!(Admission {
    candidate: link::Candidate => (message, required, tag = "1"),
    grant: Option<Access> => (message, optional, tag = "2"),
});
fields!(Part {
    payload: String => (string, required, tag = "1"),
    offset: u64 => (uint64, required, tag = "2"),
});
fields!(Inspect {
    command: String => (string, required, tag = "1"),
    epoch: u64 => (uint64, required, tag = "2"),
    expires: u64 => (uint64, required, tag = "3"),
});
fields!(Lease {
    session: String => (string, required, tag = "1"),
    recipient: String => (string, required, tag = "2"),
    until: u64 => (uint64, required, tag = "3"),
    epoch: u64 => (uint64, required, tag = "4"),
});
fields!(Observed {
    state: u32 => (uint32, required, tag = "1"),
    until: u64 => (uint64, required, tag = "2"),
});
fields!(Cursors {
    rows: Vec<replica::live::Cursor> => (message, repeated, tag = "1"),
});
impl Convert<Cursors> for Vec<replica::live::Cursor> {
    fn pack(self) -> Cursors {
        Cursors { rows: self }
    }
    fn unpack(value: Cursors) -> Result<Self> {
        Ok(value.rows)
    }
}
record!(Probe => replica::Probe {
    since: u64 => (uint64, required, tag = "1"),
    epoch: u64 => (uint64, required, tag = "2"),
    from: u64 => (uint64, required, tag = "3"),
    previous: String => (string, required, tag = "4"),
    challenge: String => (string, required, tag = "5"),
    live: Option<Cursors> => (message, optional, tag = "6"),
});

#[derive(Clone, Message)]
#[prost(skip_debug)]
struct ThreadList {
    #[prost(message, repeated, tag = "1")]
    threads: Vec<link::NativeThread>,
}

#[derive(Clone, Message)]
#[prost(skip_debug)]
struct CallFrame {
    #[prost(
        oneof = "Call",
        tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20"
    )]
    item: Option<Call>,
}

#[derive(Clone, Oneof)]
#[prost(skip_debug)]
enum Call {
    #[prost(message, tag = "1")]
    Native(Native),
    #[prost(message, tag = "2")]
    Poll(Poll),
    #[prost(message, tag = "3")]
    Start(Assignment),
    #[prost(message, tag = "4")]
    Unavailable(Assignment),
    #[prost(message, tag = "5")]
    Report(Evidence),
    #[prost(message, tag = "6")]
    Join(Join),
    #[prost(message, tag = "7")]
    Invite(Invite),
    #[prost(message, tag = "8")]
    Admission(Admission),
    #[prost(message, tag = "9")]
    Sync(Probe),
    #[prost(message, tag = "10")]
    Part(Part),
    #[prost(message, tag = "11")]
    Execute(Command),
    #[prost(string, tag = "12")]
    Lookup(String),
    #[prost(message, tag = "13")]
    Inspect(Inspect),
    #[prost(message, tag = "14")]
    Enroll(Box<recovery::Enrollment>),
    #[prost(string, tag = "15")]
    Challenge(String),
    #[prost(message, tag = "16")]
    Rotate(Box<recovery::Claim>),
    #[prost(message, tag = "17")]
    Backup(()),
    #[prost(message, tag = "18")]
    GrantLease(Lease),
    #[prost(message, tag = "19")]
    Observe(()),
    #[prost(message, tag = "20")]
    RevokeLease(()),
}

#[derive(Clone, Message)]
#[prost(skip_debug)]
struct AnswerFrame {
    #[prost(
        oneof = "Answer",
        tags = "1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19"
    )]
    item: Option<Answer>,
}

#[derive(Clone, Oneof)]
#[prost(skip_debug)]
enum Answer {
    #[prost(message, tag = "1")]
    NativeList(ThreadList),
    #[prost(string, tag = "2")]
    Attached(String),
    #[prost(message, tag = "3")]
    Offer(Assignment),
    #[prost(message, tag = "4")]
    Offline(()),
    #[prost(message, tag = "5")]
    Joined(()),
    #[prost(message, tag = "6")]
    Pending(()),
    #[prost(message, tag = "7")]
    Denied(()),
    #[prost(message, tag = "8")]
    Conflict(()),
    #[prost(message, tag = "9")]
    Expired(()),
    #[prost(message, tag = "10")]
    Ok(()),
    #[prost(message, tag = "11")]
    Unchanged(()),
    #[prost(message, tag = "12")]
    Transfer(replica::Transfer),
    #[prost(message, tag = "13")]
    Live(Box<replica::live::Signed>),
    #[prost(bytes = "vec", tag = "14")]
    Page(Vec<u8>),
    #[prost(message, tag = "15")]
    Recorded(Receipt),
    #[prost(message, tag = "16")]
    Missing(()),
    #[prost(message, tag = "17")]
    Witness(Box<recovery::Evidence>),
    #[prost(string, tag = "18")]
    BackedUp(String),
    #[prost(message, tag = "19")]
    Observed(Observed),
}

pub(crate) fn request(input: Request) -> Zeroizing<Vec<u8>> {
    let call = match input {
        Request::Native { project, selection } => Call::Native(Native {
            project,
            selection: selection.map(|(thread, version)| Selection { thread, version }),
        }),
        Request::Worker(op) => match op {
            WorkerRequest::Poll { installed, active } => Call::Poll(Poll { installed, active }),
            WorkerRequest::Start(task) => Call::Start(task.pack()),
            WorkerRequest::Unavailable(task) => Call::Unavailable(task.pack()),
            WorkerRequest::Report(data) => Call::Report(data.pack()),
        },
        Request::Join { proof, name } => Call::Join(Join { proof, name }),
        Request::Invite { proof, until } => Call::Invite(Invite { proof, until }),
        Request::Admission { candidate, grant } => Call::Admission(Admission {
            candidate,
            grant: grant.map(|g| (*g).pack()),
        }),
        Request::Sync(p) => Call::Sync(p.pack()),
        Request::Part { payload, offset } => Call::Part(Part { payload, offset }),
        Request::Execute(cmd) => Call::Execute(cmd.pack()),
        Request::Lookup(id) => Call::Lookup(id),
        Request::Inspect {
            command,
            epoch,
            expires,
        } => Call::Inspect(Inspect {
            command,
            epoch,
            expires,
        }),
        Request::Recovery(change) => match *change {
            Change::Enroll(data) => Call::Enroll(data),
            Change::Challenge(nonce) => Call::Challenge(nonce),
            Change::Rotate(claim) => Call::Rotate(claim),
            Change::Backup => Call::Backup(()),
        },
        #[cfg(windows)]
        Request::Monitor(operation) => {
            use crate::monitor::Operation;
            match operation {
                Operation::Grant {
                    session,
                    recipient,
                    until,
                    epoch,
                } => Call::GrantLease(Lease {
                    session,
                    recipient,
                    until,
                    epoch,
                }),
                Operation::Read => Call::Observe(()),
                Operation::Revoke => Call::RevokeLease(()),
            }
        }
    };
    encode(&CallFrame { item: Some(call) })
}

pub(crate) fn read_request(data: &[u8]) -> Result<Request> {
    Ok(
        match decode::<CallFrame>(data)?.item.context("missing request")? {
            Call::Native(Native { project, selection }) => Request::Native {
                project,
                selection: selection.map(|s| (s.thread, s.version)),
            },
            Call::Poll(Poll { installed, active }) => {
                Request::Worker(WorkerRequest::Poll { installed, active })
            }
            Call::Start(task) => {
                Request::Worker(WorkerRequest::Start(d::Assignment::unpack(task)?))
            }
            Call::Unavailable(task) => {
                Request::Worker(WorkerRequest::Unavailable(d::Assignment::unpack(task)?))
            }
            Call::Report(data) => {
                Request::Worker(WorkerRequest::Report(d::Evidence::unpack(data)?))
            }
            Call::Join(Join { proof, name }) => Request::Join { proof, name },
            Call::Invite(Invite { proof, until }) => Request::Invite { proof, until },
            Call::Admission(Admission { candidate, grant }) => Request::Admission {
                candidate,
                grant: grant.map(d::Grant::unpack).transpose()?.map(Box::new),
            },
            Call::Sync(p) => Request::Sync(replica::Probe::unpack(p)?),
            Call::Part(Part { payload, offset }) => Request::Part { payload, offset },
            Call::Execute(command) => Request::Execute(d::Command::unpack(command)?),
            Call::Lookup(id) => Request::Lookup(id),
            Call::Inspect(Inspect {
                command,
                epoch,
                expires,
            }) => Request::Inspect {
                command,
                epoch,
                expires,
            },
            Call::Enroll(binding) => Request::Recovery(Box::new(Change::Enroll(binding))),
            Call::Challenge(nonce) => Request::Recovery(Box::new(Change::Challenge(nonce))),
            Call::Rotate(claim) => Request::Recovery(Box::new(Change::Rotate(claim))),
            Call::Backup(()) => Request::Recovery(Box::new(Change::Backup)),
            #[cfg(windows)]
            Call::GrantLease(Lease {
                session,
                recipient,
                until,
                epoch,
            }) => Request::Monitor(crate::monitor::Operation::Grant {
                session,
                recipient,
                until,
                epoch,
            }),
            #[cfg(windows)]
            Call::Observe(()) => Request::Monitor(crate::monitor::Operation::Read),
            #[cfg(windows)]
            Call::RevokeLease(()) => Request::Monitor(crate::monitor::Operation::Revoke),
            #[cfg(not(windows))]
            Call::GrantLease(_) | Call::Observe(_) | Call::RevokeLease(_) => {
                anyhow::bail!("requires local Manager")
            }
        },
    )
}
pub(crate) fn reply(output: Reply) -> Zeroizing<Vec<u8>> {
    let item = match output {
        Reply::NativeList(threads) => Answer::NativeList(ThreadList { threads }),
        Reply::Offer(task) => Answer::Offer(task.pack()),
        Reply::Recorded(result) => Answer::Recorded(result.pack()),
        Reply::Offline => Answer::Offline(()),
        Reply::Joined => Answer::Joined(()),
        Reply::Pending => Answer::Pending(()),
        Reply::Denied => Answer::Denied(()),
        Reply::Conflict => Answer::Conflict(()),
        Reply::Expired => Answer::Expired(()),
        Reply::Ok => Answer::Ok(()),
        Reply::Unchanged => Answer::Unchanged(()),
        Reply::Missing => Answer::Missing(()),
        Reply::Page(v) => Answer::Page(v),
        Reply::Attached(v) => Answer::Attached(v),
        Reply::Witness(v) => Answer::Witness(v),
        Reply::Transfer(v) => Answer::Transfer(v),
        Reply::Live(v) => Answer::Live(v),
        Reply::BackedUp(v) => Answer::BackedUp(v),
        #[cfg(windows)]
        Reply::Observed(state, until) => Answer::Observed(Observed {
            state: state.pack(),
            until,
        }),
    };
    encode(&AnswerFrame { item: Some(item) })
}

pub(crate) fn read_reply(data: &[u8]) -> Result<Reply> {
    Ok(
        match decode::<AnswerFrame>(data)?
            .item
            .context("missing response")?
        {
            Answer::NativeList(v) => Reply::NativeList(v.threads),
            Answer::Offer(task) => Reply::Offer(d::Assignment::unpack(task)?),
            Answer::Recorded(result) => Reply::Recorded(d::Receipt::unpack(result)?),
            Answer::Offline(()) => Reply::Offline,
            Answer::Joined(()) => Reply::Joined,
            Answer::Pending(()) => Reply::Pending,
            Answer::Denied(()) => Reply::Denied,
            Answer::Conflict(()) => Reply::Conflict,
            Answer::Expired(()) => Reply::Expired,
            Answer::Ok(()) => Reply::Ok,
            Answer::Unchanged(()) => Reply::Unchanged,
            Answer::Missing(()) => Reply::Missing,
            Answer::Page(v) => Reply::Page(v),
            Answer::Attached(v) => Reply::Attached(v),
            Answer::Witness(v) => Reply::Witness(v),
            Answer::Transfer(v) => Reply::Transfer(v),
            Answer::Live(v) => Reply::Live(v),
            Answer::BackedUp(v) => Reply::BackedUp(v),
            #[cfg(windows)]
            Answer::Observed(v) => Reply::Observed(d::State::unpack(v.state)?, v.until),
            #[cfg(not(windows))]
            Answer::Observed(_) => anyhow::bail!("requires local Manager"),
        },
    )
}
