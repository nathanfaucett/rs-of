//! Reads the declared size of one uncompressed Automerge change chunk without decoding its
//! operations. Run-length columns let a few bytes declare billions of them.

use std::{cmp::Ordering, io::Read};

use btree::{BTreeError, BTreeResult};
use leb128::read;

use crate::capacity::limit;

const MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];
const CHANGE: u8 = 1;
const ACTION_COLUMN: u64 = 66;
const PREDECESSOR_COUNT_COLUMN: u64 = 112;

/// Returns the number of operations that one change chunk declares, up to `max`. Predecessor
/// references share the bound.
///
/// # Errors
///
/// Returns an error for a chunk that is not one uncompressed change, or that declares more.
pub fn declared_operations(chunk: &[u8], max: usize) -> BTreeResult<usize> {
    let mut input = chunk;
    if take(&mut input, 4)? != MAGIC {
        return Err(BTreeError::InvalidDocument);
    }
    take(&mut input, 4)?;
    if take(&mut input, 1)? != [CHANGE] || length(&mut input)? != input.len() {
        return Err(BTreeError::InvalidDocument);
    }
    let dependencies = length(&mut input)?;
    take(&mut input, dependencies.saturating_mul(32))?;
    skip_bytes(&mut input)?; // Actor.
    unsigned(&mut input)?; // Sequence.
    unsigned(&mut input)?; // First operation.
    signed(&mut input)?; // Time.
    skip_bytes(&mut input)?; // Message.
    for _ in 0..length(&mut input)? {
        skip_bytes(&mut input)?;
    }
    let columns = (0..length(&mut input)?)
        .map(|_| Ok((unsigned(&mut input)?, length(&mut input)?)))
        .collect::<BTreeResult<Vec<_>>>()?;
    let (mut operations, mut predecessors) = (0_u64, 0_u64);
    for (specification, size) in columns {
        let column = take(&mut input, size)?;
        match specification {
            ACTION_COLUMN => operations = operations.saturating_add(run_lengths(column)?.0),
            PREDECESSOR_COUNT_COLUMN => {
                predecessors = predecessors.saturating_add(run_lengths(column)?.1);
            }
            _ => {}
        }
    }
    let declared = usize::try_from(operations.max(predecessors)).unwrap_or(usize::MAX);
    limit("Generation operations", declared, max)?;
    // Within `max`, which fits `usize`.
    Ok(usize::try_from(operations).unwrap_or(declared))
}

/// Returns the item count and value sum of one run-length column of unsigned integers.
fn run_lengths(mut column: &[u8]) -> BTreeResult<(u64, u64)> {
    let (mut count, mut sum) = (0_u64, 0_u64);
    while !column.is_empty() {
        let run = signed(&mut column)?;
        match run.cmp(&0) {
            Ordering::Greater => {
                let repeated = run.unsigned_abs();
                count = count.saturating_add(repeated);
                sum = sum.saturating_add(repeated.saturating_mul(unsigned(&mut column)?));
            }
            Ordering::Less => {
                for _ in 0..run.unsigned_abs() {
                    sum = sum.saturating_add(unsigned(&mut column)?);
                    count = count.saturating_add(1);
                }
            }
            Ordering::Equal => count = count.saturating_add(unsigned(&mut column)?),
        }
    }
    Ok((count, sum))
}

fn take<'a>(input: &mut &'a [u8], size: usize) -> BTreeResult<&'a [u8]> {
    let (head, tail) = input
        .split_at_checked(size)
        .ok_or(BTreeError::InvalidDocument)?;
    *input = tail;
    Ok(head)
}

fn unsigned(input: &mut impl Read) -> BTreeResult<u64> {
    read::unsigned(input).map_err(|_error| BTreeError::InvalidDocument)
}

fn signed(input: &mut impl Read) -> BTreeResult<i64> {
    read::signed(input).map_err(|_error| BTreeError::InvalidDocument)
}

fn length(input: &mut &[u8]) -> BTreeResult<usize> {
    usize::try_from(unsigned(input)?).map_err(|_error| BTreeError::InvalidDocument)
}

fn skip_bytes(input: &mut &[u8]) -> BTreeResult<()> {
    let size = length(input)?;
    take(input, size).map(drop)
}
