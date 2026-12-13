# evm-glance

[English](README.md) · 简体中文

用命令行工具（CLI）`evg` 或 Rust 库 `evm-glance` 只读查询以太坊虚拟机（EVM）兼容链上的代币。输入合约地址或内置简称可查看概览，追加账户地址可查余额。无需钱包、合约 ABI 文件或 API 密钥。

![以太坊区块 26621583 的 WETH 概览](docs/terminal.png)

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.1.2 evm-glance-cli

evg weth -b 26621583
evg weth balanceOf 0 -b 26621031
```

第一条查询逐行显示 `name`、`symbol`、`decimals`、`totalSupply` 和 `balanceOf(self)`。这里的 `self` 指 WETH 合约自身的地址。第二条查询把 `0` 补全为零地址，输出该地址的精确余额。

```text
weth.balanceOf 0x0000000000000000000000000000000000000000 = 1,088.924170800877388827
```

省略 `-b` 时读取最新区块。`evg wbnb` 自动选择 BNB Smart Chain，`evg -c base usdc` 指定 Base 网络。也可以直接运行 `evg 0xC02aaA39b223FE8D0A0e5C4F27eAD9083C756Cc2`。用 `evg --list` 离线查看[六条链上的内置简称](docs/tokens.md)。

## 查询单个字段

| `evg TOKEN` 后的参数 | 查询结果 |
| --- | --- |
| `name`、`symbol`、`decimals`、`totalSupply` | 名称、符号、小数位数、总供应量 |
| `address` | 解析后的合约地址 |
| `balanceOf OWNER` 或直接写 `OWNER` | ERC-20 余额或 ERC-721 持有数量 |
| `allowance OWNER SPENDER` | ERC-20 持有人授予指定地址的剩余额度 |
| `ownerOf ID`、`tokenURI ID` | ERC-721 持有人或元数据地址 |
| `balanceOf OWNER ID`、`uri ID` | ERC-1155 指定编号的余额或原始 URI 模板 |

`balanceOf` 可简写为 `balance` 或 `bal`，`totalSupply` 可简写为 `supply`。代币编号 `ID` 支持十进制或带 `0x` 前缀的十六进制，最大为 256 位无符号整数。URI 查询只返回合约提供的字符串，不访问对应资源。

### 账户地址简写

`OWNER`、`SPENDER`、`--account` 和 `--spender` 使用相同的解析规则。短地址左侧补零，直至满 20 字节。

| 输入 | 解析规则 |
| --- | --- |
| 40 个十六进制字符，可省略 `0x` | 优先按完整地址解析，即使 40 个字符全是数字 |
| `0x1`、`0X0a`、`0xdead` | `0x` 或 `0X` 后接 1 到 40 个十六进制字符 |
| `1`、`10` | 十进制无符号整数，数值须小于 2¹⁶⁰。`10` 等价于 `0xa` |
| `0`、`zero`、`az` | 零地址 |

例如，`evg weth 0` 等价于 `evg weth balanceOf 0`。代币参数 `TOKEN` 仍须填写完整合约地址或内置简称。

## 查看概览

```sh
evg usdc --basic
evg usdc --account 0xdead --spender 1
evg usdc --json --extended | jq '{code_size, self_balance, implementation, incomplete}'
```

终端概览的表头显示 `protocol`，下方分行列出 `chain`、`block` 和 `address`。所有字段使用同一区块高度。终端默认显示扩展字段，`--basic` 只查基础信息，`--extended` 可在 JSON 中加入扩展字段。

- **标准字段**包括 [ERC-20](https://eips.ethereum.org/EIPS/eip-20) 的 `totalSupply`、`balanceOf` 和 `allowance`。`name`、`symbol`、`decimals` 是可选元数据。
- **账户查询**使用 `--account OWNER` 追加 `account` 和 `balanceOf(account)`。再加 `--spender SPENDER` 可查看 `spender` 和 `allowance(account,spender)`。
- **扩展字段**包括运行时代码的字节数（`codeSize`）。对识别为 ERC-20 的合约，`evg` 还会查询 `balanceOf(self)`（JSON 中为 `self_balance`）、`version`、`paused`（`true` 或 `false`）、`owner` 和 `cap`。ERC-1967 或 ZeppelinOS 代理信息显示为 `proxy.layout`、`proxy.implementation` 和 `proxy.admin`。
- **协议识别**优先参考 ERC-165 对 ERC-721 和 ERC-1155 的声明，再根据读取结果推断 ERC-20，无法据此证明合约完全符合标准。区分同名代币时，请核对链 ID 和合约地址。

缺失值在终端保留原行并显示为 `—`，在 JSON 中为 `null`。真实的 `0`、`false` 和零地址照常显示。`incomplete: true` 表示部分扩展查询遇到节点错误。

## 金额与管道

终端默认以彩色显示概览和单个字段。`--pretty` 强制使用表格。`--color` 和环境变量 `EVG_COLOR` 接受 `auto`、`never`、`always`。默认的 `auto` 在设置 `NO_COLOR=1` 或 `TERM=dumb` 时关闭颜色。

重定向到文件或管道时，概览默认每行一个 JSON 对象，单个字段默认每行一个原值。JSON、`--raw` 和 `--units` 输出均不带颜色控制码或千位分隔符。

```sh
evg usdc balanceOf 0xdead -b 26621010 --raw     # 57662888391
evg usdc balanceOf 0xdead -b 26621010 --units   # 57662.888391
evg weth | jq -r .total_supply
printf 'weth\nwbnb\n' | evg - symbol
evg --list -c ethereum | cut -f4 | evg - symbol
evg usdc balanceOf - --json < holders.txt | jq -r '[.owner, .value] | @tsv'
```

- `--raw` 输出原值，金额按最小单位计。`--units` 根据 `decimals()` 精确换算，取不到小数位数时报错。`--json` 附上链、区块和查询参数，金额用最小单位的十进制字符串表示。
- 用一个 `-` 标出从标准输入（stdin）逐行读取的参数。空行跳过，错误和行号写入标准错误（stderr），其余行按输入顺序继续处理。
- 退出码 `0` 表示成功，`1` 表示查询或读写失败，`2` 表示用法或配置错误。批量查询返回出现过的最大退出码。

## 配置多个节点

默认使用 [PublicNode](https://publicnode.com/endpoints) 的远程过程调用（RPC）节点。可重复传入 `-r`（`--rpc-url`），也可以用逗号分隔多个地址。以下示例假设本机有两个以太坊主网节点。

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

[cache]
enabled = true
max_entries = 1024
max_bytes = 8388608
ttl_secs = 43200

[chains.ethereum]
rpc = ["http://127.0.0.1:8545", "http://127.0.0.1:8546"]
strategy = "round-robin"

[chains.31337]
rpc = "http://127.0.0.1:9545"
```

命令行参数优先于环境变量，其次是配置文件和内置默认值。支持 `EVG_CHAIN`、`EVG_RPC_URLS`、`EVG_STRATEGY` 和 `EVG_CONFIG`，单个节点也可用 `ETH_RPC_URL`。配置多个地址时，`EVG_RPC_URLS` 用逗号分隔，优先于 `ETH_RPC_URL`。显式配置的节点列表会完全替代该链的公共默认节点。显式指定一个节点且未指定链时，`evg` 读取该节点的链 ID。配置多个节点时建议明确指定链，链 ID 不符的节点不会收到合约调用。

同一批输入在每条链上固定一个区块高度（block height）。一次查询所需的余额、小数位数等由同一个节点返回。历史查询未命中缓存时，节点需要保留相应区块的状态。

## 本地结果缓存

默认启用缓存（cache），只保存成功且完整的查询结果。有效期（Time to Live，TTL）从写入起算，默认为 **12 小时**，命中缓存不会延长有效期。若配置文件的 `[cache]` 中已设置 `ttl_secs`，以配置值为准。

缓存目录为 `$XDG_CACHE_HOME/evg/`，默认为 `~/.cache/evg/`。条目数或容量达到上限（1,024 条或 8 MiB）时，优先淘汰最久未使用的条目。`max_entries`、`ttl_secs` 必须为正整数，`max_bytes` 最小为 16,384 字节。结果可能包含账户地址，缓存不会明文保存 RPC 网址。

```sh
evg -c 1 -b 26621031 weth balanceOf 0 --raw
evg -c 1 -b 26621031 weth zero --json   # 命中时可离线复用上一条结果
evg cache info --json
evg --no-cache weth balanceOf 0
evg cache clear                         # 清空本地查询缓存
```

查询最新区块时，`evg` 先向节点确认当前高度，再查缓存，每次运行对每条链只确认一次。已知链且用 `-b` 指定高度时，命中缓存即可离线返回。CLI 版本、链、高度、节点列表及顺序、策略、合约、规范化后的查询和读取模式都相同，才能复用结果。上例中的 `0` 和 `zero` 指向同一个地址，`--raw` 和 `--json` 也都读取最小单位的余额。

链重组可能改变同一高度的区块哈希（block hash），缓存无法检测这种变化。用 `--no-cache` 跳过本次缓存读写，或在 `[cache]` 下设置 `enabled = false` 关闭缓存。`evg cache info` 和 `evg cache clear` 均支持 `--json`，接入管道时默认输出 JSON。

## 在 Rust 中使用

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
    // 在整个批次中复用同一高度。指定历史高度可用 snapshot(Some(26621010))。
    let at = pool.snapshot(None).await?;
    let weth = resolve(at.chain_id, "weth")?;
    let view = at.run(|rpc, block| rpc.overview(weth, block)).await?;
    println!("{weth} @ {} {view:?}", at.block);
    Ok(())
}
```

`Reader::overview` 读取扩展概览，`Reader::info` 只读取基础信息。单节点可直接使用 `Reader::new(url)?`，多节点 `Pool` 需要明确指定链 ID。`run` 中的闭包可能重试或并发执行，请避免副作用。

## 从源码构建

需要 Rust 1.91 或更高版本和 C 编译工具链。自动化测试使用本地模拟数据，[示例](crates/evm-glance/examples/inspect.rs)会访问以太坊主网。

```sh
cargo install --locked --path crates/evm-glance-cli
cargo test --workspace --locked
cargo run --locked -p evm-glance --example inspect
```
