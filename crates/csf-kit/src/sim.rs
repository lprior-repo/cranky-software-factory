//! Deterministic simulation: one thread, a virtual clock, one seed.
//!
//! Clients talk to a [`Node`] over a network that drops, duplicates, delays and
//! reorders. The node crashes, tears its log and sees failed syncs. An oracle
//! then audits the surviving log without trusting the node.

use crate::{
    machine::Machine,
    node::{audit, Canary, Node, NodeError, Reply, Request},
    rng::Rng,
    storage::SimDisk,
    wal::{fnv, SEED},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap},
};

const RETRY_AFTER: u64 = 60;
const MAX_DELAY: u64 = 40;
/// Faults stop here. Everything must then finish.
const HEAL_AT: u64 = 4_000;
/// Liveness bound, in events.
const MAX_EVENTS: u64 = 200_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faults {
    pub dropped: u64,
    pub duplicated: u64,
    pub reordered: u64,
    pub crashes: u64,
    pub torn: u64,
    pub corrupted: u64,
    pub failed_syncs: u64,
    pub retries: u64,
}

impl Faults {
    pub fn add(&mut self, other: &Self) {
        self.dropped += other.dropped;
        self.duplicated += other.duplicated;
        self.reordered += other.reordered;
        self.crashes += other.crashes;
        self.torn += other.torn;
        self.corrupted += other.corrupted;
        self.failed_syncs += other.failed_syncs;
        self.retries += other.retries;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub seed: u64,
    /// Hash of every event in order. Equal seeds must give equal hashes.
    pub trace: u64,
    pub commits: u64,
    pub outcomes: BTreeMap<i128, u64>,
    pub faults: Faults,
}

#[derive(Clone, Debug)]
enum Event {
    ToNode(Request),
    ToClient(Reply),
    Tick(u32),
    Crash,
    Restart,
}

struct Client {
    issued: Vec<Request>,
    acked: Vec<Reply>,
    goal: u64,
}

struct World<M: Machine> {
    rng: Rng,
    now: u64,
    order: u64,
    queue: BinaryHeap<Reverse<(u64, u64)>>,
    events: BTreeMap<u64, Event>,
    last_delivery: u64,
    genesis: M::State,
    /// `Err` holds the disk while the node is down.
    node: Option<Result<Node<M, SimDisk>, SimDisk>>,
    clients: BTreeMap<u32, Client>,
    faults: Faults,
    trace: u64,
    canary: Canary,
}

impl<M: Machine> World<M> {
    fn at(&mut self, delay: u64, event: Event) {
        self.order += 1;
        self.queue
            .push(Reverse((self.now.saturating_add(delay), self.order)));
        self.events.insert(self.order, event);
    }

    fn healed(&self) -> bool {
        self.now >= HEAL_AT
    }

    fn send(&mut self, event: Event) {
        let healed = self.healed();
        if !healed && self.rng.chance(12) {
            self.faults.dropped += 1;
            return;
        }
        if !healed && self.rng.chance(12) {
            self.faults.duplicated += 1;
            let delay = 1 + self.rng.below(MAX_DELAY * 4);
            self.at(delay, event.clone());
        }
        let delay = 1 + self.rng.below(MAX_DELAY);
        if self.now + delay < self.last_delivery {
            self.faults.reordered += 1;
        }
        self.last_delivery = self.last_delivery.max(self.now + delay);
        self.at(delay, event);
    }

    /// Issue the next command, or resend the one in flight.
    fn tick(&mut self, id: u32) {
        let Some(client) = self.clients.get(&id) else {
            return;
        };
        let (issued, acked) = (client.issued.len(), client.acked.len());
        if acked as u64 >= client.goal {
            return;
        }
        let request = if issued > acked {
            self.faults.retries += 1;
            client.issued.last().cloned()
        } else {
            let state = match &self.node {
                Some(Ok(node)) => node.state().clone(),
                _ => self.genesis.clone(),
            };
            let cmd = M::encode_cmd(&M::generate(&mut self.rng, &state));
            Some(Request {
                client: id,
                seq: issued as u64 + 1,
                cmd,
            })
        };
        let Some(request) = request else { return };
        if issued == acked {
            if let Some(client) = self.clients.get_mut(&id) {
                client.issued.push(request.clone());
            }
        }
        self.send(Event::ToNode(request));
        self.at(RETRY_AFTER + u64::from(id), Event::Tick(id));
    }

    fn crash(&mut self) {
        let Some(node) = self.node.take() else { return };
        self.node = Some(match node {
            Ok(node) => {
                let mut disk = node.into_storage();
                let effect = disk.crash(&mut self.rng);
                self.faults.crashes += 1;
                self.faults.torn += u64::from(effect.kept > 0 && effect.lost > 0);
                self.faults.corrupted += u64::from(effect.corrupted);
                let delay = 1 + self.rng.below(200);
                self.at(delay, Event::Restart);
                Err(disk)
            }
            down => down,
        });
    }

    fn restart(&mut self) -> Result<(), String> {
        let Some(node) = self.node.take() else {
            return Ok(());
        };
        self.node = Some(match node {
            Err(disk) => Ok(Node::open(disk, &self.genesis, self.canary)
                .map_err(|error| format!("recovery failed: {error}"))?),
            up => up,
        });
        Ok(())
    }

    fn deliver_request(&mut self, request: &Request) -> Result<(), String> {
        let faulty = !self.healed();
        // A failed sync leaves the record unsynced and stops the node, so the
        // crash that follows can tear or rot it.
        let fail_sync = faulty && self.rng.chance(4);
        let Some(Ok(node)) = &mut self.node else {
            return Ok(());
        };
        node.storage_mut().fail_next_sync = fail_sync;
        let handled = node.handle(request);
        node.storage_mut().fail_next_sync = false;
        M::invariant(node.genesis(), node.state())
            .map_err(|broken| format!("invariant broken: {broken}"))?;
        match handled {
            Ok(Some(reply)) => self.send(Event::ToClient(reply)),
            Ok(None) => {}
            Err(NodeError::Storage(_)) => {
                self.faults.failed_syncs += 1;
                self.crash();
            }
            Err(error) => return Err(error.to_string()),
        }
        Ok(())
    }

    fn deliver_reply(&mut self, reply: Reply) -> Result<(), String> {
        let Some(client) = self.clients.get_mut(&reply.client) else {
            return Err("reply for an unknown client".to_owned());
        };
        let acked = client.acked.len() as u64;
        if reply.seq == acked + 1 {
            client.acked.push(reply);
            let delay = 1 + self.rng.below(10);
            let id = client.acked.last().map_or(0, |r| r.client);
            self.at(delay, Event::Tick(id));
            return Ok(());
        }
        let earlier = usize::try_from(reply.seq.saturating_sub(1))
            .ok()
            .and_then(|i| client.acked.get(i));
        match earlier {
            Some(first) if *first == reply => Ok(()),
            Some(_) => Err("a retry was answered with a different outcome".to_owned()),
            None => Err("reply to a request that was never sent".to_owned()),
        }
    }

    fn observe(&mut self, id: u64, event: &Event) {
        let text = format!("{} {id} {event:?}", self.now);
        self.trace = fnv(self.trace, text.as_bytes());
    }

    fn dispatch(&mut self, event: Event) -> Result<(), String> {
        match event {
            Event::ToNode(request) => self.deliver_request(&request),
            Event::ToClient(reply) => self.deliver_reply(reply),
            Event::Tick(id) => {
                self.tick(id);
                Ok(())
            }
            Event::Crash => {
                self.crash();
                Ok(())
            }
            Event::Restart => self.restart(),
        }
    }

    /// Check the surviving log against what clients sent and were told.
    fn check(&mut self) -> Result<(u64, BTreeMap<i128, u64>), String> {
        let Some(Ok(node)) = &mut self.node else {
            return Err("node never came back".to_owned());
        };
        let bytes = crate::storage::Storage::read_all(node.storage_mut())
            .map_err(|error| error.to_string())?;
        let (genesis, entries) = audit::<M>(&bytes).map_err(|error| error.to_string())?;
        if genesis != self.genesis {
            return Err("genesis changed".to_owned());
        }
        let mut state = genesis.clone();
        let mut seen = BTreeMap::new();
        let mut outcomes = BTreeMap::new();
        for entry in &entries {
            let sent = usize::try_from(entry.seq.saturating_sub(1))
                .ok()
                .and_then(|i| self.clients.get(&entry.client)?.issued.get(i))
                .ok_or("the log holds a command nobody sent")?;
            if sent.cmd != entry.cmd {
                return Err("the log holds a different command than was sent".to_owned());
            }
            if seen
                .insert((entry.client, entry.seq), entry.outcome)
                .is_some()
            {
                return Err("a command was committed twice".to_owned());
            }
            let cmd = M::decode_cmd(&entry.cmd).ok_or("undecodable command in the log")?;
            let (next, outcome) = M::step(&state, &cmd);
            if outcome != entry.outcome {
                return Err("logged outcome differs from the pure step".to_owned());
            }
            M::invariant(&genesis, &next).map_err(|b| format!("invariant broken: {b}"))?;
            *outcomes.entry(outcome).or_insert(0) += 1;
            state = next;
        }
        if &state != node.state() {
            return Err("node state differs from its own log".to_owned());
        }
        for client in self.clients.values() {
            if (client.acked.len() as u64) < client.goal {
                return Err("a client never finished after faults stopped".to_owned());
            }
            for reply in &client.acked {
                match seen.get(&(reply.client, reply.seq)) {
                    Some(outcome) if *outcome == reply.outcome => {}
                    Some(_) => return Err("acknowledged outcome differs from the log".to_owned()),
                    None => return Err("an acknowledged command was lost".to_owned()),
                }
            }
        }
        Ok((entries.len() as u64, outcomes))
    }
}

/// Run one seed to completion.
pub fn run_seed<M: Machine>(seed: u64, canary: Canary) -> Result<Report, String> {
    let mut rng = Rng::new(seed);
    let genesis = M::genesis(&mut rng);
    M::invariant(&genesis, &genesis).map_err(|b| format!("illegal genesis: {b}"))?;
    let node = Node::open(SimDisk::default(), &genesis, canary).map_err(|e| e.to_string())?;
    let clients = 1 + u32::try_from(rng.below(4)).unwrap_or(0);
    let mut world = World::<M> {
        now: 0,
        order: 0,
        queue: BinaryHeap::new(),
        events: BTreeMap::new(),
        last_delivery: 0,
        genesis,
        node: Some(Ok(node)),
        clients: BTreeMap::new(),
        faults: Faults::default(),
        trace: SEED,
        canary,
        rng,
    };
    for id in 1..=clients {
        let goal = 5 + world.rng.below(20);
        world.clients.insert(
            id,
            Client {
                issued: Vec::new(),
                acked: Vec::new(),
                goal,
            },
        );
        world.at(u64::from(id), Event::Tick(id));
    }
    for _ in 0..=world.rng.below(8) {
        let when = world.rng.below(HEAL_AT);
        world.at(when, Event::Crash);
    }
    // Keep the clock moving past the last fault even if clients finish early.
    world.at(HEAL_AT + 400, Event::Restart);

    let mut steps = 0;
    while let Some(Reverse((now, id))) = world.queue.pop() {
        steps += 1;
        if steps > MAX_EVENTS {
            return Err("still busy after the event limit".to_owned());
        }
        world.now = now;
        let Some(event) = world.events.remove(&id) else {
            continue;
        };
        world.observe(id, &event);
        world.dispatch(event)?;
    }
    let (commits, outcomes) = world.check()?;
    Ok(Report {
        seed,
        trace: world.trace,
        commits,
        outcomes,
        faults: world.faults,
    })
}
