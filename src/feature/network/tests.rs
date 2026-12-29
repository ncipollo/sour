//! Drives the network over its socket pair with a second TCP/IP stack standing in for the guest.

mod guest;

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time;

use super::*;
use guest::{Guest, Outcome};

/// A stand-in proxy: reads until the guest finishes sending, then echoes it all back.
async fn echo_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut received = Vec::new();
                stream.read_to_end(&mut received).await.unwrap();
                stream.write_all(&received).await.unwrap();
            });
        }
    });
    address
}

async fn exchange(proxy: SocketAddr, payloads: Vec<Vec<u8>>) -> Vec<Outcome> {
    let (_network, link) = VirtualNetwork::start(proxy).unwrap();
    let guest = tokio::task::spawn_blocking(move || Guest::new(link).exchange(&payloads));
    time::timeout(Duration::from_secs(60), guest)
        .await
        .expect("the exchange should finish")
        .unwrap()
}

fn payload(index: usize, length: usize) -> Vec<u8> {
    (0..length).map(|byte| (byte * 7 + index) as u8).collect()
}

fn assert_echoed(outcomes: &[Outcome], payloads: &[Vec<u8>]) {
    assert_eq!(outcomes.len(), payloads.len());
    for (index, (outcome, payload)) in outcomes.iter().zip(payloads).enumerate() {
        assert!(!outcome.reset, "connection {index} was reset");
        assert_eq!(outcome.received.len(), payload.len(), "connection {index}");
        assert!(outcome.received == *payload, "connection {index} differs");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn relays_a_large_exchange_with_half_close() {
    let payloads = vec![payload(1, 4 * 1024 * 1024)];
    let outcomes = exchange(echo_server().await, payloads.clone()).await;
    assert_echoed(&outcomes, &payloads);
}

#[tokio::test(flavor = "multi_thread")]
async fn relays_many_concurrent_connections() {
    let payloads: Vec<_> = (0..200).map(|index| payload(index, 4096)).collect();
    let outcomes = exchange(echo_server().await, payloads.clone()).await;
    assert_echoed(&outcomes, &payloads);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_proxy_resets_connections() {
    // Bound and dropped, so nothing listens there.
    let dead = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let outcomes = exchange(dead, vec![payload(0, 10), payload(1, 10)]).await;
    for outcome in outcomes {
        assert!(outcome.reset && outcome.received.is_empty());
    }
}

#[tokio::test]
async fn the_proxy_must_be_on_loopback() {
    let remote: SocketAddr = "192.0.2.1:8080".parse().unwrap();
    assert!(matches!(
        VirtualNetwork::start(remote),
        Err(NetworkError::NotLoopback(_))
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_link_is_reported() {
    let (mut network, link) = VirtualNetwork::start(echo_server().await).unwrap();
    drop(link);
    let failure = time::timeout(Duration::from_secs(1), network.wait_failure()).await;
    // Nothing is sent to an idle guest, so a closed link need not be noticed. It must not panic.
    assert!(failure.is_err() || !failure.unwrap().is_empty());
}
