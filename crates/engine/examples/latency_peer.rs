#[path = "../tests/latency/receipts.rs"]
mod receipts;

use anyhow::{Result, ensure};
use melody_engine::{
    link::{Client, Link},
    security::{Device, random},
};
use std::{
    io::{self, BufRead, IsTerminal, Read, Write},
    sync::Arc,
};
use zeroize::Zeroizing;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> Result<()> {
    ensure!(
        !io::stdin().is_terminal() && !io::stdout().is_terminal(),
        "test pipes required"
    );
    let device = Arc::new(Device::from_seed(&Zeroizing::new(random())));
    println!("{}", device.public().id());
    io::stdout().flush()?;
    let mut line = Zeroizing::new(String::new());
    io::stdin().lock().take(64 * 1024).read_line(&mut line)?;
    let (link, local): (Link, bool) = serde_json::from_str(&line)?;
    ensure!(link.ipc.is_none() && link.lan.is_some() && link.server.is_some());
    let mut peer = Client::new(link, device);
    receipts::network(&mut peer).await?;
    if local {
        receipts::recovery(&mut peer).await?;
    }
    Ok(())
}
