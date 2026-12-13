//! Route each complete read to a chain-checked endpoint at a common height.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use futures_util::{StreamExt, stream};
use thiserror::Error;
use tokio::sync::OnceCell;

use crate::{ReadError, Reader};

/// Node selection for a logical read, including all of its component calls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Strategy {
    /// Try endpoints in configuration order until a complete read succeeds.
    #[default]
    Fallback,
    /// Start all candidates concurrently and cancel unfinished work on success.
    Race,
    /// Rotate the first candidate per read, falling back in cyclic order.
    RoundRobin,
}

/// Pool errors never retain endpoint URLs or raw server messages.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum PoolError {
    #[error("at least one RPC endpoint is required")]
    Empty,
    #[error("multiple RPC endpoints require an expected chain ID")]
    MissingChain,
    #[error("chain ID mismatch (expected {expected}, got {actual})")]
    WrongChain { expected: u64, actual: u64 },
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("all {count} RPC endpoints failed ({cause})")]
    Exhausted {
        count: usize,
        #[source]
        cause: Box<PoolError>,
    },
}

#[derive(Debug)]
struct Endpoint {
    reader: Reader,
    chain_id: OnceCell<u64>,
}

impl Endpoint {
    async fn attempt<'a, T, Fut>(
        &'a self,
        expected: Option<u64>,
        read: &impl Fn(&'a Reader, u64) -> Fut,
    ) -> Result<T, PoolError>
    where
        Fut: Future<Output = Result<T, ReadError>>,
    {
        // Concurrent callers share one chain check. Failed or cancelled checks
        // leave the cell empty so that a later read can try again.
        let actual = *self
            .chain_id
            .get_or_try_init(|| self.reader.chain_id())
            .await?;
        if let Some(expected) = expected
            && expected != actual
        {
            return Err(PoolError::WrongChain { expected, actual });
        }
        Ok(read(&self.reader, actual).await?)
    }
}

#[derive(Debug)]
struct State {
    endpoints: Vec<Endpoint>,
    expected_chain: Option<u64>,
    strategy: Strategy,
    next: AtomicUsize,
}

/// A group of RPC endpoints for one chain. Clones share connections, cached
/// chain IDs and the round-robin cursor. Create a new pool if a node switches chains.
#[derive(Debug, Clone)]
pub struct Pool(Arc<State>);

/// An owned, reusable chain ID and block height. Pinning a number alone does
/// not guarantee a common block hash across endpoints during a reorganization.
#[derive(Debug, Clone)]
pub struct Snapshot {
    pub chain_id: u64,
    pub block: u64,
    pool: Pool,
}

impl Pool {
    /// Parse all URLs locally. Multiple endpoints require an explicit chain ID
    /// to avoid silently selecting the chain of whichever node replies first.
    pub fn new(
        urls: &[&str],
        expected_chain: Option<u64>,
        strategy: Strategy,
    ) -> Result<Self, PoolError> {
        if urls.is_empty() {
            return Err(PoolError::Empty);
        }
        if urls.len() > 1 && expected_chain.is_none() {
            return Err(PoolError::MissingChain);
        }
        let endpoints = urls
            .iter()
            .map(|url| {
                Ok(Endpoint {
                    reader: Reader::new(url)?,
                    chain_id: OnceCell::new(),
                })
            })
            .collect::<Result<_, ReadError>>()?;
        Ok(Self(Arc::new(State {
            endpoints,
            expected_chain,
            strategy,
            next: AtomicUsize::new(0),
        })))
    }

    /// Resolve a height once, unless supplied explicitly. In race mode the first
    /// successful chain check and height lookup from the same node win together.
    /// Snapshot creation does not advance the round-robin cursor.
    pub async fn snapshot(&self, block: Option<u64>) -> Result<Snapshot, PoolError> {
        let (chain_id, block) = self
            .dispatch(0, async |reader, chain_id| {
                let height = match block {
                    Some(height) => height,
                    None => reader.block_number().await?,
                };
                Ok((chain_id, height))
            })
            .await?;
        Ok(Snapshot {
            chain_id,
            block,
            pool: self.clone(),
        })
    }

    async fn dispatch<'a, T, Fut>(
        &'a self,
        start: usize,
        read: impl Fn(&'a Reader, u64) -> Fut,
    ) -> Result<T, PoolError>
    where
        Fut: Future<Output = Result<T, ReadError>>,
    {
        let state = &self.0;
        let count = state.endpoints.len();
        let parallelism = if state.strategy == Strategy::Race {
            count
        } else {
            1
        };
        // A one-slot buffer polls only the current candidate. A full buffer races
        // entire attempts, including chain checks. Dropping it cancels all losers.
        let mut results = stream::iter(0..count)
            .map(|offset| {
                let node = &state.endpoints[(start + offset) % count];
                node.attempt(state.expected_chain, &read)
            })
            .buffer_unordered(parallelism);
        let mut cause = None;
        while let Some(result) = results.next().await {
            match result {
                Ok(value) => return Ok(value),
                // Prefer a query error from an eligible endpoint to a mismatch.
                Err(error)
                    if cause.is_none() || matches!(cause, Some(PoolError::WrongChain { .. })) =>
                {
                    cause = Some(error);
                }
                Err(_) => {}
            }
        }
        let cause = cause.ok_or(PoolError::Empty)?;
        if count == 1 {
            Err(cause)
        } else {
            Err(PoolError::Exhausted {
                count,
                cause: Box::new(cause),
            })
        }
    }
}

impl Snapshot {
    /// Run a read at this snapshot's height. The closure may run more than once
    /// or concurrently on different nodes, so keep it free of side effects.
    /// Include all related fields in one closure to keep them on the same node.
    pub async fn run<'a, T, Fut>(
        &'a self,
        read: impl Fn(&'a Reader, u64) -> Fut,
    ) -> Result<T, PoolError>
    where
        Fut: Future<Output = Result<T, ReadError>>,
    {
        let state = &self.pool.0;
        let start = if state.strategy == Strategy::RoundRobin {
            state.next.fetch_add(1, Ordering::Relaxed) % state.endpoints.len()
        } else {
            0
        };
        self.pool
            .dispatch(start, |reader, _| read(reader, self.block))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloy::transports::mock::Asserter;
    use std::{future::pending, time::Duration};

    fn mocked(strategy: Strategy) -> (Pool, Asserter, Asserter) {
        let (a, first) = Reader::mocked();
        let (b, second) = Reader::mocked();
        let endpoints = [a, b]
            .into_iter()
            .map(|reader| Endpoint {
                reader,
                chain_id: OnceCell::new(),
            })
            .collect();
        let pool = Pool(Arc::new(State {
            endpoints,
            expected_chain: Some(1),
            strategy,
            next: AtomicUsize::new(0),
        }));
        (pool, first, second)
    }

    #[test]
    fn configuration_requires_a_nonempty_unambiguous_pool() {
        assert_eq!(
            Pool::new(&[], None, Strategy::Fallback).unwrap_err(),
            PoolError::Empty
        );
        let urls = ["https://one.example", "https://two.example"];
        assert_eq!(
            Pool::new(&urls, None, Strategy::Race).unwrap_err(),
            PoolError::MissingChain
        );
    }

    #[tokio::test]
    async fn fallback_never_calls_the_wrong_chain_and_reuses_checked_ids() {
        let (pool, first, second) = mocked(Strategy::Fallback);
        first.push_success(&"0x89");
        first.push_success(&"0xdead");
        second.push_success(&"0x1");
        second.push_success(&"0xa");
        second.push_success(&"0xb");
        let at = pool.snapshot(None).await.unwrap();
        assert_eq!((at.chain_id, at.block), (1, 10));
        let value = at
            .run(async |reader, block| Ok((block, reader.block_number().await?)))
            .await;
        assert_eq!(value, Ok((10, 11)));
        assert_eq!(first.read_q().len(), 1);
        assert!(second.read_q().is_empty());
    }

    #[tokio::test]
    async fn fallback_restarts_the_entire_read_on_a_fresh_node() {
        let (pool, first, second) = mocked(Strategy::Fallback);
        first.push_success(&"0x1");
        first.push_success(&"0xa");
        first.push_failure_msg("rate limited");
        second.push_success(&"0x1");
        second.push_success(&"0xb");
        second.push_success(&"0xc");
        let at = pool.snapshot(Some(8)).await.unwrap();
        let pair = at
            .run(async |reader, _| Ok((reader.block_number().await?, reader.block_number().await?)))
            .await;
        assert_eq!(pair, Ok((11, 12)));
    }

    #[tokio::test]
    async fn round_robin_rotates_once_per_read_across_snapshot_clones() {
        let (pool, a, b) = mocked(Strategy::RoundRobin);
        for item in ["0x1", "0xa", "0xb", "0xe", "0xf"] {
            a.push_success(&item);
        }
        for item in ["0x1", "0xc", "0xd"] {
            b.push_success(&item);
        }
        let at = pool.snapshot(Some(10)).await.unwrap();
        for (snapshot, expected) in [(&at, (10, 11)), (&at.clone(), (12, 13)), (&at, (14, 15))] {
            let pair = snapshot
                .run(async |reader, _| {
                    Ok((reader.block_number().await?, reader.block_number().await?))
                })
                .await;
            assert_eq!(pair, Ok(expected));
        }
    }

    #[tokio::test]
    async fn race_can_complete_while_one_chain_check_is_stalled() {
        let (pool, _, fast) = mocked(Strategy::Race);
        let slow = pool.0.endpoints[0].chain_id.get_or_init(pending);
        tokio::pin!(slow);
        assert!(futures_util::poll!(&mut slow).is_pending());
        fast.push_success(&"0x1");
        fast.push_success(&"0x10");
        let completed = tokio::time::timeout(Duration::from_secs(1), async {
            let at = pool.snapshot(None).await?;
            at.run(async |_, block| Ok(block)).await
        })
        .await;
        assert_eq!(completed.unwrap(), Ok(16));
    }

    #[tokio::test]
    async fn a_temporary_chain_check_failure_can_recover_on_a_later_read() {
        let (pool, first, second) = mocked(Strategy::Fallback);
        first.push_failure_msg("rate limited");
        second.push_success(&"0x1");
        second.push_success(&"0xa");
        first.push_success(&"0x1");
        first.push_success(&"0xb");
        let result = tokio::spawn(async move {
            let at = pool.snapshot(None).await?;
            at.run(async |reader, height| Ok((height, reader.block_number().await?)))
                .await
        })
        .await
        .unwrap();
        assert_eq!(result, Ok((10, 11)));
    }
}
