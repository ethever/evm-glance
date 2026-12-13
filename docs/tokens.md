# Networks and token shortcuts

The [registry](../crates/evm-glance/src/registry.rs) maps a chain ID and a case-insensitive shortcut to a contract address. A lookup on an explicit chain never falls back to another chain. Decimal IDs and hexadecimal IDs prefixed by `0x` also work. For an unlisted network, supply its RPC URL and the contract address.

All built-in HTTPS endpoints use [PublicNode by Allnodes](https://publicnode.com/endpoints). Follow a network link to check the provider's current mainnet endpoint. Public services may rate limit requests.

| Network | ID | Default RPC URL | Token shortcuts |
| --- | ---: | --- | --- |
| [Ethereum](https://ethereum.publicnode.com/) | 1 | `https://ethereum-rpc.publicnode.com` | WETH, USDC, USDT, DAI, WBTC |
| [BNB Smart Chain](https://bsc.publicnode.com/) | 56 | `https://bsc-rpc.publicnode.com` | WBNB, USDC, USDT, DAI |
| [Base](https://base.publicnode.com/) | 8453 | `https://base-rpc.publicnode.com` | WETH, USDC, USDbC, DAI |
| [Arbitrum One](https://arbitrum.publicnode.com/) | 42161 | `https://arbitrum-one-rpc.publicnode.com` | WETH, USDC, USDC.e, USDT0, DAI, WBTC |
| [OP Mainnet](https://optimism.publicnode.com/) | 10 | `https://optimism-rpc.publicnode.com` | WETH, USDC, USDC.e, USDT, USDT0, DAI, WBTC |
| [Polygon PoS](https://polygon.publicnode.com/) | 137 | `https://polygon-bor-rpc.publicnode.com` | WPOL, WETH, USDC, USDC.e, USDT0, DAI, WBTC |

## How shortcuts resolve

- Without a chain, `WETH`, `USDC`, `USDT`, `DAI` and `WBTC` default to Ethereum. `WBNB` and `BSC-USD` default to BNB Smart Chain, `USDbC` to Base and `WPOL` or `WMATIC` to Polygon. Specify a network for `USDC.e` or `USDT0`.
- On BNB Smart Chain, `USDC`, `USDT` and `DAI` select Binance-Peg contracts. BscScan labels the `USDT` address as `BSC-USD`. Both shortcuts work. BNB Smart Chain's USDC and USDT contracts report 18 decimals, while their Ethereum counterparts report 6.
- On the five other networks, `USDC` selects [Circle's deployment](https://developers.circle.com/stablecoins/usdc-contract-addresses). The bridged contract has a separate shortcut, `USDbC` on Base and `USDC.e` on Arbitrum, Optimism and Polygon. Several bridged contracts also return `USDC` from `symbol()`. Compare the chain ID and contract address to distinguish them.
- On Arbitrum and Polygon, `USDT` is an alias for [USDT0](https://docs.tenet.network/technical-documentation/deployments). On Optimism, `USDT` and `USDT0` identify two different contracts. On Polygon, `WMATIC` is an alias for `WPOL`.

## Contract references

The registry stores the addresses in one place. These references let you cross-check them. For the Aave address books, use the underlying asset address (`*_UNDERLYING`).

| Network | Sources |
| --- | --- |
| Ethereum | [Uniswap WETH](https://developers.uniswap.org/docs/protocols/v3/deployments/v3-ethereum-deployments), [Tether USDT](https://tether.to/en/supported-protocols/), [Aave Ethereum](https://github.com/aave-dao/aave-address-book/blob/main/src/AaveV3Ethereum.sol) |
| BNB Smart Chain | [Uniswap WBNB](https://developers.uniswap.org/docs/protocols/v3/deployments/v3-bnb-deployments), [Binance-Peg USDC](https://bscscan.com/token/0x8ac76a51cc950d9822d68b83fe1ad97b32cd580d), [Binance-Peg BSC-USD](https://bscscan.com/token/0x55d398326f99059fF775485246999027B3197955), [Binance-Peg DAI](https://bscscan.com/token/0x1af3f329e8be154074d8769d1ffa4ee058b1dbc3) |
| Base | [Aave Base](https://github.com/aave-dao/aave-address-book/blob/main/src/AaveV3Base.sol), [Superchain DAI](https://github.com/ethereum-optimism/ethereum-optimism.github.io/blob/master/data/DAI/data.json) |
| Arbitrum One | [Aave Arbitrum](https://github.com/aave-dao/aave-address-book/blob/main/src/AaveV3Arbitrum.sol) |
| OP Mainnet | [Uniswap WETH](https://developers.uniswap.org/docs/protocols/v3/deployments/v3-optimism-deployments), [Superchain DAI](https://github.com/ethereum-optimism/ethereum-optimism.github.io/blob/master/data/DAI/data.json), [USDC.e](https://optimistic.etherscan.io/address/0x7f5c764cbc14f9669b88837ca1490cca17c31607), [USDT](https://optimistic.etherscan.io/token/0x94b008aa00579c1307b0ef2c499ad98a8ce58e58), [WBTC](https://optimistic.etherscan.io/token/0x68f180fcce6836688e9084f035309e29bf0a2095) |
| Polygon PoS | [Polygon mapped tokens](https://docs.polygon.technology/pos/reference/mapped-tokens), [WPOL](https://polygonscan.com/address/0x0d500B1d8E8eF31E21C99d1Db9A6444d3ADf1270) |
