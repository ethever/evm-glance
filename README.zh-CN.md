# evm-glance

[English](README.md) · 简体中文

用命令行工具（CLI）`evg` 或 Rust 库 `evm-glance` 只读查询以太坊虚拟机（EVM）兼容链上的代币、Uniswap V2 交易对（pair）和 V3 流动性池（pool）。可查看概览，也可单独调用读取函数（getter）。无需钱包、合约 ABI 文件或 API 密钥。

![WETH 概览中的总供应量和合约自身余额均以 e18 显示](docs/terminal.png)

```sh
cargo install --locked --git https://github.com/ethever/evm-glance --tag v0.2.1 evm-glance-cli

evg weth -b 26621992
evg weth balanceOf 0 -b 26621993 -o value  # 1088.924170800877388827e18
evg templates uniswap-v3                   # 离线查看支持的查询
evg uniswap-v3 0x8ad599c3A0ff1De082011EFDDc58f1908eb6e6D8 slot0
```

WETH 有 18 位小数，`e18` 前面的数字就是 WETH 的数量。在区块 `26621992`，总供应量 `totalSupply` 为 `2185290.854550696807822008e18`，合约自身余额 `balanceOf(self)` 为 `767.100783330521695752e18`。第二条命令查询零地址（`0`）在下一个区块的余额。

省略 `-b` 时，默认可能复用近 **12 小时**内的[缓存结果](#本地结果缓存)。运行 `evg weth --refresh` 可读取当前区块并更新缓存。用 `evg -h` 查看常用参数，`evg --help` 查看分组说明和示例，`evg --list` 离线查看[六条链上的内置简称](docs/tokens.md)。

## 内置查询模板

用 `evg templates` 离线查看模板和读取函数。`uniswap-v2` 可简写为 `v2`，加上 `-j` 可输出 JSON，例如 `evg templates v2 name -j`。

```sh
evg templates                  # 列出五个可显式指定的模板
evg templates uniswap-v2       # 列出 V2 的读取函数及参数
evg templates uniswap-v2 name  # 查看函数签名（function signature）、用法和可直接运行的示例
evg templates name             # 查找所有支持 name 的模板
```

最后一条命令会列出四个模板。合约提供 `name` 时，`erc20` 查询代币名称，`erc721` 和 `erc1155` 查询集合名称。在 `uniswap-v2` 中，`name() returns (string)` 返回交易对发行的流动性提供者（liquidity provider，LP）代币名称。

链上查询用 `evg uniswap-v2 PAIR_ADDRESS name`。下例传入以太坊主网 USDC/WETH 交易对的合约地址，用 `-o value` 只输出 LP 代币名称。

```sh
evg uniswap-v2 0xB4e16d0168e52d35CaCD2c6185b44281Ec28C9Dc name -o value  # Uniswap V2
```

`evg [TEMPLATE] TARGET [GETTER [ARGS...]]` 省略读取函数时返回概览。代币可用完整合约地址或内置简称，例如 `evg erc20 usdc balanceOf 0`。查询 Uniswap 时传入交易对或流动性池的合约地址。

省略模板时默认使用 `auto`，例如 `evg weth` 和 `evg auto weth` 都会自动推断代币标准。显式指定模板会跳过协议识别，并限制可用的查询。模板无法验证合约是否来自官方部署或符合对应标准。

| 模板 | 合约地址或简称之后的参数示例 |
| --- | --- |
| `erc20` | `allowance OWNER SPENDER` |
| `erc721` | `ownerOf ID`、`tokenURI ID` |
| `erc1155` | `balanceOf OWNER ID`、`uri ID` |
| `uniswap-v2` 或 `v2` | `getReserves`、`reserve0`、`balanceOf OWNER` |
| `uniswap-v3` 或 `v3` | `slot0`、`tick`、`liquidity`、`ticks -60` |

两种池的概览表格都用 `token0`、`token1` 显示底层代币的合约地址，用 `token0.balanceOf(pool)`、`token1.balanceOf(pool)` 显示池子实际持有的余额。在 JSON 中，第一种代币对应 `.token0.address` 和 `.token0.balance`，第二种对应 `.token1.address` 和 `.token1.balance`。

### Uniswap V2 交易对

```sh
pair=0xB4e16d0168e52d35CaCD2c6185b44281Ec28C9Dc
evg -c 1 uniswap-v2 "$pair" -b 26622337
evg -c 1 uniswap-v2 "$pair" getReserves -b 26622337
evg -c 1 uniswap-v2 "$pair" reserve0 -b 26622337 -o value  # 7893961.759912e6
evg -c 1 uniswap-v2 "$pair" balanceOf 0 -o value
```

![以太坊区块 26622337 的 USDC/WETH V2 交易对储备和 LP 代币供应量](docs/uniswap-v2.png)

以太坊主网上这个 USDC/WETH 交易对的 [`getReserves`](https://github.com/Uniswap/v2-core/blob/master/contracts/interfaces/IUniswapV2Pair.sol) 返回 `reserve0`（USDC，6 位小数）、`reserve1`（WETH，18 位小数）和上次更新储备的时间戳 `blockTimestampLast`。三项都能单独查询。

在区块 `26622337`，两项储备（reserves）在 JSON 中分别为 `"7893961759912"` 和 `"5320302420281181001456"`，对应表格中的 `7893961.759912e6` 和 `5320.302420281181001456e18`。合约记录的储备可能与实际余额不同。交易对本身发行 LP 代币，因此 `balanceOf` 和 `totalSupply` 使用 LP 代币自己的小数位数。

### Uniswap V3 流动性池

```sh
pool=0x8ad599c3A0ff1De082011EFDDc58f1908eb6e6D8
evg -c 1 uniswap-v3 "$pool" -b 26622337
evg -c 1 uniswap-v3 "$pool" slot0 -b 26622337 -o json | jq '.value.tick'  # 203299
evg -c 1 uniswap-v3 "$pool" tick -o value
evg -c 1 uniswap-v3 "$pool" liquidity
evg -c 1 uniswap-v3 "$pool" ticks -60
```

![以太坊区块 26622337 的 USDC/WETH V3 池，tick 为 203299，fee 为 3000](docs/uniswap-v3.png)

以太坊主网上这个 USDC/WETH 池的[费率](https://github.com/Uniswap/v3-core/blob/main/contracts/interfaces/pool/IUniswapV3PoolImmutables.sol) `fee` 为 `3000`，按百万分之一计，即 0.3%。`tick` 从 `slot0` 读取当前价格刻度（tick），`ticks -60` 则查询指定刻度的[状态](https://github.com/Uniswap/v3-core/blob/main/contracts/interfaces/pool/IUniswapV3PoolState.sol)。`positions KEY` 接受池内 32 字节的仓位键（position key），格式为 `0x` 后跟 64 个十六进制字符。仓位管理器的非同质化代币（NFT）编号不能直接用作此参数。

定点数（fixed-point number）`sqrtPriceX96`（Q64.96）、当前区间的流动性 `liquidity` 和手续费增长累计值保留原始整数。`protocolFees` 和 `tokensOwed0`、`tokensOwed1` 按各自代币的小数位数显示。

JSON 中的大整数和金额使用十进制字符串。单独查询元组（tuple）时，成员放在 `.value` 下。概览中则按函数名嵌套，例如 `.slot0.tick`。可选字段缺失时，表格显示 `—`，JSON 输出 `null`。

## 命令行补全

确保 `evg` 位于 `PATH` 中。运行适合当前 Shell 的命令，并将其加入启动文件，升级后即可自动使用新版补全。若 Zsh 尚未初始化补全，先运行 `autoload -Uz compinit && compinit`。

- **Bash** — `source <(evg completions bash)`
- **Zsh** — `source <(evg completions zsh)`
- **fish** — `evg completions fish | source`
- **PowerShell** — `evg completions powershell | Out-String | Invoke-Expression`
- **Elvish** — `eval (evg completions elvish | slurp)`

输入 `evg templates na` 或 `evg templates v2 na` 后按 Tab，可将 `na` 补全为 `name`。在 `evg erc20 usdc bal` 中，Tab 会将 `bal` 补全为 `balanceOf`。当前安装的 `evg` 会根据上下文提供模板、内置简称、读取函数和选项。注册和补全均离线完成，不发起远程过程调用（RPC）。

## 查询单个代币字段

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

## 查看代币概览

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
| `auto`（默认） | 终端使用表格。管道（pipe）或文件中，概览和元组查询输出 JSON，单个字段只输出值。未设置 `--unit` 或 `[display].unit` 时，管道中的单个金额保留原始整数。 |
| `table` | 强制使用带字段名的终端视图，管道中也生效。 |
| `json` | 每行一个对象，包含查询上下文。金额始终以最小单位的十进制字符串输出，忽略 `--unit`。 |
| `value` | 每行输出一个标量（scalar），例如 `reserve0` 或 `tick`。金额与表格使用相同的单位，管道中也一样。 |

表格和 `-o value` 默认使用合约返回的 **`decimals()` 作为指数（exponent）**。例如，12 WETH 显示为 `12e18`，12 USDC 显示为 `12e6`。将 `e` 前面的数字乘以 10 的相应次方，即可精确还原链上原始整数。若合约未提供 `decimals()`，则回退到 `e*`。

| `--unit` | 12 WETH 的显示结果 | 含义 |
| --- | --- | --- |
| `default` | `12e18` | 以代币的小数位数作为指数 |
| `'e*'` | `1.2e19` | 科学计数法（scientific notation），小数点前只有一位 |
| `e18` | `12e18` | 所有代币使用固定指数，支持 `e0` 到 `e255` |
| `e20` | `0.12e20` | 改变指数，金额保持不变 |
| `token` | `12` | 仅显示代币数量，省略指数 |
| `raw` | `12000000000000000000` | 最小单位（base unit）的原始整数 |

从 v0.1.4 起，`default` 不再是 `e*` 的别名。要保留旧版显示方式，可传入 `--unit 'e*'`，或在 `[display]` 下设置 `unit = "e*"`。命令行中用单引号包住 `e*`，可防止星号被展开为文件名。零 WETH 默认显示为 `0e18`，使用 `'e*'` 时显示为 `0`。

以上格式用于余额、授权额度、供应量、供应上限和持有数量，均不加千位分隔符。链 ID、区块高度、代币编号和 `decimals` 保持普通数字格式。使用 `token` 时，已识别的非同质化代币（NFT）数量按整数显示。若合约未提供换算所需的小数位数，`token` 模式下查询单个金额会报错，概览中该项显示为 `—`。

### 管道与批量查询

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
# unit = "default"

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

取消 `[display]` 和 `unit` 两行的注释即可设置常用单位。**显式设置任意单位，包括 `"default"`，都会格式化管道中的单个金额。** 要让自动模式在管道中保留原始整数，请保留注释。命令行 `--unit` 优先于配置文件，`--unit default` 可在本次查询中恢复内置格式。

命令行参数优先于环境变量，其次是配置文件和内置默认值。支持 `EVG_CHAIN`、`EVG_RPC_URLS`、`EVG_STRATEGY` 和 `EVG_CONFIG`，单个节点也可用 `ETH_RPC_URL`。配置多个地址时，`EVG_RPC_URLS` 用逗号分隔，优先于 `ETH_RPC_URL`。显式配置的节点列表会完全替代该链的公共默认节点。显式指定一个节点且未指定链时，`evg` 读取该节点的链 ID。配置多个节点时建议明确指定链，链 ID 不符的节点不会收到合约调用。

使用 `--refresh` 时，同一批输入在每条链上共用一个新读取的区块高度（block height），每条结果的所有字段由同一个节点返回。命中缓存的行可能来自不同高度。需要逐行比较时，用 `-b HEIGHT` 指定同一区块。历史查询未命中缓存时，节点需要保留相应区块的状态。

## 本地结果缓存

从 v0.1.3 起，省略 `-b` 时，默认 **12 小时**的缓存（cache）有效期直接适用于同一查询。旧版会先询问节点当前高度，再查该高度的缓存。新版命中时**不发起任何 RPC 请求**，包括获取区块高度和链 ID。指定 `-b HEIGHT` 的查询单独缓存，命中后同样可以离线读取。

命中时，表格显示原查询的区块高度，`cache` 行显示缓存已保存的时长，例如 `hit · 12s old`。JSON 仅在命中时添加 `"cache":{"hit":true,"age_secs":12}`。纯值输出仍只有所查字段。

```sh
evg weth balanceOf 0 -o json --refresh  # 查询节点并更新缓存
evg weth zero -o json                   # 复用同一余额，无需联系节点
evg weth balanceOf 0 --no-cache         # 本次跳过缓存读写
evg weth balanceOf 0 -b 26621993        # 该高度单独缓存
evg cache info -o json
evg cache clear                         # 清空本地查询缓存
```

使用单个自定义节点且未指定链时，命中缓存所显示的链 ID 和区块高度来自上次实际查询。如果节点切换了网络或发生链重组，可用 `--refresh` 重新确认。刷新失败会返回错误，并保留原缓存条目。

缓存按 CLI 版本、节点列表及顺序、策略、链选择、区块请求（`latest` 或指定高度）、模板、目标合约、规范化后的查询和读取选项区分。上例中 `0` 和 `zero` 指向同一地址，且前两条命令都用 JSON，因此可以复用结果。

不同模板的缓存互相独立。V2 和 V3 完整概览都包含两种底层代币的元数据，表格与 JSON 可以复用同一条概览缓存。即使使用 `race` 或 `fallback`，一份概览的全部字段也由同一节点在同一区块高度读取。

单独查询 `balanceOf OWNER`、`allowance` 或 `totalSupply` 时，`default` 和 `token` 都会在同一区块读取金额和 `decimals()`，两种格式共用一条缓存。JSON、原始整数、`e*` 和固定指数会跳过这次元数据读取，共用另一条缓存。

只缓存成功且完整的查询结果。有效期（Time to Live，TTL）从写入起算，命中不会续期。可在 `[cache]` 下设置 `ttl_secs`（正整数，单位为秒），或以 `enabled = false` 关闭缓存。条目数或容量达到上限（默认 1,024 条或 8 MiB）时，优先淘汰最久未使用的条目。`max_entries` 必须为正整数，`max_bytes` 最小为 16,384 字节。缓存目录为 `$XDG_CACHE_HOME/evg/`，默认为 `~/.cache/evg/`。文件可能包含账户地址，缓存不会明文保存 RPC 网址。

## 在 Rust 中使用

```sh
cargo add --git https://github.com/ethever/evm-glance --tag v0.2.1 evm-glance
cargo add tokio --features macros,rt-multi-thread
```

```rust
use evm_glance::{Pool, Strategy, chain, resolve, uniswap::V3Pool};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let eth = chain(1).unwrap();
    let pool = Pool::new(&[eth.rpc_url], Some(eth.id), Strategy::Fallback)?;
    // 在整个批次中复用同一高度。指定历史高度可用 snapshot(Some(26621993))。
    let at = pool.snapshot(None).await?;
    let weth = resolve(at.chain_id, "weth")?;
    let view = at.run(|rpc, block| rpc.overview(weth, block)).await?;
    println!("{weth} @ {} {view:?}", at.block);

    let pair = resolve(at.chain_id, "0xB4e16d0168e52d35CaCD2c6185b44281Ec28C9Dc")?;
    let v2 = at.run(|rpc, block| rpc.uniswap_v2(pair, block)).await?;
    println!("reserve0 {}", v2.reserve0);

    let pool_addr = resolve(at.chain_id, "0x8ad599c3A0ff1De082011EFDDc58f1908eb6e6D8")?;
    // 查询完整 V3 概览时可用 at.run(|rpc, block| rpc.uniswap_v3(pool_addr, block)).await?
    let slot = at.run(|rpc, block| rpc.call(pool_addr, V3Pool::slot0Call {}, block)).await?;
    println!("tick {}  sqrtPriceX96 {}", slot.tick, slot.sqrtPriceX96);
    Ok(())
}
```

`Reader::info` 和 `Reader::overview` 自动识别代币标准。`info_as` 和 `overview_as` 通过第三个参数 `Protocol` 指定标准。`Reader::uniswap_v2` 和 `Reader::uniswap_v3` 读取完整概览。`Reader::call` 支持单独调用 `V2Pair`、`V3Pool` 的读取函数，也可传入自定义的 Alloy `SolCall`。

单节点可直接使用 `Reader::new(url)?`，多节点 `Pool` 需要明确指定链 ID。`run` 中的闭包可能重试或并发执行，请避免副作用。

## 从源码构建

需要 Rust 1.91 或更高版本和 C 编译工具链。自动化测试使用本地模拟数据，[示例](crates/evm-glance/examples/inspect.rs)会访问以太坊主网。

```sh
cargo install --locked --path crates/evm-glance-cli
cargo test --workspace --locked
cargo run --locked -p evm-glance --example inspect
```
