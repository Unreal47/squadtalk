use super::*;
use std::time::Duration;

#[tokio::test]
async fn update_waits_for_current_and_previous_sessions() {
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel();
    let session = Arc::new(Mutex::new(Some(SessionSlot { id: 1, tx: cmd_tx })));
    let (previous_tx, previous_rx) = watch::channel(false);
    let (current_tx, current_rx) = watch::channel(false);
    let task_session = Arc::clone(&session);
    let task = tokio::spawn(async move {
        disconnect_for_update(
            &task_session,
            vec![previous_rx, current_rx],
            Duration::from_secs(2),
        )
        .await
    });

    assert!(matches!(
        cmd_rx.recv().await,
        Some(ClientCommand::Disconnect)
    ));
    current_tx.send(true).unwrap();
    tokio::task::yield_now().await;
    assert!(!task.is_finished());
    previous_tx.send(true).unwrap();
    assert!(task.await.unwrap().is_ok());
}

#[tokio::test]
async fn update_fails_if_disconnect_cannot_be_confirmed() {
    let session = Mutex::new(None);
    let (sender, receiver) = watch::channel(false);
    let result = disconnect_for_update(&session, vec![receiver], Duration::from_millis(20)).await;
    assert!(result.unwrap_err().contains("Timed out"));

    let receiver = sender.subscribe();
    drop(sender);
    let result = disconnect_for_update(&session, vec![receiver], Duration::from_secs(1)).await;
    assert!(result.unwrap_err().contains("Could not confirm"));

    assert!(
        disconnect_for_update(&session, vec![], Duration::from_secs(1))
            .await
            .is_ok()
    );
}

#[test]
fn dedicated_and_p2p_sessions_are_mutually_exclusive() {
    let lifecycle = Mutex::new(SessionLifecycle::default());
    let (server_tx, server_rx) = watch::channel(false);
    lifecycle.lock().unwrap().completions.push(server_rx);
    assert!(begin_p2p_start(&lifecycle).is_err());
    server_tx.send(true).unwrap();

    let guard = begin_p2p_start(&lifecycle).expect("P2P can start after server disconnects");
    assert!(ensure_server_connect_allowed(&mut lifecycle.lock().unwrap()).is_err());
    assert!(begin_p2p_start(&lifecycle).is_err());

    let (p2p_tx, p2p_rx) = watch::channel(false);
    lifecycle.lock().unwrap().p2p_completions.push(p2p_rx);
    drop(guard);
    assert!(ensure_server_connect_allowed(&mut lifecycle.lock().unwrap()).is_err());
    assert!(begin_p2p_start(&lifecycle).is_err());
    p2p_tx.send(true).unwrap();
    assert!(ensure_server_connect_allowed(&mut lifecycle.lock().unwrap()).is_ok());
    assert!(begin_p2p_start(&lifecycle).is_ok());
}

#[test]
fn update_blocks_new_connections() {
    let lifecycle = Mutex::new(SessionLifecycle {
        updating: true,
        ..Default::default()
    });
    assert!(begin_p2p_start(&lifecycle).is_err());
    assert!(ensure_server_connect_allowed(&mut lifecycle.lock().unwrap()).is_err());
}
