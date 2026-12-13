# evm-glance

[English](README.md) · 简体中文

用命令行工具（CLI）`evg` 或 Rust 库 `evm-glance` 只读查询以太坊虚拟机（EVM）兼容链上的代币。输入合约地址或内置简称可查看概览，追加账户地址可查余额。无需钱包、合约 ABI 文件或 API 密钥。

![WETH 概览中的总供应量和合约自身余额使用科学计数法](docs/terminal.png)

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.1.3 evm-glance-cli

evg weth -b 26621583
evg weth balanceOf 0 -b 26621031 -o value  # 1.088924170800877388827e21
```

第一条查询的概览中，`balanceOf(self)` 表示 WETH 合约自身的余额。第二条把 `0` 补全为零地址，按链上最小单位（base unit）显示该地址的精确余额，**1 WETH 对应 `1e18`**。

省略 `-b` 时，默认可能复用近 **12 小时**内的[缓存结果](#本地结果缓存)。运行 `evg weth --refresh` 可读取当前区块并更新缓存。用 `evg -h` 查看常用参数，`evg --help` 查看分组说明和示例，`evg --list` 离线查看[六条链上的内置简称](docs/tokens.md)。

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
evg usdc -o json --extended | jq '{code_size, self_balance, implementation, incomplete}'
```

终端概览的表头显示 `protocol`，下方分行列出 `chain`、`block` 和 `address`。所有字段使用同一区块高度。终端默认显示扩展字段，`--basic` 只查基础信息，`--extended` 可在 JSON 中加入扩展字段。

- **标准字段**包括 [ERC-20](https://eips.ethereum.org/EIPS/eip-20) 的 `totalSupply`、`balanceOf` 和 `allowance`。`name`、`symbol`、`decimals` 是可选元数据。
- **账户查询**使用 `--account OWNER` 追加 `account` 和 `balanceOf(account)`。再加 `--spender SPENDER` 可查看 `spender` 和 `allowance(account,spender)`。
- **扩展字段**包括运行时代码的字节数（`codeSize`）。对识别为 ERC-20 的合约，`evg` 还会查询 `balanceOf(self)`（JSON 中为 `self_balance`）、`version`、`paused`（`true` 或 `false`）、`owner` 和 `cap`。ERC-1967 或 ZeppelinOS 代理信息显示为 `proxy.layout`、`proxy.implementation` 和 `proxy.admin`。
- **协议识别**优先参考 ERC-165 对 ERC-721 和 ERC-1155 的声明，再根据读取结果推断 ERC-20，无法据此证明合约完全符合标准。区分同名代币时，请核对链 ID 和合约地址。

缺失值在终端保留原行并显示为 `—`，在 JSON 中为 `null`。真实的 `0`、`false` 和零地址照常显示。`incomplete: true` 表示部分扩展查询遇到节点错误。

## 输出格式与金额单位

`--output`（`-o`）选择输出形式，`--unit` 控制表格和单个值中的金额显示。

| `--output` | 结果 |
| --- | --- |
| `auto`（默认） | 终端使用表格。管道（pipe）或文件中，概览输出 JSON，单个字段只输出值。未设置 `--unit` 或 `[display].unit` 时，管道中的单个金额保留原始整数。 |
| `table` | 强制使用带字段名的终端视图，管道中也生效。 |
| `json` | 每行一个对象，包含查询上下文。金额始终以最小单位的十进制字符串输出，忽略 `--unit`。 |
| `value` | 每行只输出一个字段的值。金额使用选定单位，默认使用 `e*`，管道中也一样。 |

终端默认用科学计数法（scientific notation）`e*` 显示**链上原始整数**。非零金额写作 `m` × 10ⁿ，尾数（mantissa）满足 `1 ≤ m < 10`，小数点前只有一位，所有有效数字均保留。零显示为 `0`。命令行中建议写成 `'e*'`，防止星号被展开为文件名。也可写 `default`。

| `--unit` | 原始整数 `1233293000000000000` 的显示结果 | 含义 |
| --- | --- | --- |
| `'e*'` | `1.233293e18` | 自动计算指数 |
| `e18` | `1.233293e18` | 固定指数，支持 `e0` 到 `e255` |
| `e20` | `0.01233293e20` | 改变指数，金额保持不变 |
| `token` | `1.233293` | 按合约的 `decimals()` 换算，此处为 18 位 |
| `raw` | `1233293000000000000` | 最小单位的原始整数 |

以上格式用于余额、授权额度、供应量、供应上限和持有数量，均不加千位分隔符。链 ID、区块高度、代币编号和 `decimals` 保持普通数字格式。使用 `token` 时，若合约未提供所需的小数位数，查询单个金额会报错，概览中该项显示为 `—`。已识别的非同质化代币（NFT）数量按整数显示。

### 管道与批量查询

```sh
evg usdc balanceOf 0xdead -b 26621010 -o value --unit raw    # 57662888391
evg usdc balanceOf 0xdead -b 26621010 -o value --unit token  # 57662.888391
evg usdc balanceOf 0xdead -b 26621010 --unit 'e*' | cat      # 5.7662888391e10
evg weth | jq -r .total_supply
printf 'weth\nwbnb\n' | evg - symbol
evg --list -c ethereum | cut -f4 | evg - symbol
evg usdc balanceOf - -o json < holders.txt | jq -r '[.owner, .value] | @tsv'
```

- 用一个 `-` 标出从标准输入（stdin）逐行读取的参数。空行跳过，错误和行号写入标准错误（stderr），其余行按输入顺序继续处理。`--list -o value` 用制表符分隔网络、链 ID、简称和地址，管道默认使用此格式。
- `--color` 和环境变量 `EVG_COLOR` 接受 `auto`、`never`、`always`。默认的 `auto` 在设置 `NO_COLOR=1` 或 `TERM=dumb` 时关闭颜色。JSON 和单个值不带颜色控制码。
- 退出码 `0` 表示成功，`1` 表示查询或读写失败，`2` 表示用法或配置错误。批量查询返回出现过的最大退出码。

## 配置多个节点

默认使用 [PublicNode](https://publicnode.com/endpoints) 的远程过程调用（RPC）节点。可重复传入 `--rpc`（`-r`），也可以用逗号分隔多个地址。以下示例假设本机有两个以太坊主网节点。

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

# [display]
# unit = "e*"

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

取消 `[display]` 和 `unit` 两行的注释即可设置常用单位。**这也会改变管道中单个金额的格式**，即使填的是 `unit = "e*"`。要让自动模式在管道中保留原始整数，请保留注释。命令行 `--unit` 优先于配置文件。

命令行参数优先于环境变量，其次是配置文件和内置默认值。支持 `EVG_CHAIN`、`EVG_RPC_URLS`、`EVG_STRATEGY` 和 `EVG_CONFIG`，单个节点也可用 `ETH_RPC_URL`。配置多个地址时，`EVG_RPC_URLS` 用逗号分隔，优先于 `ETH_RPC_URL`。显式配置的节点列表会完全替代该链的公共默认节点。显式指定一个节点且未指定链时，`evg` 读取该节点的链 ID。配置多个节点时建议明确指定链，链 ID 不符的节点不会收到合约调用。

使用 `--refresh` 时，同一批输入在每条链上共用一个新读取的区块高度（block height），每条结果的所有字段由同一个节点返回。命中缓存的行可能来自不同高度。需要逐行比较时，用 `-b HEIGHT` 指定同一区块。历史查询未命中缓存时，节点需要保留相应区块的状态。

## 本地结果缓存

从 v0.1.3 起，省略 `-b` 时，默认 **12 小时**的缓存（cache）有效期直接适用于同一查询。旧版会先询问节点当前高度，再查该高度的缓存。新版命中时**不发起任何 RPC 请求**，包括获取区块高度和链 ID。指定 `-b HEIGHT` 的查询单独缓存，命中后同样可以离线读取。

命中时，表格显示原查询的区块高度，`cache` 行显示缓存已保存的时长，例如 `hit · 12s old`。JSON 仅在命中时添加 `"cache":{"hit":true,"age_secs":12}`。纯值输出仍只有所查字段。

```sh
evg weth balanceOf 0 --refresh       # 跳过缓存读取，查询节点并更新缓存
evg weth zero -o json                # 复用同一余额，无需联系节点
evg weth balanceOf 0 --no-cache      # 本次跳过缓存读写
evg weth balanceOf 0 -b 26621031     # 该高度单独缓存
evg cache info -o json
evg cache clear                      # 清空本地查询缓存
```

使用单个自定义节点且未指定链时，命中缓存所显示的链 ID 和区块高度来自上次实际查询。如果节点切换了网络或发生链重组，可用 `--refresh` 重新确认。刷新失败会返回错误，并保留原缓存条目。

缓存按 CLI 版本、节点列表及顺序、策略、链选择、区块请求（`latest` 或指定高度）、代币、规范化后的查询和读取选项区分。上例中 `0` 和 `zero` 指向同一地址，默认设置下前两条命令可复用结果。

只缓存成功且完整的查询结果。有效期（Time to Live，TTL）从写入起算，命中不会续期。可在 `[cache]` 下设置 `ttl_secs`（正整数，单位为秒），或以 `enabled = false` 关闭缓存。条目数或容量达到上限（默认 1,024 条或 8 MiB）时，优先淘汰最久未使用的条目。`max_entries` 必须为正整数，`max_bytes` 最小为 16,384 字节。缓存目录为 `$XDG_CACHE_HOME/evg/`，默认为 `~/.cache/evg/`。文件可能包含账户地址，缓存不会明文保存 RPC 网址。

## 在 Rust 中使用

```sh
cargo add --git https://github.com/ethever/evm-glance --tag v0.1.3 evm-glance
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
