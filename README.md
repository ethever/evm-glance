# evm-glance

English · [简体中文](README.zh-CN.md)

`evg` reads EVM token contracts by address or symbol. Give it a token for an overview, add an account for its balance, or ask for a specific field. No wallet, ABI file or API key required.

![WETH overview with totalSupply and balanceOf(self) both shown at e18](docs/terminal.png)

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.1.4 evm-glance-cli

evg weth -b 26621992
evg weth balanceOf 0 -b 26621993 -o value  # 1088.924170800877388827e18
```

WETH has 18 decimals, so the number before `e18` is the amount in WETH. At block `26621992`, the overview shows `2185290.854550696807822008e18` for `totalSupply` and `767.100783330521695752e18` for the contract's own `balanceOf(self)`. The second query checks the balance of the zero address (`0`) one block later.

Without `-b`, a matching [cached result](#local-result-cache) can be **up to 12 hours old** by default. Run `evg weth --refresh` to query the current block and update the cache. Use `evg -h` for a quick reference, `evg --help` for grouped options and examples, or `evg --list` to browse [six networks](docs/tokens.md) offline.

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
evg usdc -o json --extended | jq '{code_size, self_balance, implementation, incomplete}'
```

The terminal shows `protocol` in the header, with separate rows for `chain`, `block` and `address`. All fields use the same block. The terminal includes extended fields by default. Use `--basic` to skip them or `--extended` to include them in JSON.

- **[ERC-20](https://eips.ethereum.org/EIPS/eip-20)** defines `totalSupply`, `balanceOf` and `allowance`. Its metadata fields `name`, `symbol` and `decimals` are optional.
- **Account details** appear with `--account OWNER` as `account` and `balanceOf(account)`. Add `--spender SPENDER` for `spender` and `allowance(account,spender)`.
- **Extended fields** include runtime code size (`codeSize`). For ERC-20 candidates, `evg` also reads `balanceOf(self)` (`self_balance` in JSON), `version`, `paused` (`true` or `false`), `owner` and `cap`. It checks ERC-1967 and ZeppelinOS proxy slots for `proxy.layout`, `proxy.implementation` and `proxy.admin`.
- **Protocol detection** uses ERC-165 declarations for ERC-721 and ERC-1155 and infers ERC-20 from successful reads. This is a heuristic. Verify token identity by chain ID and contract address.

The terminal keeps missing fields visible as `—`. JSON uses `null`. Actual values of `0`, `false` and the zero address remain visible. `incomplete: true` flags an RPC failure during extra reads.

## Choose an output format

`--output` (`-o`) controls the layout. `--unit` controls how amounts appear in tables and plain values.

| Layout | Result |
| --- | --- |
| `auto` (default) | Tables on screen. In a pipe or file, overviews use JSON and single fields use plain values. Piped amounts stay raw unless you set `--unit` or `[display].unit`. |
| `table` | Force the terminal view, including labels, even in a pipe. |
| `json` | One object per line with query context. Amounts are always exact decimal strings in base units. JSON ignores `--unit`. |
| `value` | Print one field per line. Amounts use the same unit as tables, even in a pipe. |

Tables and `-o value` use the contract's **`decimals()` as the exponent** by default. For example, 12 WETH prints as `12e18` and 12 USDC as `12e6`. Multiplying the number before `e` by 10 raised to that exponent recovers the exact on-chain integer. If `decimals()` is unavailable, `evg` falls back to `e*`.

| `--unit` | Output for 12 WETH | Meaning |
| --- | --- | --- |
| `default` | `12e18` | Use the token's decimals as the exponent |
| `'e*'` | `1.2e19` | Scientific notation with one digit before the decimal point |
| `e18` | `12e18` | Fix the exponent for every token, from `e0` through `e255` |
| `e20` | `0.12e20` | Same integer with a different exponent |
| `token` | `12` | Token units without an exponent |
| `raw` | `12000000000000000000` | Integer in base units |

Before v0.1.4, `default` was an alias for `e*`. To keep the previous display, use `--unit 'e*'` or set `unit = "e*"` under `[display]`. Quote `'e*'` in the shell to prevent filename expansion. Zero prints as `0e18` for WETH by default and `0` with `'e*'`.

Amounts include balances, allowances, supply, caps and token counts. There are no thousands separators. Chain IDs, block heights, token IDs and `decimals` keep their plain form. In `token` mode, identified NFT counts stay in whole units. If a required `decimals()` value is missing, `token` returns an error for a single amount and shows `—` in an overview.

### Pipelines

```sh
evg usdc balanceOf 0xdead -b 26621993 -o value               # 57662.888391e6
evg usdc balanceOf 0xdead -b 26621993 -o value --unit raw    # 57662888391
evg usdc balanceOf 0xdead -b 26621993 -o value --unit token  # 57662.888391
evg usdc balanceOf 0xdead -b 26621993 --unit 'e*' | cat      # 5.7662888391e10
evg weth | jq -r .total_supply
printf 'weth\nwbnb\n' | evg - symbol
evg --list -c ethereum | cut -f4 | evg - symbol
evg usdc balanceOf - -o json < holders.txt | jq -r '[.owner, .value] | @tsv'
```

- Put `-` in one argument position to read it line by line. Blank lines are ignored. Failed rows go to stderr with line numbers, and valid results keep their input order. `--list -o value` emits tab-separated network, chain ID, symbol and address, also the default in a pipe.
- Set `--color` or `EVG_COLOR` to `auto`, `never` or `always`. The default `auto` respects `NO_COLOR` and `TERM=dumb`. JSON and plain values omit color codes.
- Exit codes are `0` for success, `1` for query or I/O failure and `2` for usage or configuration errors. A stream returns the highest code seen.

## Choose a network and nodes

By default `evg` uses [PublicNode](https://publicnode.com/endpoints) over HTTPS. A bare address defaults to Ethereum. `wbnb` selects BNB Smart Chain and `weth` selects Ethereum. Pin the chain with `--chain` or `-c`. To use your own nodes, repeat `--rpc` (`-r`) or separate URLs with commas.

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

With `--refresh`, a batch uses one fresh block height per network. Each result comes from one node. Cached rows can have different heights, so use `-b HEIGHT` to compare rows at one block. Historical cache misses require a node with the corresponding state. Racing optimizes latency and does not check agreement among providers.

### Local configuration

Save [config.example.toml](config.example.toml) as `~/.config/evg/config.toml` or `$XDG_CONFIG_HOME/evg/config.toml`. The following example assumes two local Ethereum nodes and a development chain.

```toml
strategy = "fallback"

# [display]
# unit = "default"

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

Uncomment both `[display]` lines to set a persistent unit. **Any explicit unit, including `"default"`, also formats single amounts in pipes.** Leave the lines commented for raw integers in automatic pipelines. `--unit` takes priority over the file. Use `--unit default` to restore the built-in format for one run.

Set a top-level `chain = "bsc"` or `chain = 56` to pin a network. Use `--config FILE` or `EVG_CONFIG` for another path and `--no-config` to skip the file.

| Setting | Highest to lowest priority |
| --- | --- |
| Network | `-c` → `EVG_CHAIN` → `chain` → single explicit node or token default |
| Endpoints | `-r` → `EVG_RPC_URLS` → `ETH_RPC_URL` → chain `rpc` → PublicNode |
| Policy | `-s` → `EVG_STRATEGY` → chain `strategy` → global `strategy` → `fallback` |

An explicit endpoint list replaces the default. Include a public endpoint yourself if you want it to receive fallback traffic. Public services may rate-limit requests. Keep provider keys out of shell history and version control.

### Local result cache

Starting in v0.1.3, the default **12 hours** applies to the query itself when you omit `-b`. Earlier versions checked the current height before reusing a result at that height. A matching hit now makes **no RPC calls**, even to check the block number or chain ID. An explicit `-b HEIGHT` has a separate cache entry and also works offline on a hit.

On a hit, tables show the stored block and a `cache` row such as `hit · 12s old`. JSON adds `"cache":{"hit":true,"age_secs":12}` only on hits. Plain values still contain only the requested field.

```sh
evg weth balanceOf 0 -o json --refresh  # Save a fresh result
evg weth zero -o json                   # Reuse the balance without a node call
evg weth balanceOf 0 --no-cache         # Skip both reads and writes
evg weth balanceOf 0 -b 26621993        # Separate entry for this height
evg cache info -o json
evg cache clear                         # Remove all cached results
```

With one custom node and no pinned chain, a hit reports the chain ID and block from the earlier read. If the endpoint switches networks or the chain reorganizes, use `--refresh` to check again. A failed refresh returns an error and leaves the previous entry intact.

Cache entries distinguish the CLI version, ordered endpoints, strategy, chain selection, block request (`latest` or a height), token, normalized query and read options. The first two commands share a read because `0` and `zero` resolve to the same address and both use JSON.

For single-field `balanceOf OWNER`, `allowance` and `totalSupply` queries, `default` and `token` read `decimals()` at the same block as the amount and share a cache entry. JSON, raw integers, `e*` and fixed exponents skip this metadata and share a separate entry.

Only complete, successful reads are stored. The lifetime starts at insertion and hits do not extend it. In `[cache]`, set `ttl_secs` to a positive number of seconds or `enabled = false` to disable caching. The least recently used results are evicted at 1,024 entries or 8 MiB by default. Set `max_entries` above zero and `max_bytes` to at least 16,384. Files under `$XDG_CACHE_HOME/evg/` (normally `~/.cache/evg/`) may contain account addresses. RPC URLs are never stored in plain text.

## Embed the Rust library

```sh
cargo add --git https://github.com/ethever/evm-glance --tag v0.1.4 evm-glance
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
