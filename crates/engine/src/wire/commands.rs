use super::*;

macro_rules! operations {
    ($($tag:literal $name:ident { $($key:ident : $ty:ty => ($($attr:tt)*),)* })+) => {
        $(fields!($name { $($key: $ty => ($($attr)*),)* });)+

        #[derive(Clone, PartialEq, Oneof)]
        #[prost(skip_debug)]
        pub(super) enum Action {
            $(
                #[prost(message, tag = $tag)]
                $name($name),
            )+
        }

        impl Convert<Option<Action>> for d::Action {
            fn pack(self) -> Option<Action> {
                Some(match self {
                    $(
                        Self::$name { $($key,)* } => Action::$name($name {
                            $($key: $key.pack(),)*
                        }),
                    )+
                })
            }
            fn unpack(value: Option<Action>) -> Result<Self> {
                Ok(match value.context("missing action")? {
                    $(
                        Action::$name(v) => Self::$name {
                            $($key: Convert::unpack(v.$key)?,)*
                        },
                    )+
                })
            }
        }
    }
}

record!(Command => d::Command {
    id: String => (string, required, tag = "1"),
    space: String => (string, required, tag = "2"),
    epoch: u64 => (uint64, required, tag = "3"),
    issued: u64 => (uint64, required, tag = "4"),
    expires: u64 => (uint64, required, tag = "5"),
    action: Option<Action> => (oneof = "Action", tags = "10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35"),
});

operations! {
    "10" Create {
        project: String => (string, required, tag = "1"),
        node: String => (string, required, tag = "2"),
        title: String => (string, required, tag = "3"),
        bot: Option<String> => (string, optional, tag = "4"),
    }
    "11" Send {
        session: String => (string, required, tag = "1"),
        text: String => (string, required, tag = "2"),
        generation: u64 => (uint64, required, tag = "3"),
        turn: Option<String> => (string, optional, tag = "4"),
    }
    "12" Stop {
        session: String => (string, required, tag = "1"),
        turn: String => (string, required, tag = "2"),
    }
    "13" Decide {
        session: String => (string, required, tag = "1"),
        approval: String => (string, required, tag = "2"),
        fingerprint: String => (string, required, tag = "3"),
        allow: bool => (bool, required, tag = "4"),
    }
    "14" Read {
        session: String => (string, required, tag = "1"),
        seq: u64 => (uint64, required, tag = "2"),
    }
    "15" Draft {
        session: String => (string, required, tag = "1"),
        target: Target => (message, required, tag = "2"),
        base: u64 => (uint64, required, tag = "3"),
        body: String => (string, required, tag = "4"),
    }
    "16" Associate {
        session: String => (string, required, tag = "1"),
        bot: Option<String> => (string, optional, tag = "2"),
    }
    "17" Main {
        bot: String => (string, required, tag = "1"),
        session: Option<String> => (string, optional, tag = "2"),
    }
    "18" SetExecution {
        bot: String => (string, required, tag = "1"),
        version: u64 => (uint64, required, tag = "2"),
        execution: Execution => (message, required, tag = "3"),
    }
    "19" ConfigureBot {
        bot: String => (string, required, tag = "1"),
        version: u64 => (uint64, required, tag = "2"),
        background: String => (string, required, tag = "3"),
        name: String => (string, required, tag = "4"),
    }
    "20" Remember {
        bot: String => (string, required, tag = "1"),
        version: u64 => (uint64, required, tag = "2"),
        decision: String => (string, required, tag = "3"),
    }
    "21" Primary {
        bot: Option<String> => (string, optional, tag = "1"),
    }
    "22" NewBot {
        project: String => (string, required, tag = "1"),
        name: String => (string, required, tag = "2"),
        background: String => (string, required, tag = "3"),
    }
    "23" Archive {
        session: String => (string, required, tag = "1"),
        archived: bool => (bool, required, tag = "2"),
    }
    "24" Delete {
        session: String => (string, required, tag = "1"),
    }
    "25" Retention {
        days: u64 => (uint64, required, tag = "1"),
        version: u64 => (uint64, required, tag = "2"),
    }
    "26" Propose {
        session: String => (string, required, tag = "1"),
        goal: String => (string, required, tag = "2"),
    }
    "27" Delegate {
        request: Delegation => (message, required, tag = "1"),
        reviewed: String => (string, required, tag = "2"),
    }
    "28" Plan {
        parent: String => (string, required, tag = "1"),
        version: String => (string, required, tag = "2"),
        steps: Vec<Step> => (message, repeated, tag = "3"),
    }
    "29" Retry {
        job: String => (string, required, tag = "1"),
        target: String => (string, required, tag = "2"),
    }
    "30" ConfigureNode {
        node: String => (string, required, tag = "1"),
        resources: Resources => (message, required, tag = "2"),
        preferred: bool => (bool, required, tag = "3"),
    }
    "31" Register {
        permit: Permit => (message, required, tag = "1"),
    }
    "32" DisableVerifier {
        node: String => (string, required, tag = "1"),
    }
    "33" Grant {
        grant: Access => (message, required, tag = "1"),
    }
    "34" Revoke {
        device: String => (string, required, tag = "1"),
    }
    "35" OpenProject {
        node: String => (string, required, tag = "1"),
        directory: String => (string, required, tag = "2"),
        name: String => (string, required, tag = "3"),
    }
}
