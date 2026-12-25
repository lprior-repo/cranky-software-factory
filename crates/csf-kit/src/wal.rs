//! Write-ahead log framing. Pure: bytes in, records out.
//!
//! Record: `len: u32 LE | sum: u64 LE | payload`. Each sum covers the previous
//! sum, the length and the payload, so a record is valid only in its own place.

use crate::row::{self, Row};

pub const SEED: u64 = 0xcbf2_9ce4_8422_2325;
const HEADER: usize = 12;

#[must_use]
pub fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn checksum(previous: u64, len: u32, payload: &[u8]) -> u64 {
    let hash = fnv(
        fnv(fnv(SEED, &previous.to_le_bytes()), &len.to_le_bytes()),
        payload,
    );
    // FNV mixes low bits poorly into high ones, so finish with an avalanche.
    let a = (hash ^ (hash >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    a ^ (a >> 33)
}

/// `None` when the row is too long to be read back.
#[must_use]
pub fn encode(previous: u64, record: &[i128]) -> Option<(Vec<u8>, u64)> {
    let text = row::print(record);
    row::parse(&text)?;
    let len = u32::try_from(text.len()).ok()?;
    let sum = checksum(previous, len, text.as_bytes());
    let bytes = [
        &len.to_le_bytes()[..],
        &sum.to_le_bytes()[..],
        text.as_bytes(),
    ]
    .concat();
    Some((bytes, sum))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovered {
    pub records: Vec<Row>,
    /// Bytes covered by valid records. Anything after this is a torn tail.
    pub valid_len: usize,
    pub last_sum: u64,
}

fn read_one(previous: u64, bytes: &[u8], verify: bool) -> Option<(Row, usize, u64)> {
    let len = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    let sum = u64::from_le_bytes(bytes.get(4..HEADER)?.try_into().ok()?);
    let end = HEADER.checked_add(usize::try_from(len).ok()?)?;
    let payload = bytes.get(HEADER..end)?;
    if verify && sum != checksum(previous, len, payload) {
        return None;
    }
    let record = row::parse(std::str::from_utf8(payload).ok()?)?;
    Some((record, end, sum))
}

/// Read the longest valid prefix. `verify = false` exists only so the simulator
/// can prove that it notices a missing checksum.
#[must_use]
pub fn recover(bytes: &[u8], verify: bool) -> Recovered {
    let mut out = Recovered {
        records: Vec::new(),
        valid_len: 0,
        last_sum: SEED,
    };
    // Every record consumes at least HEADER bytes, so this terminates.
    while let Some((record, used, sum)) = bytes
        .get(out.valid_len..)
        .and_then(|rest| read_one(out.last_sum, rest, verify))
    {
        out.records.push(record);
        out.valid_len += used;
        out.last_sum = sum;
    }
    out
}
