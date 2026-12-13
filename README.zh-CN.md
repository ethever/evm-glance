# evm-glance

[English](README.md) · 简体中文

用命令行工具（CLI）`evg` 或 Rust 库 `evm-glance` 查询以太坊虚拟机（EVM）兼容链上的代币合约。传入合约地址或内置简称，即可查余额、授权额度、总供应量或非同质化代币（NFT）的持有人。所有查询均为只读，无需钱包或私钥。

## 安装与首次查询

需要 Rust 1.91 或更高版本和 Cargo。默认通过 [PublicNode](https://publicnode.com/endpoints) 提供的公共远程过程调用（RPC）节点查询，无需申请 API 密钥。

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.1.0 evm-glance-cli
evg weth --pretty -b 26620914
```

```text
Wrapped Ether (WETH)  ·  ERC-20
  Network       ethereum (1)  ·  block 26620914
  Contract      0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2
  Decimals      18
  Total supply  2185524.163781663055180391
```

省略 `-b` 时读取最新高度。查询历史区块需要节点保留相应高度的状态。

```sh
evg wbnb                         # 自动选择 BNB Smart Chain
evg -c base usdc address         # 查看 Base 上的 USDC 合约地址
evg -c 1 0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2 symbol
evg --list                       # 离线列出全部内置简称
```

简称忽略大小写。`-c`（`--chain`）接受网络名或链 ID（chain ID），指定后只在该链查找。不同合约可能返回相同的 `symbol()`，请用链 ID 和合约地址区分。详见[网络与代币对照表](docs/tokens.md)。

## 查询单个字段

在 `evg TOKEN` 后追加下表中的参数。`OWNER` 和 `SPENDER` 是地址，`ID` 支持十进制或带 `0x` 前缀的十六进制。

| 参数 | 读取内容 |
| --- | --- |
| `name`、`symbol`、`decimals`、`supply` | 名称、符号、小数位数、总供应量 |
| `balance OWNER` 或直接写 `OWNER` | ERC-20 余额或 ERC-721 持有数量 |
| `allowance OWNER SPENDER` | ERC-20 持有人授予指定地址的剩余额度 |
| `ownerOf ID`、`tokenURI ID` | ERC-721 持有人或元数据地址 |
| `balance OWNER ID`、`uri ID` | ERC-1155 指定编号的余额或原始 URI 模板 |

`balanceOf` 和 `totalSupply` 也可直接使用。概览优先根据 ERC-165 接口声明识别 ERC-721 和 ERC-1155，再根据 `totalSupply()`、`decimals()` 等方法的返回值推断 ERC-20。识别结果属于启发式判断（heuristic），无法证明合约完全符合标准。证据不足或声明冲突时显示 `unknown`。

## 金额与管道

`--raw` 输出单个字段的原值，金额以最小单位计。`--units` 根据合约的 `decimals()` 精确移动小数点，全程使用整数和字符串。无法取得小数位数时，`--units` 会报错。

```sh
owner=0x000000000000000000000000000000000000dead
evg usdc "$owner" -b 26620914 --raw     # 57662888391
evg usdc "$owner" -b 26620914 --units   # 57662.888391
```

输出到管道或文件时，概览默认每行一个 JSON 对象，单个字段默认每行一个原值。用 `--pretty` 强制显示终端排版，或用 `--json` 给单个字段附上链、区块和查询参数。JSON 中的金额是最小单位的十进制字符串，缺失的可选元数据为 `null`。

```sh
evg weth | jq -r .total_supply
printf 'weth\nwbnb\n' | evg - symbol
evg usdc balance - --units < holders.txt
evg usdc balance - --json < holders.txt | jq -r '[.owner, .value] | @tsv'
```

用一个 `-` 标出从标准输入（stdin）逐行读取的参数。空行会跳过，失败行的行号和原因写入标准错误（stderr），其余行继续处理。退出码 `0` 表示成功，`1` 表示查询或运行失败，`2` 表示用法或配置错误。

## 配置多个节点

可重复传入 `-r`（`--rpc-url`），也可以用逗号分隔多个地址。以下示例假设本机有两个以太坊主网节点。

```sh
evg -c 1 -r http://127.0.0.1:8545 -r http://127.0.0.1:8546 --strategy race weth
```

| `--strategy` | 选取节点的方式 |
| --- | --- |
| `fallback`（默认） | 按配置顺序尝试，完整查询失败时换下一个节点重试 |
| `race` | 并发查询，采用首个成功结果并取消其余请求。请求量更大 |
| `round-robin` | 逐行轮换首选节点，遇到失败时按顺序继续尝试 |

将 [TOML 配置示例](config.example.toml)保存到 `$XDG_CONFIG_HOME/evg/config.toml`，默认路径为 `~/.config/evg/config.toml`。可用 `--config FILE` 指定文件，或用 `--no-config` 跳过文件。

```toml
strategy = "fallback"

[chains.ethereum]
rpc = ["http://127.0.0.1:8545", "http://127.0.0.1:8546"]
strategy = "round-robin"

[chains.31337]
rpc = "http://127.0.0.1:9545"
```

命令行参数优先于环境变量，其次是配置文件和内置默认值。支持 `EVG_CHAIN`、`EVG_RPC_URLS`、`EVG_STRATEGY` 和 `EVG_CONFIG`，单个节点也可用 `ETH_RPC_URL`。配置多个地址时，`EVG_RPC_URLS` 用逗号分隔，优先于 `ETH_RPC_URL`。显式配置的节点列表会完全替代该链的公共默认节点。显式指定一个节点且未指定链时，`evg` 读取该节点的链 ID。配置多个节点时建议明确指定链，链 ID 不符的节点不会收到合约调用。

同一批输入在每条链上只确定一次区块高度（block height）。一次查询所需的余额、小数位数等由同一个节点返回。固定高度无法保证不同节点看到相同的区块哈希（block hash），链重组时同一高度的结果可能不同。

## 在 Rust 中使用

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
    // 在整个批次中复用同一高度。指定历史高度可用 snapshot(Some(26620914))。
    let at = pool.snapshot(None).await?;
    let weth = resolve(at.chain_id, "weth")?;
    let info = at.run(|rpc, block| rpc.info(weth, block)).await?;
    println!("{weth} @ {} {info:?}", at.block);
    Ok(())
}
```

单节点可直接使用 `Reader`。多节点 `Pool` 需要明确指定链 ID。`run` 中的闭包可能重试或并发执行，请把相关读取放在同一个闭包内，并避免副作用。在仓库根目录运行 `cargo run -p evm-glance --example inspect` 即可试用[完整示例](crates/evm-glance/examples/inspect.rs)。
