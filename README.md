# evm-glance

English · [简体中文](README.zh-CN.md)

`evg` reads token contracts by address or symbol. Ask for a token to get an overview, add an account to get its balance, or name the field you want. No ABI file, wallet, or API key required.

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.1.0 evm-glance-cli

evg weth
evg wbnb
evg -c base usdc
evg 0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2
```

A terminal shows a summary. This example was captured with `evg weth -b 26620914 --pretty`. Omit `-b` to use the current head.

```text
Wrapped Ether (WETH)  ·  ERC-20
  Network       ethereum (1)  ·  block 26620914
  Contract      0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2
  Decimals      18
  Total supply  2185524.163781663055180391
```

## Look up one value

```sh
owner=0x000000000000000000000000000000000000dead

evg usdc "$owner"                  # shorthand for balanceOf
evg usdc "$owner" -b 26620914 --raw    # 57662888391
evg usdc "$owner" -b 26620914 --units  # 57662.888391
evg wbnb symbol                    # WBNB
evg -c base weth address           # 0x4200000000000000000000000000000000000006
```

| After `evg TOKEN` | Result |
| --- | --- |
| `name`, `symbol`, `decimals`, `supply` or `totalSupply` | One metadata field or the total supply |
| `address` | Resolved contract address |
| `OWNER`, `balance OWNER` or `balanceOf OWNER` | ERC-20 balance or ERC-721 token count |
| `allowance OWNER SPENDER` | Remaining ERC-20 allowance |
| `ownerOf ID` or `tokenURI ID` | ERC-721 owner or metadata URI |
| `balance OWNER ID` or `uri ID` | ERC-1155 balance or verbatim URI template |

IDs accept decimal and `0x` hexadecimal integers up to 256 bits. URI queries return the contract's string without fetching the resource.

Run `evg --list` to browse 33 contracts on Ethereum, BNB Smart Chain, Base, Arbitrum One, OP Mainnet and Polygon PoS. Add `-c bsc` to filter the list. Shortcuts ignore case. The [network table](docs/tokens.md) explains how native and bridged assets differ.

## Make it part of a pipeline

When stdout is redirected, overviews become newline-delimited JSON and single fields become plain values. Large integers are decimal strings in JSON. Raw amounts are always in base units. Use `--units` for exact decimal scaling without floating point.

```sh
evg weth | jq -r .total_supply
printf 'weth\nwbnb\n' | evg - symbol
evg --list -c ethereum | cut -f4 | evg - symbol
evg usdc balance - --json < holders.txt | jq -r '[.owner, .value] | @tsv'
```

- Put `-` in one argument position to read it from stdin. Blank lines are ignored. Valid rows retain input order. Failed rows go to stderr with line numbers and processing continues. Use `--json` to associate each balance with its owner.
- `--pretty` forces the terminal layout. `--raw` requests a single plain value. `--json` adds chain, height, address and query context to a scalar. Control characters in plain output are escaped. Set `NO_COLOR=1` to disable terminal colors.
- `--list` is offline. Its piped output is tab-separated network, chain ID, shortcut and address. `--list --json` emits one object per shortcut.
- Exit codes are `0` for success, `1` for query or I/O failure and `2` for usage or configuration errors. A stream returns the highest error code seen. Early pipe closure by `head` exits quietly.

## Choose a network and nodes

By default `evg` uses [PublicNode](https://publicnode.com/endpoints) over HTTPS. A bare address defaults to Ethereum. `wbnb` selects BNB Smart Chain and `weth` selects Ethereum. Pin the chain with `--chain` or `-c`. A shortcut is resolved only within the selected chain.

```sh
evg -c 1 -r http://127.0.0.1:8545 weth
evg -c 1 -r "$RPC_A" -r "$RPC_B" --strategy race weth
EVG_RPC_URLS="$RPC_A,$RPC_B" evg -c 1 -s round-robin usdc balance - < holders.txt
```

| Strategy | Behavior |
| --- | --- |
| `fallback` (default) | Try each node in order until one completes the query. |
| `race` | Run the full query on competing nodes. Take the first success, skip fast failures and drop pending requests. Each node may still process requests already sent. |
| `round-robin` | Rotate the starting node per input row and retry on the next node after a failure. |

Each node must report the expected chain ID before it receives a contract call. A single explicit `-r` or environment endpoint can supply the chain ID if you did not set one. For multiple URLs, set `-c` to override the normal token defaults. A fast node cannot choose the network for the rest of a pool.

The CLI reads the head once per chain per invocation. It pins the **height** for the entire input stream and reads all fields of each result from one node. A chain reorganization can change the block hash at that height. Racing optimizes latency and does not check agreement among providers. A historical `--block` requires a node with the corresponding state.

### Local configuration

Save [config.example.toml](config.example.toml) as `~/.config/evg/config.toml` or `$XDG_CONFIG_HOME/evg/config.toml`. The following example assumes two local Ethereum nodes and a development chain.

```toml
strategy = "fallback"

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

## Embed the Rust library

```sh
cargo add --git https://github.com/ethever/evm-glance --tag v0.1.0 evm-glance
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
    let info = at.run(|rpc, block| rpc.info(weth, block)).await?;
    println!("{} @ {}: {info:?}", weth, at.block);
    Ok(())
}
```

Reuse `at` for related reads. A `run` closure may execute more than once, so keep it free of side effects. For a single endpoint, `Reader::new(url)?` exposes the same typed methods directly. `Reader::call` accepts a custom Alloy `SolCall` for other protocols. The library uses Alloy and Tokio directly and does not spawn `cast`.

Protocol labels are best-effort. The reader checks ERC-165 declarations for ERC-721 and ERC-1155 and infers ERC-20 from successful getters. Missing optional metadata appears as `null` in JSON or `—` in a terminal. `--units` fails when precision is unavailable. A symbol or a protocol label cannot establish the identity of a contract.

## Build and test

The Cargo workspace contains [the library](crates/evm-glance) and [the CLI](crates/evm-glance-cli). Use Rust 1.91 or newer and a native C toolchain. The automated tests run against local fixtures. The [example](crates/evm-glance/examples/inspect.rs) reads live Ethereum data.

```sh
cargo install --locked --path crates/evm-glance-cli
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run --locked -p evm-glance --example inspect
```
