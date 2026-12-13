# evm-glance

English · [简体中文](README.zh-CN.md)

`evg` reads EVM token contracts by address or symbol. Give it a token for an overview, add an account for its balance, or ask for a specific field. No wallet, ABI file or API key required.

![WETH overview at Ethereum block 26621583](docs/terminal.png)

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.1.2 evm-glance-cli

evg weth -b 26621583
evg weth balanceOf 0 -b 26621031
```

The first query shows `name`, `symbol`, `decimals`, `totalSupply` and `balanceOf(self)` on separate rows. Here `self` is the WETH contract address. The second query expands `0` to the zero address and prints its exact balance.

```text
weth.balanceOf 0x0000000000000000000000000000000000000000 = 1,088.924170800877388827
```

Omit `-b` to read the latest block. Try `evg wbnb`, `evg -c base usdc` or `evg 0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2`. Run `evg --list` offline to browse built-in symbols on [six networks](docs/tokens.md).

## Query a field

| After `evg TOKEN` | Result |
| --- | --- |
| `name`, `symbol`, `decimals`, `totalSupply` | Token metadata or total supply |
| `address` | Resolved contract address |
| `balanceOf OWNER` or just `OWNER` | ERC-20 balance or ERC-721 token count |
| `allowance OWNER SPENDER` | Remaining ERC-20 allowance |
| `ownerOf ID` or `tokenURI ID` | ERC-721 owner or metadata URI |
| `balanceOf OWNER ID` or `uri ID` | ERC-1155 balance or unmodified URI template |

`balance` and `bal` are aliases for `balanceOf`. `supply` is an alias for `totalSupply`. Token IDs accept decimal or `0x` hexadecimal integers up to 256 bits. URI queries return the contract's string without fetching the resource.

### Account shortcuts

`OWNER`, `SPENDER`, `--account` and `--spender` accept the same shortcuts. `evg` pads short values on the left with zeros to make a 20-byte address.

| Input | Interpretation |
| --- | --- |
| 40 hex digits, with or without `0x` | A full address takes precedence, even if all 40 characters are decimal digits |
| `0x1`, `0X0a`, `0xdead` | Hexadecimal, 1–40 digits after `0x` or `0X` |
| `1`, `10` | Unsigned decimal, up to 160 bits. `10` is equivalent to `0xa` |
| `0`, `zero`, `az` | The zero address |

`TOKEN` still requires a full contract address or a built-in symbol. For example, `evg weth 0` is shorthand for `evg weth balanceOf 0`.

## Read the overview

```sh
evg usdc --basic
evg usdc --account 0xdead --spender 1
evg usdc --json --extended | jq '{code_size, self_balance, implementation, incomplete}'
```

The terminal shows `protocol` in the header, with separate rows for `chain`, `block` and `address`. All fields use the same block. The terminal includes extended fields by default. Use `--basic` to skip them or `--extended` to include them in JSON.

- **[ERC-20](https://eips.ethereum.org/EIPS/eip-20)** defines `totalSupply`, `balanceOf` and `allowance`. Its metadata fields `name`, `symbol` and `decimals` are optional.
- **Account details** appear with `--account OWNER` as `account` and `balanceOf(account)`. Add `--spender SPENDER` for `spender` and `allowance(account,spender)`.
- **Extended fields** include runtime code size (`codeSize`). For ERC-20 candidates, `evg` also reads `balanceOf(self)` (`self_balance` in JSON), `version`, `paused` (`true` or `false`), `owner` and `cap`. It checks ERC-1967 and ZeppelinOS proxy slots for `proxy.layout`, `proxy.implementation` and `proxy.admin`.
- **Protocol detection** uses ERC-165 declarations for ERC-721 and ERC-1155 and infers ERC-20 from successful reads. This is a heuristic. Verify token identity by chain ID and contract address.

The terminal keeps missing fields visible as `—`. JSON uses `null`. Actual values of `0`, `false` and the zero address remain visible. `incomplete: true` flags an RPC failure during extra reads.

## Use in a pipeline

A terminal uses color for overviews and individual fields. `--pretty` forces a table even in a pipe. Set `--color` or `EVG_COLOR` to `auto`, `never` or `always`. The default `auto` respects `NO_COLOR` and `TERM=dumb`.

Redirected output keeps the original format. Overviews are one compact JSON object per line. Each field produces one plain value. JSON, raw values and `--units` output have no color codes or digit separators.

```sh
evg usdc balanceOf 0xdead -b 26621010 --raw    # 57662888391
evg usdc balanceOf 0xdead -b 26621010 --units  # 57662.888391
evg weth | jq -r .total_supply
printf 'weth\nwbnb\n' | evg - symbol
evg --list -c ethereum | cut -f4 | evg - symbol
evg usdc balanceOf - --json < holders.txt | jq -r '[.owner, .value] | @tsv'
```

- `--raw` prints a single value, with amounts in base units. `--units` scales amounts exactly using `decimals()` and fails if precision is unavailable. `--json` includes chain, height, address and query context. Amounts in JSON are decimal strings in base units.
- Put `-` in one argument position to read it line by line. Blank lines are ignored. Failed rows go to stderr with line numbers, and valid results keep their input order. `--list` emits tab-separated network, chain ID, symbol and address in a pipe.
- Exit codes are `0` for success, `1` for query or I/O failure and `2` for usage or configuration errors. A stream returns the highest code seen.

## Choose a network and nodes

By default `evg` uses [PublicNode](https://publicnode.com/endpoints) over HTTPS. A bare address defaults to Ethereum. `wbnb` selects BNB Smart Chain and `weth` selects Ethereum. Pin the chain with `--chain` or `-c`. A shortcut is resolved only within the selected chain.

```sh
evg -c 1 -r http://127.0.0.1:8545 weth
evg -c 1 -r "$RPC_A" -r "$RPC_B" --strategy race weth
EVG_RPC_URLS="$RPC_A,$RPC_B" evg -c 1 -s round-robin usdc balanceOf - < holders.txt
```

| Strategy | Behavior |
| --- | --- |
| `fallback` (default) | Try each node in order until one completes the query. |
| `race` | Run the full query on competing nodes. Take the first success, skip fast failures and drop pending requests. Each node may still process requests already sent. |
| `round-robin` | Rotate the starting node per input row and retry on the next node after a failure. |

Each node must report the expected chain ID before it receives a contract call. A single explicit `-r` or environment endpoint can supply the chain ID if you did not set one. For multiple URLs, set `-c` to override the normal token defaults. A fast node cannot choose the network for the rest of a pool.

The CLI pins the **height** for the entire input stream and reads all fields of each result from one node. Racing optimizes latency and does not check agreement among providers. A historical `--block` query needs a node with the corresponding state on a cache miss.

### Local configuration

Save [config.example.toml](config.example.toml) as `~/.config/evg/config.toml` or `$XDG_CONFIG_HOME/evg/config.toml`. The following example assumes two local Ethereum nodes and a development chain.

```toml
strategy = "fallback"

[cache]
enabled = true
max_entries = 1024
max_bytes = 8388608
ttl_secs = 43200

[chains.ethereum]
rpc = ["http://127.0.0.1:8545", "http://127.0.0.1:8546"]
strategy = "race"

[chains.31337]
rpc = "http://127.0.0.1:9545"
```

Set a top-level `chain = "bsc"` or `chain = 56` to pin a default. Omit it to keep automatic network selection. Use `--config FILE` or `EVG_CONFIG` for another path and `--no-config` to skip the file.

| Setting | Highest to lowest priority |
| --- | --- |
| Network | `-c` → `EVG_CHAIN` → `chain` → single explicit node or token default |
| Endpoints | `-r` → `EVG_RPC_URLS` → `ETH_RPC_URL` → chain `rpc` → PublicNode |
| Policy | `-s` → `EVG_STRATEGY` → chain `strategy` → global `strategy` → `fallback` |

An explicit endpoint list replaces the default. Include a public endpoint yourself if you want it to receive fallback traffic. Public services may rate-limit requests. Keep provider keys out of shell history and version control.

### Local result cache

By default, `evg` caches complete, successful reads for **12 hours** from insertion. A configured `ttl_secs` under `[cache]` overrides this default. Cache hits do not extend the lifetime.

The cache lives under `$XDG_CACHE_HOME/evg/` (normally `~/.cache/evg/`). It evicts the least recently used entries to stay within 1,024 entries and 8 MiB. Set `max_entries` and `ttl_secs` to positive integers and `max_bytes` to at least 16,384 bytes. Results can include account addresses. The cache never stores RPC URLs in plain text.

```sh
evg -c 1 -b 26621031 weth balanceOf 0 --raw
evg -c 1 -b 26621031 weth zero --json   # Can reuse the first result offline
evg cache info --json
evg --no-cache weth balanceOf 0
evg cache clear                         # Remove all cached results
```

For latest-block reads, `evg` asks the nodes for the current height once per chain per run before checking the cache. With a known chain and explicit `-b`, a hit can be served offline. Reuse requires the same CLI version, chain, height, ordered endpoints, strategy, contract, normalized query and read mode. The first two commands share a read because `0` and `zero` resolve to the same address and both output formats use base units.

The cache cannot detect a reorganization that changes the block hash at the same height. Use `--no-cache` to skip cache reads and writes, or set `enabled = false` under `[cache]` to disable caching. Both `evg cache info` and `evg cache clear` accept `--json` and default to JSON in pipes.

## Embed the Rust library

```sh
cargo add --git https://github.com/ethever/evm-glance --tag v0.1.2 evm-glance
cargo add tokio --features macros,rt-multi-thread
```

```rust
use evm_glance::{Pool, Strategy, chain, resolve};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let eth = chain(1).unwrap();
    let pool = Pool::new(&[eth.rpc_url], Some(eth.id), Strategy::Fallback)?;
    let at = pool.snapshot(None).await?;
    let weth = resolve(at.chain_id, "weth")?;
    let view = at.run(|rpc, block| rpc.overview(weth, block)).await?;
    println!("{weth} @ {} {view:?}", at.block);
    Ok(())
}
```

Reuse `at` for related reads. `Reader::overview` includes the extra fields. Use `Reader::info` for basic metadata or `Reader::call` for a custom Alloy `SolCall`. `Reader::new(url)?` works with a single endpoint. A pool may run a closure concurrently or retry it, so keep the closure free of side effects.

## Build and test

The Cargo workspace contains [the library](crates/evm-glance) and [the CLI](crates/evm-glance-cli). Use Rust 1.91 or newer and a native C toolchain. The automated tests run against local fixtures. The [example](crates/evm-glance/examples/inspect.rs) reads live Ethereum data.

```sh
cargo install --locked --path crates/evm-glance-cli
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p evm-glance --example inspect
```
