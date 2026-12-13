//! Load a single optional TOML file. Keep RPC URLs out of error messages.
use std::{
    collections::HashMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use clap::ValueEnum;
use evm_glance::{AmountFormat, Strategy, chain, default_chain, parse_chain};
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Policy {
    /// Try nodes in order until one succeeds.
    Fallback,
    /// Query all nodes and keep the first successful result.
    Race,
    /// Rotate the first node per input row, with failover.
    RoundRobin,
}

impl From<Policy> for Strategy {
    fn from(policy: Policy) -> Self {
        match policy {
            Policy::Fallback => Self::Fallback,
            Policy::Race => Self::Race,
            Policy::RoundRobin => Self::RoundRobin,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum DefaultChain {
    Name(String),
    Id(u64),
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    cache: crate::cache::Settings,
    #[serde(default)]
    display: Display,
    chain: Option<DefaultChain>,
    strategy: Option<Policy>,
    #[serde(default)]
    chains: HashMap<String, Network>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Display {
    #[serde(default, deserialize_with = "display_unit")]
    unit: Option<AmountFormat>,
}

// Use the same grammar as --unit, including its exponent bounds. Leave an
// omitted setting as None so automatic pipe output can keep raw integers.
fn display_unit<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<AmountFormat>, D::Error> {
    String::deserialize(de)?
        .parse()
        .map(Some)
        .map_err(serde::de::Error::custom)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Network {
    #[serde(default, deserialize_with = "one_or_many")]
    rpc: Option<Vec<String>>,
    strategy: Option<Policy>,
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Vec<String>>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Urls {
        One(String),
        Many(Vec<String>),
    }
    Ok(Some(match Urls::deserialize(de)? {
        Urls::One(s) => vec![s],
        Urls::Many(v) => v,
    }))
}

#[derive(Default)]
pub struct Config {
    pub cache: crate::cache::Settings,
    pub unit: Option<AmountFormat>,
    chain: Option<u64>,
    strategy: Option<Policy>,
    networks: HashMap<u64, Network>,
}

fn default_path() -> Option<PathBuf> {
    let root = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::home_dir().map(|p| p.join(".config")))?;
    Some(root.join("evg/config.toml"))
}

pub fn chain_id(name: &str) -> Result<u64, String> {
    parse_chain(name).ok_or_else(|| format!("unknown chain {name:?} (use a name or numeric ID)"))
}

impl Config {
    pub fn load(explicit: Option<&Path>) -> Result<Self, String> {
        let Some(path) = explicit.map(PathBuf::from).or_else(default_path) else {
            return Ok(Self::default());
        };
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if explicit.is_none() && e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Self::parse(&raw).map_err(|msg| format!("{}: {msg}", path.display()))
    }

    fn parse(raw: &str) -> Result<Self, String> {
        let file: File = toml::from_str(raw).map_err(|e| {
            // The standard TOML diagnostic echoes source lines, possibly with API keys.
            let start = e.span().map_or(0, |s| s.start);
            let line = raw.as_bytes()[..start.min(raw.len())]
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1;
            format!("invalid configuration near line {line} (see config.example.toml)")
        })?;
        file.cache.validate()?;
        let mut networks = HashMap::new();
        for (key, network) in file.chains {
            let id = chain_id(&key)?;
            if network
                .rpc
                .as_ref()
                .is_some_and(|v| v.is_empty() || v.iter().any(|s| s.trim().is_empty()))
            {
                return Err(format!(
                    "chains.{key}.rpc must contain at least one nonempty URL"
                ));
            }
            if networks.insert(id, network).is_some() {
                return Err(format!("multiple configurations for chain {id}"));
            }
        }
        Ok(Self {
            cache: file.cache,
            unit: file.display.unit,
            chain: match file.chain {
                Some(DefaultChain::Name(name)) => Some(chain_id(&name)?),
                Some(DefaultChain::Id(n)) => Some(n),
                None => None,
            },
            strategy: file.strategy,
            networks,
        })
    }

    /// With a single explicit endpoint, use its reported chain unless pinned.
    /// With several endpoints the expected chain must be deterministic, even
    /// when a node on the wrong network answers a race first.
    pub fn expected_chain(&self, cli: &crate::Cli, token: &str) -> Option<u64> {
        cli.chain
            .or(self.chain)
            .or_else(|| (cli.rpc_url.len() != 1).then(|| default_chain(token).unwrap_or(1)))
    }

    pub fn endpoints<'a>(
        &'a self,
        cli: &'a crate::Cli,
        expected: Option<u64>,
    ) -> Result<(Vec<&'a str>, Strategy), String> {
        let network = expected.and_then(|id| self.networks.get(&id));
        let strategy = cli
            .strategy
            .or_else(|| network.and_then(|n| n.strategy))
            .or(self.strategy)
            .unwrap_or(Policy::Fallback);
        let urls = if !cli.rpc_url.is_empty() {
            Some(&cli.rpc_url)
        } else {
            network.and_then(|n| n.rpc.as_ref())
        };
        let urls = match urls {
            Some(urls) => urls.iter().map(|s| s.trim()).collect(),
            None => vec![
                expected
                    .and_then(chain)
                    .ok_or("no built-in RPC for this chain, supply --rpc")?
                    .rpc_url,
            ],
        };
        Ok((urls, strategy.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn precedence_and_inference() {
        let cfg = Config::parse(
            r#"
            strategy = "race"
            [chains.bsc]
            rpc = ["http://node1", "http://node2"]
            strategy = "round-robin"
        "#,
        )
        .unwrap();
        let mut cli = crate::Cli::parse_from(["evg", "wbnb"]);
        // This unit test exercises the file layer independently of shell settings.
        cli.chain = None;
        cli.rpc_url.clear();
        cli.strategy = None;
        let id = cfg.expected_chain(&cli, "wbnb");
        assert_eq!(id, Some(56));
        assert_eq!(
            cfg.endpoints(&cli, id).unwrap(),
            (vec!["http://node1", "http://node2"], Strategy::RoundRobin)
        );
        let cli = crate::Cli::parse_from([
            "evg",
            "-c",
            "bsc",
            "-r",
            "http://local",
            "--strategy",
            "fallback",
            "usdt",
        ]);
        assert_eq!(
            cfg.endpoints(&cli, Some(56)).unwrap(),
            (vec!["http://local"], Strategy::Fallback)
        );
        assert_eq!(cfg.expected_chain(&cli, "usdt"), Some(56));
    }

    #[test]
    fn numeric_chain_and_single_endpoint() {
        let cfg =
            Config::parse("chain = 31337\n[chains.31337]\nrpc = 'http://localhost:8545'").unwrap();
        assert_eq!(cfg.chain, Some(31337));
        assert_eq!(
            cfg.networks[&31337].rpc.as_ref().unwrap(),
            &["http://localhost:8545"]
        );
    }

    #[test]
    fn display_unit_distinguishes_unset_from_explicit_scientific() {
        assert_eq!(Config::default().unit, None);
        assert_eq!(Config::parse("").unwrap().unit, None);
        assert_eq!(Config::parse("[display]").unwrap().unit, None);
        for (unit, expected) in [
            ("e*", AmountFormat::Scientific),
            ("default", AmountFormat::Scientific),
            ("e18", AmountFormat::Exponent(18)),
            ("token", AmountFormat::Token),
            ("raw", AmountFormat::Raw),
        ] {
            let cfg = Config::parse(&format!("[display]\nunit = '{unit}'")).unwrap();
            assert_eq!(cfg.unit, Some(expected));
        }
    }

    #[test]
    fn rejects_mistakes_and_redacts_secrets() {
        for file in [
            "[display]\nunit = 'e256'",
            "[display]\nunit = 18",
            "[display]\nunits = 'e18'",
            "[display]\nunit = 'https://bad/private-key'",
            "rpc = ['https://bad/private-key']",
            "[chains.bsc]\nrpc = []",
            "[chains.bsc]\n[chains.56]",
            "strategy = 'fast-ish'",
            "[chains.bsc]\nrpc = ['https://bad/private-key'",
        ] {
            let err = Config::parse(file).err().expect("should be invalid");
            assert!(!err.contains("private-key"));
        }
    }
}
