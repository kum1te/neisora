//! An endpoint belongs to exactly one Player. Embedded libmpv needs neither
//! a public listener nor a platform-specific filesystem or pipe name.
use std::{
    io,
    path::Path,
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc;

pub type Stream = tokio::io::DuplexStream;
#[derive(Clone, Default)]
pub struct Endpoint(Arc<Mutex<Option<mpsc::Sender<Stream>>>>);

pub fn endpoint(_: &Path) -> Endpoint {
    Endpoint::default()
}

pub fn bind(endpoint: &Endpoint) -> io::Result<mpsc::Receiver<Stream>> {
    let mut slot = endpoint.0.lock().unwrap();
    if slot.as_ref().is_some_and(|sender| !sender.is_closed()) {
        return Err(io::ErrorKind::AddrInUse.into());
    }
    let (sender, receiver) = mpsc::channel(32);
    *slot = Some(sender);
    Ok(receiver)
}

pub async fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    let sender = endpoint
        .0
        .lock()
        .unwrap()
        .clone()
        .ok_or(io::ErrorKind::NotConnected)?;
    let (client, server) = tokio::io::duplex(64 * 1024);
    sender.try_send(server).map_err(|error| match error {
        mpsc::error::TrySendError::Closed(_) => io::ErrorKind::NotConnected,
        mpsc::error::TrySendError::Full(_) => io::ErrorKind::WouldBlock,
    })?;
    Ok(client)
}

pub fn present(endpoint: &Endpoint) -> bool {
    endpoint
        .0
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|sender| !sender.is_closed())
}
pub fn cleanup(endpoint: &Endpoint) {
    endpoint.0.lock().unwrap().take();
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;
    #[tokio::test]
    async fn private_bounded_connections_do_not_survive_restart() {
        let a = Endpoint::default();
        let b = Endpoint::default();
        let receiver = bind(&a).unwrap();
        assert!(bind(&a).is_err());
        assert!(!present(&b));
        let mut first = connect(&a).await.unwrap();
        for _ in 1..32 {
            drop(connect(&a).await.unwrap());
        }
        assert_eq!(
            connect(&a).await.unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(receiver);
        assert!(first.read_u8().await.is_err());
        assert!(!present(&a));
        let _next = bind(&a).unwrap();
        assert!(connect(&a).await.is_ok());
        cleanup(&a);
        assert!(connect(&a).await.is_err());
    }
}
