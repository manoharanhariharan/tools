//! End-to-end transport tests against a local websocket server.
//!
//! These do not touch the real venue: the mock speaks the same control frames
//! and binary tick envelope, so the handshake, subscription, parser and
//! lifecycle wiring are all exercised together.

#![cfg(feature = "ws")]

use futures_util::{SinkExt, StreamExt};
use fv_feed::kite::{self, KiteFeedCommand, KiteFeedState, KiteTick, KiteTickerConfig};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

fn index_packet(token: u32, ltp: u32) -> Vec<u8> {
    let mut packet = Vec::new();
    packet.extend_from_slice(&token.to_be_bytes());
    packet.extend_from_slice(&ltp.to_be_bytes());
    packet.extend_from_slice(&ltp.to_be_bytes());
    packet.extend_from_slice(&ltp.to_be_bytes());
    packet.extend_from_slice(&ltp.to_be_bytes());
    packet.extend_from_slice(&ltp.to_be_bytes());
    packet.extend_from_slice(&0u32.to_be_bytes());
    packet.extend_from_slice(&1_700_000_000u32.to_be_bytes());
    let mut message = Vec::new();
    message.extend_from_slice(&1u16.to_be_bytes());
    message.extend_from_slice(&(packet.len() as u16).to_be_bytes());
    message.extend_from_slice(&packet);
    message
}

#[tokio::test]
async fn live_session_subscribes_and_streams_ticks() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();

        let subscribe = socket.next().await.unwrap().unwrap();
        let Message::Text(subscribe) = subscribe else {
            panic!("expected a text subscribe frame");
        };
        assert!(subscribe.contains("\"a\":\"subscribe\""));
        assert!(subscribe.contains("256265"));

        let mode = socket.next().await.unwrap().unwrap();
        let Message::Text(mode) = mode else {
            panic!("expected a text mode frame");
        };
        assert!(mode.contains("\"a\":\"mode\""));
        assert!(mode.contains("\"full\""));

        socket
            .send(Message::Binary(index_packet(256_265, 2_340_685).into()))
            .await
            .unwrap();
        // Keep the socket open long enough for the client to read the tick.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let _ = socket.close(None).await;
    });

    let mut config = KiteTickerConfig::new("AB1234", "enc-token");
    config.root = format!("ws://{address}/");

    let (tick_tx, mut tick_rx) = mpsc::unbounded_channel::<KiteTick>();
    let (state_tx, mut state_rx) = mpsc::unbounded_channel::<KiteFeedState>();
    let (command_tx, command_rx) = mpsc::unbounded_channel::<KiteFeedCommand>();

    let client = tokio::spawn(async move {
        kite::run_forever(
            config,
            vec![256_265],
            move |tick| {
                let _ = tick_tx.send(tick);
            },
            move |state| {
                let _ = state_tx.send(state);
            },
            command_rx,
        )
        .await
    });

    let connected = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match state_rx.recv().await {
                Some(KiteFeedState::Connected) => return true,
                Some(_) => continue,
                None => return false,
            }
        }
    })
    .await
    .expect("connection state");
    assert!(connected, "client should report a connected feed");

    let tick = tokio::time::timeout(Duration::from_secs(5), tick_rx.recv())
        .await
        .expect("tick within timeout")
        .expect("tick channel");
    assert_eq!(tick.instrument_token, 256_265);
    assert!(!tick.tradable);
    assert_eq!(tick.last_price.unwrap().format(2), "23406.85");

    command_tx.send(KiteFeedCommand::Shutdown).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(5), client)
        .await
        .expect("client shutdown")
        .expect("client join");
    assert!(result.is_ok());
    server.await.unwrap();
}

#[tokio::test]
async fn probe_accepts_a_reachable_ticker() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();

    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        // Probe closes immediately after the upgrade.
        let _ = socket.next().await;
    });

    let mut config = KiteTickerConfig::new("AB1234", "enc-token");
    config.root = format!("ws://{address}/");
    kite::probe(&config).await.expect("probe accepts upgrade");
    server.await.unwrap();
}
