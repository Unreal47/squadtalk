use super::*;

struct TestDir(PathBuf);

impl Drop for TestDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("remove test directory");
    }
}

async fn next_relevant(recv: &mut quinn::RecvStream) -> ServerControlMsg {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let msg = net::recv_control(recv).await.expect("receive server message");
            if matches!(msg, ServerControlMsg::Error { .. } | ServerControlMsg::JoinedRoom { .. }) {
                return msg;
            }
        }
    })
    .await
    .expect("server response timed out")
}

#[tokio::test]
async fn channel_invites_are_rejected_without_bypassing_permissions() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-invites-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let mut channels = default_channels(&i18n::Translator::load("en", None));
    channels[2].min_role = ServerRole::Moderator;
    std::fs::write(dir.0.join(CHANNELS_FILE), serde_json::to_vec(&channels).unwrap()).unwrap();

    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    }).await.unwrap();
    let identity = net::ClientIdentity::load_or_create(&dir.0.join("test_identity.key")).unwrap();
    let (_endpoint, conn, _) = net::connect_quic(server.local_addr(), None).await.unwrap();
    let (mut send, mut recv) = conn.accept_bi().await.unwrap();
    let challenge = match net::recv_control(&mut recv).await.unwrap() {
        ServerControlMsg::AuthChallenge { challenge_hex } => challenge_hex,
        other => panic!("unexpected message: {other:?}"),
    };
    let signature_hex = identity.sign_challenge(&challenge).unwrap();
    net::send_control(&mut send, &ClientControlMsg::Hello {
        nick: "test".into(), public_key_hex: identity.public_key_hex, signature_hex,
        muted: false, deafened: false, password: None,
    }).await.unwrap();
    assert!(matches!(net::recv_control(&mut recv).await.unwrap(), ServerControlMsg::Welcome { .. }));

    net::send_control(&mut send, &ClientControlMsg::CreateChannelInvite {
        room_id: 3, max_uses: 1, expires_in_secs: 0, role: ServerRole::Moderator,
    }).await.unwrap();
    assert!(matches!(next_relevant(&mut recv).await, ServerControlMsg::Error { .. }));

    for invite_code in [Some("old-code".to_string()), None] {
        net::send_control(&mut send, &ClientControlMsg::SwitchRoom {
            room_id: 3, password: None, invite_code,
        }).await.unwrap();
        assert!(matches!(next_relevant(&mut recv).await, ServerControlMsg::Error { .. }));
        assert_eq!(server.snapshot().users[0].room_id, 1);
    }
    net::send_control(&mut send, &ClientControlMsg::SwitchRoom {
        room_id: 2, password: None, invite_code: None,
    }).await.unwrap();
    assert!(matches!(next_relevant(&mut recv).await, ServerControlMsg::JoinedRoom { room_id: 2, .. }));
    server.stop();
}
