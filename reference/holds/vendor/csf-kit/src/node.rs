//! A crash-safe, at-most-once server around one [`Machine`]. No clocks, no sockets.
//!
//! Order of effects for a new request: decide, append, sync, apply, reply.
//! `tla/Session.tla` models this protocol.

use crate::{machine::Machine, row::Row, storage::Storage, wal};
use std::{collections::BTreeMap, io};

/// Deliberate bugs. The simulator must catch every one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Canary {
    #[default]
    None,
    /// Re-executes a retried request.
    NoDedupe,
    /// Replies before the record is durable.
    ReplyBeforeSync,
    /// Trusts torn or rotten records at recovery.
    SkipChecksum,
}

impl Canary {
    pub const BUGS: [(&'static str, Canary); 3] = [
        ("no-dedupe", Canary::NoDedupe),
        ("reply-before-sync", Canary::ReplyBeforeSync),
        ("skip-checksum", Canary::SkipChecksum),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub client: u32,
    /// Starts at 1 and grows by 1. A client has one request in flight.
    pub seq: u64,
    pub cmd: Row,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub client: u32,
    pub seq: u64,
    pub outcome: i128,
}

/// One committed command, exactly as it sits in the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub client: u32,
    pub seq: u64,
    pub outcome: i128,
    pub cmd: Row,
}

impl Entry {
    fn to_row(&self) -> Row {
        [i128::from(self.client), i128::from(self.seq), self.outcome]
            .into_iter()
            .chain(self.cmd.iter().copied())
            .collect()
    }

    fn from_row(row: &[i128]) -> Option<Self> {
        let (head, cmd) = row.split_at_checked(3)?;
        let [client, seq, outcome] = head.try_into().ok()?;
        Some(Self {
            client: u32::try_from(client).ok()?,
            seq: u64::try_from(seq).ok()?,
            outcome,
            cmd: cmd.to_vec(),
        })
    }
}

#[derive(Debug)]
pub enum NodeError {
    /// Storage failed. The caller must stop the node and recover from the log.
    Storage(io::Error),
    /// The log holds a record this machine cannot have written.
    CorruptLog(&'static str),
}

impl From<io::Error> for NodeError {
    fn from(error: io::Error) -> Self {
        Self::Storage(error)
    }
}

impl std::fmt::Display for NodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Storage(error) => write!(f, "storage failed: {error}"),
            Self::CorruptLog(why) => write!(f, "corrupt log: {why}"),
        }
    }
}

impl std::error::Error for NodeError {}

pub struct Node<M: Machine, S: Storage> {
    genesis: M::State,
    state: M::State,
    /// Last committed request per client, with its outcome.
    sessions: BTreeMap<u32, (u64, i128)>,
    storage: S,
    last_sum: u64,
    commits: u64,
    canary: Canary,
}

impl<M: Machine, S: Storage> Node<M, S> {
    /// Recover from storage, or start a new log at `genesis` when it is empty.
    pub fn open(mut storage: S, genesis: &M::State, canary: Canary) -> Result<Self, NodeError> {
        let bytes = storage.read_all()?;
        let log = wal::recover(&bytes, canary != Canary::SkipChecksum);
        if log.valid_len < bytes.len() {
            storage.truncate(log.valid_len as u64)?;
        } else {
            // A record may have been read from a cache without being durable yet.
            storage.sync()?;
        }
        let mut node = Self {
            genesis: genesis.clone(),
            state: genesis.clone(),
            sessions: BTreeMap::new(),
            storage,
            last_sum: log.last_sum,
            commits: 0,
            canary,
        };
        match log.records.split_first() {
            None => {
                let (bytes, sum) = wal::encode(node.last_sum, &M::encode_state(genesis))
                    .ok_or(NodeError::CorruptLog("genesis does not fit in a record"))?;
                node.storage.append(&bytes)?;
                node.storage.sync()?;
                node.last_sum = sum;
            }
            Some((first, rest)) => {
                node.genesis =
                    M::decode_state(first).ok_or(NodeError::CorruptLog("bad genesis"))?;
                node.state = node.genesis.clone();
                rest.iter().try_for_each(|row| node.replay(row))?;
            }
        }
        Ok(node)
    }

    fn replay(&mut self, row: &Row) -> Result<(), NodeError> {
        let entry = Entry::from_row(row).ok_or(NodeError::CorruptLog("bad entry"))?;
        let cmd = M::decode_cmd(&entry.cmd).ok_or(NodeError::CorruptLog("bad command"))?;
        let (next, outcome) = M::step(&self.state, &cmd);
        if outcome != entry.outcome {
            return Err(NodeError::CorruptLog("outcome differs on replay"));
        }
        self.apply(next, &entry);
        Ok(())
    }

    fn apply(&mut self, next: M::State, entry: &Entry) {
        self.state = next;
        self.sessions
            .insert(entry.client, (entry.seq, entry.outcome));
        self.commits += 1;
    }

    /// `Ok(None)` means the request is stale, out of order or malformed, and is dropped.
    pub fn handle(&mut self, request: &Request) -> Result<Option<Reply>, NodeError> {
        let (last, outcome) = self
            .sessions
            .get(&request.client)
            .copied()
            .unwrap_or((0, 0));
        let reply = |outcome| Reply {
            client: request.client,
            seq: request.seq,
            outcome,
        };
        if request.seq == last && last > 0 && self.canary != Canary::NoDedupe {
            return Ok(Some(reply(outcome)));
        }
        let is_next = last.checked_add(1) == Some(request.seq);
        let is_replayed = self.canary == Canary::NoDedupe && request.seq == last && last > 0;
        if !is_next && !is_replayed {
            return Ok(None);
        }
        let Some(cmd) = M::decode_cmd(&request.cmd) else {
            return Ok(None);
        };
        let (next, outcome) = M::step(&self.state, &cmd);
        let entry = Entry {
            client: request.client,
            seq: request.seq,
            outcome,
            cmd: M::encode_cmd(&cmd),
        };
        let Some((bytes, sum)) = wal::encode(self.last_sum, &entry.to_row()) else {
            return Ok(None);
        };
        self.storage.append(&bytes)?;
        if self.canary != Canary::ReplyBeforeSync {
            self.storage.sync()?;
        }
        self.last_sum = sum;
        self.apply(next, &entry);
        Ok(Some(reply(outcome)))
    }

    pub fn state(&self) -> &M::State {
        &self.state
    }

    pub fn genesis(&self) -> &M::State {
        &self.genesis
    }

    pub fn commits(&self) -> u64 {
        self.commits
    }

    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    pub fn into_storage(self) -> S {
        self.storage
    }
}

/// Read a log as an auditor would, without trusting the node.
pub fn audit<M: Machine>(bytes: &[u8]) -> Result<(M::State, Vec<Entry>), NodeError> {
    let log = wal::recover(bytes, true);
    let (first, rest) = log
        .records
        .split_first()
        .ok_or(NodeError::CorruptLog("empty log"))?;
    let genesis = M::decode_state(first).ok_or(NodeError::CorruptLog("bad genesis"))?;
    let entries = rest
        .iter()
        .map(|row| Entry::from_row(row).ok_or(NodeError::CorruptLog("bad entry")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((genesis, entries))
}
