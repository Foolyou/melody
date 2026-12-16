use crate::{domain as d, link, recovery, replica};
use anyhow::{Context, Result, ensure};
use prost::{Message, Oneof};
use std::collections::{BTreeMap, BTreeSet};
use zeroize::Zeroizing;

pub(crate) const VERSION: u32 = 2;

pub(crate) fn encode<T: Message>(message: &T) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(message.encode_to_vec())
}

pub(crate) fn decode<T: Message + Default>(data: &[u8]) -> Result<T> {
    let result = T::decode(data).context("invalid message")?;
    ensure!(encode(&result).as_slice() == data, "noncanonical message");
    Ok(result)
}

trait Convert<W>: Sized {
    fn pack(self) -> W;
    fn unpack(value: W) -> Result<Self>;
}

macro_rules! scalar {
    ($($ty:ty),+) => {
        $(
            impl Convert<$ty> for $ty {
                fn pack(self) -> $ty {
                    self
                }
                fn unpack(value: $ty) -> Result<Self> {
                    Ok(value)
                }
            }
        )+
    }
}

scalar!(String, u64, bool, link::Candidate, replica::live::Cursor);

impl Convert<u64> for usize {
    fn pack(self) -> u64 {
        self as u64
    }
    fn unpack(value: u64) -> Result<Self> {
        Ok(value.try_into()?)
    }
}
impl<T: Convert<W>, W> Convert<Vec<W>> for Vec<T> {
    fn pack(self) -> Vec<W> {
        self.into_iter().map(Convert::pack).collect()
    }
    fn unpack(value: Vec<W>) -> Result<Self> {
        value.into_iter().map(T::unpack).collect()
    }
}
impl<T: Convert<W>, W> Convert<Option<W>> for Option<T> {
    fn pack(self) -> Option<W> {
        self.map(Convert::pack)
    }
    fn unpack(value: Option<W>) -> Result<Self> {
        value.map(T::unpack).transpose()
    }
}
impl<T: Convert<W>, W> Convert<BTreeMap<String, W>> for BTreeMap<String, T> {
    fn pack(self) -> BTreeMap<String, W> {
        self.into_iter().map(|(k, v)| (k, v.pack())).collect()
    }
    fn unpack(value: BTreeMap<String, W>) -> Result<Self> {
        value
            .into_iter()
            .map(|(k, v)| Ok((k, T::unpack(v)?)))
            .collect()
    }
}
impl<T: Ord + Convert<W>, W> Convert<Vec<W>> for BTreeSet<T> {
    fn pack(self) -> Vec<W> {
        self.into_iter().map(Convert::pack).collect()
    }
    fn unpack(value: Vec<W>) -> Result<Self> {
        let mut set = BTreeSet::new();
        for item in value {
            let next = T::unpack(item)?;
            ensure!(
                set.last().is_none_or(|last| last < &next),
                "unordered or repeated item"
            );
            set.insert(next);
        }
        Ok(set)
    }
}

macro_rules! enumeration {
    ($domain:ty { $($variant:ident = $code:literal),+ $(,)? }) => {
        impl Convert<u32> for $domain {
            fn pack(self) -> u32 {
                match self {
                    $(Self::$variant => $code,)+
                }
            }
            fn unpack(value: u32) -> Result<Self> {
                match value {
                    $($code => Ok(Self::$variant),)+
                    _ => anyhow::bail!("unsupported variant"),
                }
            }
        }
    }
}

macro_rules! fields {
    ($name:ident { $($key:ident : $ty:ty => ($($attr:tt)*),)* }) => {
        #[derive(Clone, PartialEq, Message)]
        #[prost(skip_debug)]
        pub(super) struct $name {
            $(
                #[prost($($attr)*)]
                pub(super) $key: $ty,
            )*
        }
    }
}

macro_rules! record {
    ($name:ident => $domain:ty { $($key:ident : $ty:ty => ($($attr:tt)*),)* }) => {
        fields!($name { $($key: $ty => ($($attr)*),)* });

        impl Convert<$name> for $domain {
            fn pack(self) -> $name {
                let Self { $($key,)* } = self;
                $name { $($key: $key.pack(),)* }
            }
            fn unpack(value: $name) -> Result<Self> {
                Ok(Self { $($key: Convert::unpack(value.$key)?,)* })
            }
        }
    }
}

mod calls;
mod commands;
mod model;
#[cfg(test)]
mod tests;
pub(crate) use calls::{read_reply, read_request, reply, request};
use commands::Command;
use model::*;

pub(crate) fn command(cmd: d::Command) -> Zeroizing<Vec<u8>> {
    encode::<Command>(&cmd.pack())
}
pub(crate) fn read_command(raw: &[u8]) -> Result<d::Command> {
    d::Command::unpack(decode::<Command>(raw)?)
}
pub(crate) fn projection(delta: replica::Delta) -> Zeroizing<Vec<u8>> {
    encode::<Patch>(&delta.pack())
}
pub(crate) fn read_projection(raw: &[u8]) -> Result<replica::Delta> {
    replica::Delta::unpack(decode::<Patch>(raw)?)
}
