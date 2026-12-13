mod args;
mod cache;
mod completion;
mod config;
mod getter_help;
mod output;
mod pool_query;
mod query;
mod template;
mod view;

use std::{
    collections::{HashMap, hash_map::Entry},
    env,
    io::{self, BufRead, IsTerminal, Write},
    process::ExitCode,
};

use clap::{CommandFactory, Parser};
use evm_glance::{Address, AmountFormat, Pool, PoolError, ResolveError, Snapshot, resolve};
use thiserror::Error;

use args::{Cli, Output};
use cache::Cache;
use config::Config;
use output::{Format, Record};
use query::{Answer, Query, ReadOptions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use template::Template;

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
    template: Template,
    config: Config,
    cache: Option<Cache>,
    // Keep one block and one rotation cursor per network for the entire stream.
    snapshots: HashMap<Option<u64>, Snapshot>,
}

/// A cached query is a snapshot, including the chain and block actually read.
/// Keeping those alongside the answer prevents a TTL hit from being labelled
/// with a newly requested or newly observed height.
#[derive(Serialize, Deserialize)]
struct StoredAnswer {
    chain_id: u64,
    block: u64,
    address: Address,
    answer: Answer,
}

impl Session<'_> {
    async fn row(&mut self, token: &str, args: &[String]) -> Result<String, Error> {
        let query = Query::parse_for(self.template, args).map_err(Error::Usage)?;
        if query != Query::Info
            && (self.cli.account.is_some() || self.cli.basic || self.cli.extended)
        {
            return Err(Error::Usage(
                "--basic, --extended and --account apply to token overviews only".into(),
            ));
        }
        let configured_unit = self.cli.unit.or(self.config.unit);
        let unit = if self.cli.units {
            AmountFormat::Token
        } else if self.cli.raw {
            AmountFormat::Raw
        } else {
            configured_unit.unwrap_or_default()
        };
        let format = Format::choose(self.cli, query, configured_unit.is_some())
            .map_err(|s| Error::Usage(s.into()))?;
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
                template: self.template,
                chain_id: id,
                block: None,
                cache_age_secs: None,
                address,
                query,
                answer: Answer::Scalar {
                    raw: address.to_string(),
                    decimals: None,
                },
            }
            .render(format, self.cli.color, unit)
            .map_err(Error::Unavailable);
        }

        let options = ReadOptions {
            template: self.template,
            extended: query == Query::Info
                && (self.cli.extended || (format == Format::Pretty && !self.cli.basic)),
            scale: query.uses_decimals()
                && self.template != Template::Erc721
                && matches!(unit, AmountFormat::Auto | AmountFormat::Token)
                && matches!(format, Format::Pretty | Format::Value),
            account: self.cli.account,
            spender: self.cli.spender,
        };
        let key = if self.cache.is_some() && query != Query::Address {
            let (urls, strategy) = self
                .config
                .endpoints(self.cli, expected)
                .map_err(Error::Usage)?;
            // The requested block (None for latest), not the newly observed
            // head, identifies a TTL-cached query. This lookup must precede ALL
            // RPC work, including chain ID and block-number requests.
            let token_key = resolved.map_or_else(
                || token.trim().to_ascii_lowercase(),
                |address| address.to_string(),
            );
            let identity = (
                env!("CARGO_PKG_VERSION"),
                urls,
                format!("{strategy:?}"),
                expected,
                self.cli.block,
                token_key,
                query,
                options,
            );
            // Persist only the digest, never credentials inside RPC URLs.
            serde_json::to_vec(&identity).ok().map(Sha256::digest)
        } else {
            None
        };
        if !self.cli.refresh
            && let Some(hit) = key.as_ref().and_then(|k| self.cache.as_mut()?.get_entry(k))
            && let Ok(saved) = serde_json::from_slice::<StoredAnswer>(&hit.data)
            && saved.answer.complete()
            && expected.is_none_or(|id| saved.chain_id == id)
            && self.cli.block.is_none_or(|height| saved.block == height)
            && resolved.is_none_or(|address| saved.address == address)
        {
            return Record {
                template: self.template,
                chain_id: saved.chain_id,
                block: Some(saved.block),
                cache_age_secs: Some(hit.age_secs),
                address: saved.address,
                query,
                answer: saved.answer,
            }
            .render(format, self.cli.color, unit)
            .map_err(Error::Unavailable);
        }

        // A miss or explicit refresh takes one chain-checked snapshot. If the
        // network read fails, report the failure and retain any previous cache
        // entry; an unsuccessful refresh must never silently return stale data.
        let at = self.snapshot(expected).await?;
        let chain_id = at.chain_id;
        let block = at.block;
        let address = match resolved {
            Some(address) => address,
            None => resolve(chain_id, token).map_err(|e| input_error(token, e))?,
        };
        let answer = at
            .run(|rpc, height| query.read(rpc, address, height, options))
            .await?;
        let record = Record {
            template: self.template,
            chain_id,
            block: Some(block),
            cache_age_secs: None,
            address,
            query,
            answer,
        };
        let text = record
            .render(format, self.cli.color, unit)
            .map_err(Error::Unavailable)?;
        // Cache data, not terminal text. Changing exponents or colors reuses
        // the same answer. Automatic and token units also retain decimals so
        // a cache hit can choose its exponent without contacting a node.
        if record.answer.complete()
            && let (Some(cache), Some(key)) = (&mut self.cache, key)
            && let Ok(bytes) = serde_json::to_vec(&StoredAnswer {
                chain_id,
                block,
                address,
                answer: record.answer,
            })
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
    let usage = || Error::Usage("expected evg cache info|clear [-o json|table|auto]".into());
    if cli.no_cache
        || cli.refresh
        || cli.units
        || cli.raw
        || cli.unit.is_some()
        || cli.output == Some(Output::Value)
        || cli.account.is_some()
        || cli.extended
        || cli.basic
    {
        return Err(usage());
    }
    let action = match cli.query.as_slice() {
        [] => "info",
        [action] if matches!(action.as_str(), "info" | "clear") => action,
        _ => return Err(usage()),
    };
    let mut cache = Cache::open(settings)?;
    let mut stdout = io::stdout().lock();
    let json = match cli.output {
        Some(Output::Json) => true,
        Some(Output::Table) => false,
        _ => cli.json || (!cli.pretty && !stdout.is_terminal()),
    };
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
    if let Some(result) = completion::run(&cli) {
        return result;
    }
    if cli.token.as_deref() == Some("templates") {
        // All discovery forms are local, including examples and reverse lookup.
        let help = output::templates::render(&cli).map_err(Error::Usage)?;
        writeln!(io::stdout().lock(), "{help}")?;
        return Ok(0);
    }
    if cli.list {
        output::list(&cli, &mut io::stdout().lock())?;
        return Ok(0);
    }
    if cli.token.is_none() && io::stdin().is_terminal() {
        Cli::command().print_help()?;
        return Ok(0);
    }
    // Only the leading command can request cache management. A template's
    // target must never be reinterpreted as an administrative command.
    let cache_command = cli.token.as_deref() == Some("cache");
    let selected = cli.token.as_deref().and_then(Template::parse);
    let template = selected.unwrap_or_default();
    if selected.is_some() {
        let Some(target) = cli.query.first() else {
            return Err(Error::Usage(format!(
                "missing {target}\n  Read  evg {name} {target} [GETTER ...]\n  Help  evg templates {name}",
                name = template.name(),
                target = template.target()
            )));
        };
        // A getter supplied in the target position is a common mix-up
        // with offline help. A real built-in ticker always takes priority.
        if let Some((getter, args)) = template.getter(target)
            && evm_glance::default_chain(target).is_none()
        {
            return Err(Error::Usage(format!(
                "missing {target} before {getter}\n  Read  evg {name} {target} {query}\n  Help  evg templates {name} {getter}",
                name = template.name(),
                target = template.target(),
                query = format!("{getter} {args}").trim_end()
            )));
        }
        cli.token = Some(cli.query.remove(0));
    }
    if template.is_pool() && (cli.account.is_some() || cli.basic || cli.extended) {
        return Err(Error::Usage(format!(
            "--account, --basic and --extended apply to ERC token overviews; use evg templates {} for pool getters",
            template.name()
        )));
    }
    if (template == Template::Erc1155 && cli.account.is_some())
        || (template == Template::Erc721 && cli.spender.is_some())
    {
        return Err(Error::Usage("this template does not support those account overview fields; use a getter from evg templates NAME".into()));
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
    if cache_command {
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
        template,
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
    completion::complete();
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
