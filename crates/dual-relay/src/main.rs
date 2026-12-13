use std::{io, net::SocketAddr};

use dual_relay::{RelayConfig, serve};
use tokio::net::TcpListener;

#[tokio::main(flavor = "current_thread")]
async fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let bind = args.next().unwrap_or_else(|| "127.0.0.1:4100".to_owned());
    if args.next().is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: dual-relay [127.0.0.1:4100]",
        ));
    }
    let addr: SocketAddr = bind.parse().map_err(io::Error::other)?;
    // Prototype has no TLS or user authentication. Do not expose it to a LAN
    // or public network by accident.
    if !addr.ip().is_loopback() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "prototype Relay requires a loopback bind address",
        ));
    }
    let listener = TcpListener::bind(addr).await?;
    eprintln!(
        "Dual Relay V1 listening on {} (single match, loopback only)",
        listener.local_addr()?
    );
    tokio::select! {
        result = serve(listener, RelayConfig::default()) => result,
        result = tokio::signal::ctrl_c() => result,
    }
}
