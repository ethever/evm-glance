mod cache;
mod config;
mod output;
mod query;

use std::{
    collections::{HashMap, hash_map::Entry},
    env,
    io::{self, BufRead, IsTerminal, Write},
    path::PathBuf,
    process::ExitCode,
};

use clap::{ArgGroup, CommandFactory, Parser};
use evm_glance::{Address, Pool, PoolError, ResolveError, Snapshot, resolve};
use thiserror::Error;

use cache::Cache;
use config::{Config, Policy};
use output::{Format, Record};
use query::{Answer, Query, ReadOptions};
use sha2::{Digest, Sha256};

const EXAMPLES: &str = "Queries:
  evg weth                        Overview of Ethereum WETH
  evg wbnb                        Overview of BNB Smart Chain WBNB
  evg TOKEN --account OWNER [--spender SPENDER]  Add balance and allowance
  evg TOKEN name|symbol|decimals|totalSupply|address
  evg TOKEN OWNER                 Short for balanceOf OWNER
  evg TOKEN balanceOf OWNER [ID]  ERC-20, ERC-721 or ERC-1155 (with ID)
  evg weth balanceOf 0            Zero address balance, same as evg weth 0
  evg TOKEN allowance OWNER SPENDER
  evg TOKEN ownerOf ID            ERC-721 owner
  evg TOKEN tokenURI ID           ERC-721 metadata URI
  evg TOKEN uri ID                ERC-1155 metadata URI template

OWNER and SPENDER accept 40 hex digits, 0x-prefixed hex (1–40 digits), or an
unsigned decimal integer up to 160 bits. Exactly 40 bare digits count as hex.
Short values are padded on the left. Use 0, zero or az for the zero address.
Aliases include balance and bal for balanceOf, and supply for totalSupply.

Cache:
  evg cache info [--json]        Inspect cache size, expiry and limits
  evg cache clear [--json]       Remove local results
  evg --no-cache usdc            Bypass the cache for this run

Pipes:
  evg weth | jq -r .total_supply
  printf 'weth\\nwbnb\\n' | evg - symbol
  evg usdc balanceOf - --units < holders.txt

A pipe gets one JSON object per overview or one plain value per field.
Use - for one positional argument to read it line by line from stdin.
Run evg --list to see built-in aliases. ETH_RPC_URL also works.";

#[derive(Parser)]
#[command(name="evg", version, about="Read EVM token state by address or symbol", after_help=EXAMPLES)]
#[command(group(ArgGroup::new("format").args(["raw","pretty","json","units"])))]
struct Cli {
    /// Contract address, built-in token shortcut, or - for stdin
    token: Option<String>,

    /// Field and arguments, or just an owner address
    #[arg(value_name = "QUERY")]
    query: Vec<String>,

    /// Network name or numeric chain ID
    #[arg(short, long, env="EVG_CHAIN", value_parser=config::chain_id)]
    chain: Option<u64>,

    /// HTTP(S) endpoint. Repeat or use a comma-separated list
    #[arg(
        short,
        long,
        env = "EVG_RPC_URLS",
        hide_env_values = true,
        value_delimiter = ',',
        value_name = "URL"
    )]
    rpc_url: Vec<String>,

    /// Multi-node selection policy
    #[arg(short, long, env = "EVG_STRATEGY", value_enum)]
    strategy: Option<Policy>,

    /// Read at a fixed height instead of the current head
    #[arg(short, long, value_name = "HEIGHT")]
    block: Option<u64>,

    /// Use this TOML file instead of $XDG_CONFIG_HOME/evg/config.toml
    #[arg(long, env = "EVG_CONFIG", value_name = "FILE")]
    config: Option<PathBuf>,

    /// Skip the local configuration file
    #[arg(long)]
    no_config: bool,

    /// Skip both cache lookups and writes
    #[arg(long)]
    no_cache: bool,

    /// Show built-in shortcuts offline, optionally filtered with --chain
    #[arg(short, long, conflicts_with_all=["token","units"])]
    list: bool,

    /// Include this account's balance in the overview
    #[arg(long, value_name = "OWNER", value_parser = query::address, conflicts_with = "list")]
    account: Option<Address>,

    /// Also include allowance(OWNER, SPENDER) in the overview
    #[arg(long, value_parser = query::address, requires = "account")]
    spender: Option<Address>,

    /// Skip optional contract and proxy queries in the table
    #[arg(long, conflicts_with_all = ["extended", "list"])]
    basic: bool,

    /// Add contract and proxy details to JSON (default for tables)
    #[arg(long, conflicts_with = "list")]
    extended: bool,

    /// Color tables. Use --pretty --color always to force colors in a pipe
    #[arg(long, value_enum, default_value_t, env = "EVG_COLOR")]
    color: clap::ColorChoice,

    /// One compact JSON object per result
    #[arg(short, long)]
    json: bool,

    /// Show the human-readable view even in a pipe
    #[arg(short, long)]
    pretty: bool,

    /// Print a scalar value, using base units for amounts
    #[arg(long)]
    raw: bool,

    /// Print an exact decimal amount using the contract's decimals()
    #[arg(short, long)]
    units: bool,
}

#[derive(Debug, Error)]
enum Error {
    #[error("{0}")]
    Usage(String),
    #[error(transparent)]
    Rpc(#[from] PoolError),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("{0}")]
    Unavailable(&'static str),
}

impl Error {
    fn code(&self) -> u8 {
        if matches!(self, Self::Usage(_)) { 2 } else { 1 }
    }
}

fn input_error(token: &str, err: ResolveError) -> Error {
    Error::Usage(format!("{token:?}: {err}. See evg --list"))
}

struct Session<'a> {
    cli: &'a Cli,
    config: Config,
    cache: Option<Cache>,
    // Keep one block and one rotation cursor per network for the entire stream.
    snapshots: HashMap<Option<u64>, Snapshot>,
}

impl Session<'_> {
    async fn row(&mut self, token: &str, args: &[String]) -> Result<String, Error> {
        let query = Query::parse(args).map_err(Error::Usage)?;
        if query != Query::Info
            && (self.cli.account.is_some() || self.cli.basic || self.cli.extended)
        {
            return Err(Error::Usage(
                "--basic, --extended and --account apply to token overviews only".into(),
            ));
        }
        let format = Format::choose(self.cli, query).map_err(|s| Error::Usage(s.into()))?;
        let expected = self.config.expected_chain(self.cli, token);
        // Resolve locally first where possible. A single custom node can instead
        // supply the network via eth_chainId, e.g. on a private development chain.
        let resolved = expected
            .map(|id| resolve(id, token))
            .transpose()
            .map_err(|e| input_error(token, e))?;
        if query == Query::Address
            && let (Some(id), Some(address)) = (expected, resolved)
        {
            return Record {
                chain_id: id,
                block: None,
                address,
                query,
                answer: Answer::Scalar {
                    raw: address.to_string(),
                    units: None,
                },
            }
            .render(format, self.cli.color)
            .map_err(Error::Unavailable);
        }

        let options = ReadOptions {
            extended: query == Query::Info
                && (self.cli.extended || (format == Format::Pretty && !self.cli.basic)),
            scale: query.is_amount() && matches!(format, Format::Pretty | Format::Units),
            account: self.cli.account,
            spender: self.cli.spender,
        };
        // A pinned height and an independently known chain are sufficient
        // for a cache hit. Never use a cached "latest" height or infer the
        // chain of an unpinned custom RPC from a previous invocation.
        let (chain_id, block) = match expected.zip(self.cli.block) {
            Some(pair) => pair,
            None => {
                let at = self.snapshot(expected).await?;
                (at.chain_id, at.block)
            }
        };
        let address = match resolved {
            Some(a) => a,
            None => resolve(chain_id, token).map_err(|e| input_error(token, e))?,
        };

        let key = if self.cache.is_some() && query != Query::Address {
            let (urls, strategy) = self
                .config
                .endpoints(self.cli, expected)
                .map_err(Error::Usage)?;
            // A structured JSON tuple avoids concatenation collisions. Only the
            // digest is persisted. No provider URL is stored in the database.
            let identity = (
                env!("CARGO_PKG_VERSION"),
                urls,
                format!("{strategy:?}"),
                chain_id,
                block,
                address,
                query,
                options,
            );
            serde_json::to_vec(&identity).ok().map(Sha256::digest)
        } else {
            None
        };
        let hit = key
            .as_ref()
            .and_then(|k| self.cache.as_mut()?.get(k))
            .and_then(|bytes| serde_json::from_slice::<Answer>(&bytes).ok())
            .filter(Answer::complete);
        let cached = hit.is_some();
        let answer = match hit {
            Some(answer) => answer,
            None => {
                self.snapshot(expected)
                    .await?
                    .run(|rpc, height| query.read(rpc, address, height, options))
                    .await?
            }
        };
        let record = Record {
            chain_id,
            block: Some(block),
            address,
            query,
            answer,
        };
        let text = record
            .render(format, self.cli.color)
            .map_err(Error::Unavailable)?;
        // Only store typed answers after a successful read and render. A
        // different terminal width or color setting then needs no extra RPC.
        if !cached
            && record.answer.complete()
            && let (Some(cache), Some(key)) = (&mut self.cache, key)
            && let Ok(bytes) = serde_json::to_vec(&record.answer)
        {
            cache.put(&key, &bytes);
        }
        Ok(text)
    }

    async fn snapshot(&mut self, expected: Option<u64>) -> Result<&Snapshot, Error> {
        Ok(match self.snapshots.entry(expected) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let (urls, strategy) = self
                    .config
                    .endpoints(self.cli, expected)
                    .map_err(Error::Usage)?;
                let pool = Pool::new(&urls, expected, strategy)
                    .map_err(|e| Error::Usage(e.to_string()))?;
                e.insert(pool.snapshot(self.cli.block).await?)
            }
        })
    }
}

fn manage_cache(cli: &Cli, settings: cache::Settings) -> Result<u8, Error> {
    let usage = || Error::Usage("expected evg cache info|clear [--json]".into());
    if cli.no_cache || cli.units || cli.raw || cli.account.is_some() || cli.extended || cli.basic {
        return Err(usage());
    }
    let action = match cli.query.as_slice() {
        [] => "info",
        [action] if matches!(action.as_str(), "info" | "clear") => action,
        _ => return Err(usage()),
    };
    let mut cache = Cache::open(settings)?;
    let mut stdout = io::stdout().lock();
    let json = cli.json || (!cli.pretty && !stdout.is_terminal());
    if action == "clear" {
        let count = cache.clear()?;
        if json {
            writeln!(stdout, "{}", serde_json::json!({"cleared":count}))?;
        } else {
            writeln!(stdout, "Cleared {count} cached results")?;
        }
    } else {
        let info = cache.info()?;
        if json {
            writeln!(stdout, "{info}")?;
        } else {
            writeln!(stdout, "{}", output::cache_info(&info, cli.color))?;
        }
    }
    Ok(0)
}

async fn run(mut cli: Cli) -> Result<u8, Error> {
    if cli.list {
        output::list(&cli, &mut io::stdout().lock())?;
        return Ok(0);
    }
    if cli.token.is_none() && io::stdin().is_terminal() {
        Cli::command().print_help()?;
        return Ok(0);
    }
    if cli.rpc_url.is_empty()
        && let Ok(url) = env::var("ETH_RPC_URL")
    {
        cli.rpc_url.push(url);
    }
    let config = if cli.no_config {
        Config::default()
    } else {
        Config::load(cli.config.as_deref()).map_err(Error::Usage)?
    };
    if cli.token.as_deref() == Some("cache") {
        return manage_cache(&cli, config.cache);
    }
    // Local cache failures must never turn a healthy chain read into a CLI error.
    let cache = if !cli.no_cache && config.cache.enabled {
        Cache::open(config.cache).ok()
    } else {
        None
    };
    let mut fields = vec![cli.token.take().unwrap_or_else(|| "-".into())];
    fields.append(&mut cli.query);
    let mut session = Session {
        cli: &cli,
        config,
        cache,
        snapshots: HashMap::new(),
    };
    let mut stdout = io::stdout().lock();
    let mut slots = fields
        .iter()
        .enumerate()
        .filter(|(_, s)| *s == "-")
        .map(|(i, _)| i);
    let Some(slot) = slots.next() else {
        writeln!(stdout, "{}", session.row(&fields[0], &fields[1..]).await?)?;
        return Ok(0);
    };
    if slots.next().is_some() {
        return Err(Error::Usage("use - in only one argument at a time".into()));
    }

    let mut status = 0;
    for (i, line) in io::stdin().lock().lines().enumerate() {
        let line = line?;
        let value = line.trim();
        if value.is_empty() {
            continue;
        }
        value.clone_into(&mut fields[slot]);
        match session.row(&fields[0], &fields[1..]).await {
            Ok(result) => writeln!(stdout, "{result}")?,
            Err(error) => {
                eprintln!("evg: line {}: {error}", i + 1);
                status = status.max(error.code());
            }
        }
    }
    Ok(status)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(status) => ExitCode::from(status),
        // A downstream consumer such as head may have all the data it needs.
        Err(Error::Io(e)) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("evg: {e}");
            ExitCode::from(e.code())
        }
    }
}
