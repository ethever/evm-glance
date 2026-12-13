//! Run with cargo run -p evm-glance --example inspect
use evm_glance::{Pool, Strategy, chain, resolve};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let eth = chain(1).unwrap();
    let pool = Pool::new(&[eth.rpc_url], Some(eth.id), Strategy::Fallback)?;
    // Resolve the head once and reuse it for every query in this batch.
    let at = pool.snapshot(None).await?;
    let weth = resolve(at.chain_id, "weth")?;
    let info = at.run(|rpc, block| rpc.info(weth, block)).await?;
    println!("{} @ {}: {info:?}", weth, at.block);
    Ok(())
}
