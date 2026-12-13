//! Command-line syntax and help. Keep legacy switches out of the quick start.
use std::path::PathBuf;

use clap::{ArgGroup, ColorChoice, Parser, ValueEnum};
use evm_glance::{Address, AmountFormat};

use crate::{
    config::{self, Policy},
    query,
};

const EXAMPLES: &str = "Examples:
  evg weth                                     Token overview
  evg erc20 weth balanceOf 0                   Zero address balance
  evg uniswap-v2 ADDRESS getReserves            Pair reserves and timestamp
  evg uniswap-v3 ADDRESS slot0                  Pool price, tick and state
  evg weth --unit 'e*'                         Scientific notation
  evg weth balanceOf 0 -o value --unit token    Balance in WETH
  evg templates uniswap-v2                     List pair queries
  evg templates uniswap-v2 name                Explain the LP token name
  evg templates name                           Find templates supporting name
  evg completions bash                         Print a Bash completion script";

const REFERENCE: &str = "Queries after evg TOKEN:
  name, symbol, decimals, totalSupply, address
  balanceOf OWNER           ERC-20 balance or ERC-721 count (also just OWNER)
  allowance OWNER SPENDER   Remaining ERC-20 allowance
  ownerOf ID, tokenURI ID   ERC-721 owner or metadata URI
  balanceOf OWNER ID        ERC-1155 balance for one token ID
  uri ID                    ERC-1155 metadata URI template

Use 0, zero or az for the zero address. OWNER and SPENDER also accept 40 hex
digits, 0x-prefixed hex (1–40 digits) or a 160-bit unsigned decimal integer.
Exactly 40 bare digits count as hex. IDs accept decimal or 0x-prefixed hex.

Offline help (no address needed):
  evg templates                    List templates
  evg templates TEMPLATE           Show queries, return types and meanings
  evg templates TEMPLATE GETTER    Explain one query and show a runnable example
  evg templates GETTER             Find the query across templates

Read a contract: evg TEMPLATE TARGET [GETTER [ARGS...]]
  auto                      Detect the token interface (default)
  erc20, erc721, erc1155    Select a token interface explicitly
  uniswap-v2 ADDRESS        Pair reserves, cumulative prices and LP token state
  uniswap-v3 ADDRESS        Pool price, liquidity, fees, ticks and positions

Pipes:
  Use - in one argument to read one input per line from stdin.
  printf 'weth\\nwbnb\\n' | evg - symbol
  evg usdc balanceOf - --unit token < holders.txt

Cache commands:
  evg cache info            Show size, expiry and limits
  evg cache clear           Remove all cached results

Shell completion (offline):
  evg completions SHELL     Print a script for bash, zsh, fish, powershell
                            or elvish. Keep evg on PATH.
  source <(evg completions bash)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Output {
    Auto,
    Table,
    Json,
    Value,
}

#[derive(Parser)]
#[command(
    name = "evg",
    version,
    about = "Read EVM token and Uniswap pool state",
    override_usage = "evg [OPTIONS] [TOKEN] [QUERY]...
       evg [OPTIONS] TEMPLATE TARGET [QUERY]...
       evg templates [TEMPLATE] [GETTER]
       evg completions SHELL",
    after_help = format!("{EXAMPLES}\n\nUse evg --help for all options and supported queries."),
    after_long_help = format!("{EXAMPLES}\n\n{REFERENCE}"),
    group(ArgGroup::new("format").args(["output", "raw", "pretty", "json", "units"]))
)]
pub(crate) struct Cli {
    /// Contract address, built-in symbol or - for stdin
    pub(crate) token: Option<String>,

    /// Field and arguments, or an owner address. Omit for an overview
    #[arg(value_name = "QUERY", allow_negative_numbers = true)]
    pub(crate) query: Vec<String>,

    /// List built-in symbols offline, optionally filtered by --chain
    #[arg(short, long, conflicts_with_all = ["token", "units", "unit"])]
    pub(crate) list: bool,

    /// Include the owner's balance in the overview
    #[arg(
        long,
        help_heading = "Overview",
        hide_short_help = true,
        value_name = "OWNER",
        value_parser = query::address,
        conflicts_with = "list"
    )]
    pub(crate) account: Option<Address>,

    /// Also show the allowance granted to this spender by --account
    #[arg(
        long,
        help_heading = "Overview",
        hide_short_help = true,
        value_parser = query::address,
        requires = "account"
    )]
    pub(crate) spender: Option<Address>,

    /// Skip optional contract and proxy queries in the table
    #[arg(
        long,
        help_heading = "Overview",
        hide_short_help = true,
        conflicts_with_all = ["extended", "list"]
    )]
    pub(crate) basic: bool,

    /// Add contract and proxy details to JSON (the default in tables)
    #[arg(
        long,
        help_heading = "Overview",
        hide_short_help = true,
        conflicts_with = "list"
    )]
    pub(crate) extended: bool,

    /// Network name or numeric chain ID
    #[arg(
        short,
        long,
        help_heading = "RPC",
        env = "EVG_CHAIN",
        hide_env_values = true,
        value_parser = config::chain_id
    )]
    pub(crate) chain: Option<u64>,

    /// Read this block instead of the cached latest snapshot
    #[arg(short, long, help_heading = "RPC", value_name = "HEIGHT")]
    pub(crate) block: Option<u64>,

    /// HTTP(S) node URL (repeatable)
    #[arg(
        short = 'r',
        long = "rpc",
        alias = "rpc-url",
        help_heading = "RPC",
        env = "EVG_RPC_URLS",
        hide_env_values = true,
        value_delimiter = ',',
        value_name = "URL",
        long_help = "Repeat --rpc or pass comma-separated HTTP(S) URLs.\nEVG_RPC_URLS takes precedence over ETH_RPC_URL."
    )]
    pub(crate) rpc_url: Vec<String>,

    /// Choose how to query multiple RPC nodes (default fallback)
    #[arg(
        short,
        long,
        help_heading = "RPC",
        hide_short_help = true,
        env = "EVG_STRATEGY",
        hide_env_values = true,
        value_enum,
        value_name = "POLICY"
    )]
    pub(crate) strategy: Option<Policy>,

    /// Choose table, json or a single value (default auto)
    #[arg(
        short,
        long,
        help_heading = "Output",
        value_enum,
        hide_possible_values = true,
        value_name = "FORMAT",
        long_help = "Choose the output format.
  auto   Tables in a terminal (default). In a pipe, print JSON for
         overviews and plain values for fields. Piped amounts stay
         raw integers unless you set --unit or [display].unit.
  table  Show a table with query context, even in a pipe.
  json   One object per result. Amounts are raw decimal strings.
         JSON ignores --unit.
  value  Print one field. Format amounts even in a pipe."
    )]
    pub(crate) output: Option<Output>,

    /// Use decimals() by default, or 'e*', eN, token, raw
    #[arg(
        long,
        help_heading = "Output",
        value_name = "UNIT",
        conflicts_with_all = ["raw", "units"],
        long_help = "Use --unit default to override [display].unit for this run.
  default  Use decimals() as the exponent (12 WETH = 12e18).
           Fall back to 'e*' if decimals() is unavailable.
  'e*'     Use scientific notation (12 WETH = 1.2e19).
  eN       Fix the exponent from e0 to e255.
  token    Show token units without an exponent (12 WETH = 12).
  raw      Base-unit integer (12 WETH = 12000000000000000000)."
    )]
    pub(crate) unit: Option<AmountFormat>,

    /// Color tables. Use -o table --color always to force colors in a pipe
    #[arg(
        long,
        help_heading = "Output",
        hide_short_help = true,
        value_enum,
        default_value_t,
        env = "EVG_COLOR",
        hide_env_values = true
    )]
    pub(crate) color: ColorChoice,

    /// Read this TOML file instead of $XDG_CONFIG_HOME/evg/config.toml
    #[arg(
        long,
        help_heading = "Config",
        hide_short_help = true,
        env = "EVG_CONFIG",
        hide_env_values = true,
        value_name = "FILE"
    )]
    pub(crate) config: Option<PathBuf>,

    /// Skip the local configuration file
    #[arg(long, help_heading = "Config", hide_short_help = true)]
    pub(crate) no_config: bool,

    /// Fetch fresh data and replace cached results
    #[arg(
        long,
        help_heading = "Cache",
        conflicts_with = "no_cache",
        long_help = "Fetch fresh data and replace cached results. Without --refresh,
latest queries can reuse cached data for 12 hours by default."
    )]
    pub(crate) refresh: bool,

    /// Skip cache reads and writes for this run
    #[arg(long, help_heading = "Cache", hide_short_help = true)]
    pub(crate) no_cache: bool,

    // Preserve existing scripts while documenting just one syntax per option.
    #[arg(short, long, hide = true)]
    pub(crate) json: bool,
    #[arg(short, long, hide = true)]
    pub(crate) pretty: bool,
    #[arg(long, hide = true)]
    pub(crate) raw: bool,
    #[arg(short, long, hide = true)]
    pub(crate) units: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn refresh_cannot_bypass_cache_writes() {
        assert!(!Cli::parse_from(["evg", "weth"]).refresh);
        assert!(Cli::parse_from(["evg", "weth", "--refresh"]).refresh);
        let err = Cli::try_parse_from(["evg", "weth", "--refresh", "--no-cache"])
            .err()
            .unwrap();
        assert_eq!(err.kind(), ErrorKind::ArgumentConflict);
    }

    #[test]
    fn signed_pool_indices_keep_following_options_parseable() {
        for getter in ["ticks", "tickBitmap"] {
            let cli = Cli::parse_from(["evg", "uniswap-v3", "pool", getter, "-60", "-o", "json"]);
            assert_eq!(cli.query, ["pool", getter, "-60"]);
            assert_eq!(cli.output, Some(Output::Json));
        }
        assert!(Cli::try_parse_from(["evg", "uniswap-v3", "pool", "--typo"]).is_err());
    }

    #[test]
    fn output_and_unit_can_be_selected_independently() {
        let cli = Cli::parse_from(["evg", "weth", "supply", "-o", "value", "--unit", "e18"]);
        assert_eq!(cli.output, Some(Output::Value));
        assert_eq!(cli.unit, Some(AmountFormat::Exponent(18)));
        for legacy in ["--raw", "-j", "-p", "-u"] {
            assert!(Cli::try_parse_from(["evg", "weth", "supply", legacy]).is_ok());
            let err = Cli::try_parse_from(["evg", "weth", "supply", legacy, "-o", "value"])
                .err()
                .unwrap();
            assert_eq!(err.kind(), ErrorKind::ArgumentConflict);
        }
    }

    #[test]
    fn rpc_url_alias_accepts_the_same_endpoint_list() {
        for flag in ["-r", "--rpc", "--rpc-url"] {
            let cli = Cli::parse_from(["evg", "weth", flag, "http://one,http://two"]);
            assert_eq!(cli.rpc_url, ["http://one", "http://two"]);
        }
    }
}
