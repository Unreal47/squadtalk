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
            let msg = net::recv_control(recv)
                .await
                .expect("receive server message");
            if matches!(
                msg,
                ServerControlMsg::Error { .. } | ServerControlMsg::JoinedRoom { .. }
            ) {
                return msg;
            }
        }
    })
    .await
    .expect("server response timed out")
}

async fn connect_identity(
    server: &ServerHandle,
    identity: &net::ClientIdentity,
) -> (
    quinn::Endpoint,
    quinn::Connection,
    quinn::SendStream,
    quinn::RecvStream,
    u32,
) {
    let (endpoint, conn, send, recv, welcome) = connect_with_welcome(server, identity).await;
    let ServerControlMsg::Welcome { user_id, .. } = welcome else {
        unreachable!()
    };
    (endpoint, conn, send, recv, user_id)
}

async fn connect_with_welcome(
    server: &ServerHandle,
    identity: &net::ClientIdentity,
) -> (
    quinn::Endpoint,
    quinn::Connection,
    quinn::SendStream,
    quinn::RecvStream,
    ServerControlMsg,
) {
    connect_client(server, identity, false).await
}

async fn connect_client(
    server: &ServerHandle,
    identity: &net::ClientIdentity,
    supports_delta: bool,
) -> (
    quinn::Endpoint,
    quinn::Connection,
    quinn::SendStream,
    quinn::RecvStream,
    ServerControlMsg,
) {
    let (endpoint, conn, _) = net::connect_quic(server.local_addr(), None).await.unwrap();
    let (mut send, mut recv) = conn.accept_bi().await.unwrap();
    let challenge = match net::recv_control(&mut recv).await.unwrap() {
        ServerControlMsg::AuthChallenge { challenge_hex } => challenge_hex,
        other => panic!("unexpected message: {other:?}"),
    };
    net::send_control(
        &mut send,
        &ClientControlMsg::Hello {
            nick: "test".into(),
            public_key_hex: identity.public_key_hex.clone(),
            signature_hex: identity.sign_challenge(&challenge).unwrap(),
            muted: false,
            deafened: false,
            password: None,
            supports_delta,
            initial_room_id: None,
            initial_room_name: None,
            initial_room_password: None,
        },
    )
    .await
    .unwrap();
    let welcome = match net::recv_control(&mut recv).await.unwrap() {
        msg @ ServerControlMsg::Welcome { .. } => msg,
        other => panic!("unexpected message: {other:?}"),
    };
    (endpoint, conn, send, recv, welcome)
}

async fn receive_matching(
    recv: &mut quinn::RecvStream,
    predicate: impl Fn(&ServerControlMsg) -> bool,
) -> ServerControlMsg {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let msg = net::recv_control(recv)
                .await
                .expect("receive server message");
            if predicate(&msg) {
                return msg;
            }
        }
    })
    .await
    .expect("server response timed out")
}

#[tokio::test]
async fn client_can_join_initial_channel_in_welcome() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-initial-room-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let identity = net::ClientIdentity::load_or_create(&dir.0.join("test_identity.key")).unwrap();
    let (endpoint, conn, _) = net::connect_quic(server.local_addr(), None).await.unwrap();
    let (mut send, mut recv) = conn.accept_bi().await.unwrap();
    let challenge = match net::recv_control(&mut recv).await.unwrap() {
        ServerControlMsg::AuthChallenge { challenge_hex } => challenge_hex,
        other => panic!("unexpected message: {other:?}"),
    };
    net::send_control(
        &mut send,
        &ClientControlMsg::Hello {
            nick: "test".into(),
            public_key_hex: identity.public_key_hex.clone(),
            signature_hex: identity.sign_challenge(&challenge).unwrap(),
            muted: false,
            deafened: false,
            password: None,
            supports_delta: true,
            initial_room_id: Some(2),
            initial_room_name: None,
            initial_room_password: None,
        },
    )
    .await
    .unwrap();

    match net::recv_control(&mut recv).await.unwrap() {
        ServerControlMsg::Welcome { room_id, .. } => assert_eq!(room_id, 2),
        other => panic!("unexpected message: {other:?}"),
    }
    conn.close(0u32.into(), b"test done");
    drop(endpoint);
    server.stop();
}

#[tokio::test]
async fn delta_clients_receive_only_what_changed() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-delta-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let viewer = net::ClientIdentity::load_or_create(&dir.0.join("viewer.key")).unwrap();
    let other = net::ClientIdentity::load_or_create(&dir.0.join("other.key")).unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_viewer_endpoint, _viewer_conn, _viewer_send, mut viewer_recv, _) =
        connect_client(&server, &viewer, true).await;
    let (_other_endpoint, other_conn, mut other_send, _other_recv, welcome) =
        connect_client(&server, &other, true).await;
    let ServerControlMsg::Welcome {
        user_id: other_id,
        users,
        ..
    } = welcome
    else {
        unreachable!()
    };
    assert_eq!(users.len(), 2);
    assert!(users
        .iter()
        .all(|u| u.effective_permissions.is_empty() != (u.user_id == other_id)));

    let is_state = |msg: &ServerControlMsg| {
        matches!(
            msg,
            ServerControlMsg::StateDelta { .. } | ServerControlMsg::StateUpdated { .. }
        )
    };
    let joined = receive_matching(&mut viewer_recv, is_state).await;
    assert!(
        matches!(joined, ServerControlMsg::StateDelta { users, channels: None, groups: None, .. }
        if users.len() == 1 && users[0].user_id == other_id)
    );

    net::send_control(
        &mut other_send,
        &ClientControlMsg::SetStatus {
            muted: true,
            deafened: false,
        },
    )
    .await
    .unwrap();
    let muted = receive_matching(&mut viewer_recv, is_state).await;
    assert!(
        matches!(muted, ServerControlMsg::StateDelta { users, removed_user_ids, .. }
        if users.len() == 1 && users[0].muted && removed_user_ids.is_empty())
    );

    other_conn.close(0u32.into(), b"bye");
    let left = receive_matching(&mut viewer_recv, is_state).await;
    assert!(
        matches!(left, ServerControlMsg::StateDelta { users, removed_user_ids, .. }
        if users.is_empty() && removed_user_ids == [other_id])
    );
    server.stop();
}

#[tokio::test]
async fn restricted_channel_members_are_filtered_per_recipient() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-visibility-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    let late_guest = net::ClientIdentity::load_or_create(&dir.0.join("late-guest.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([(
            owner.identity_id.clone(),
            ServerRole::Owner,
        )]))
        .unwrap(),
    )
    .unwrap();
    let mut channels = default_channels(&i18n::Translator::load("en", None));
    channels[2].name = "Restricted".into();
    channels[2].min_role = ServerRole::Moderator;
    std::fs::write(
        dir.0.join(CHANNELS_FILE),
        serde_json::to_vec(&channels).unwrap(),
    )
    .unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_owner_endpoint, _owner_conn, mut owner_send, mut owner_recv, owner_id) =
        connect_identity(&server, &owner).await;
    let (_guest_endpoint, _guest_conn, mut guest_send, mut guest_recv, guest_id) =
        connect_identity(&server, &guest).await;

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SwitchRoom {
            room_id: 3,
            password: None,
            invite_code: None,
        },
    )
    .await
    .unwrap();
    let owner_state = receive_matching(&mut owner_recv, |msg| {
        matches!(
            msg, ServerControlMsg::StateUpdated { users, .. }
                if users.iter().any(|u| u.user_id == owner_id && u.room_id == 3)
        )
    })
    .await;
    assert!(matches!(owner_state, ServerControlMsg::StateUpdated { .. }));
    let guest_state = receive_matching(&mut guest_recv, |msg| {
        matches!(
            msg, ServerControlMsg::StateUpdated { users, .. }
                if !users.iter().any(|u| u.user_id == owner_id)
        )
    })
    .await;
    assert!(
        matches!(guest_state, ServerControlMsg::StateUpdated { channels, users, .. }
        if channels.iter().any(|c| c.id == 3) && users.iter().any(|u| u.user_id == guest_id))
    );

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SendChat {
            scope: ChatScope::Server,
            text: "hello".into(),
            image_data_url: None,
            image_name: None,
        },
    )
    .await
    .unwrap();
    let msg = receive_matching(&mut guest_recv, |msg| {
        if let ServerControlMsg::Notice { text } = msg {
            assert!(
                !text.contains("Restricted"),
                "restricted move was disclosed"
            );
        }
        matches!(msg, ServerControlMsg::ChatBroadcast(chat) if chat.text == "hello")
    })
    .await;
    let ServerControlMsg::ChatBroadcast(chat) = msg else {
        unreachable!()
    };
    assert_eq!(chat.room_id, 0);
    let message_id = chat.id;

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SendChat {
            scope: ChatScope::Channel,
            text: "private".into(),
            image_data_url: None,
            image_name: None,
        },
    )
    .await
    .unwrap();
    receive_matching(&mut owner_recv, |msg| {
        matches!(
            msg, ServerControlMsg::ChatBroadcast(chat) if chat.text == "private"
        )
    })
    .await;
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::Ping {
            nonce: 99,
            sent_at_ms: 0,
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| {
        assert!(!matches!(msg, ServerControlMsg::ChatBroadcast(chat) if chat.scope == ChatScope::Channel));
        matches!(msg, ServerControlMsg::Pong { nonce: 99, .. })
    }).await;

    let (_late_endpoint, _late_conn, _late_send, _late_recv, welcome) =
        connect_with_welcome(&server, &late_guest).await;
    assert!(
        matches!(welcome, ServerControlMsg::Welcome { channels, users, server_history, .. }
        if channels.iter().any(|c| c.id == 3)
            && !users.iter().any(|u| u.user_id == owner_id)
            && server_history.iter().any(|chat| chat.id == message_id && chat.room_id == 0))
    );
    let (_second_endpoint, _second_conn, mut second_send, mut second_recv, second_id) =
        connect_identity(&server, &guest).await;
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SetUserRole {
            target_user_id: guest_id,
            role: ServerRole::Moderator,
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| matches!(
        msg, ServerControlMsg::StateUpdated { users, .. }
            if users.iter().any(|u| u.user_id == owner_id && u.room_id == 3)
                && users.iter().any(|u| u.user_id == second_id && u.role == ServerRole::Moderator)
    )).await;
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::SwitchRoom {
            room_id: 3,
            password: None,
            invite_code: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 3, .. }
    ));
    net::send_control(
        &mut second_send,
        &ClientControlMsg::SwitchRoom {
            room_id: 3,
            password: None,
            invite_code: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut second_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 3, .. }
    ));
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SetUserRole {
            target_user_id: guest_id,
            role: ServerRole::User,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 1, .. }
    ));
    assert!(matches!(
        next_relevant(&mut second_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 1, .. }
    ));
    receive_matching(&mut guest_recv, |msg| {
        matches!(
            msg, ServerControlMsg::StateUpdated { users, .. }
                if users.iter().any(|u| u.user_id == guest_id && u.role == ServerRole::User)
                    && users.iter().any(|u| u.user_id == second_id && u.role == ServerRole::User)
                    && !users.iter().any(|u| u.user_id == owner_id)
        )
    })
    .await;
    server.stop();
}

async fn wait_for_role(server: &ServerHandle, user_id: u32, role: ServerRole) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if server
                .snapshot()
                .users
                .iter()
                .any(|user| user.user_id == user_id && user.role == role)
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("role change timed out");
}

#[tokio::test]
async fn groups_enforce_permissions_delegation_and_channel_access_across_restart() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-groups-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let moderator = net::ClientIdentity::load_or_create(&dir.0.join("moderator.key")).unwrap();
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([
            (owner.identity_id.clone(), ServerRole::Owner),
            (moderator.identity_id.clone(), ServerRole::Moderator),
        ]))
        .unwrap(),
    )
    .unwrap();

    let mut groups = GroupData::default();
    groups.groups.get_mut(GUEST_GROUP_ID).unwrap().permissions =
        vec![GroupPermission::Join, GroupPermission::Chat];
    groups.groups.insert(
        "delegate".into(),
        ServerGroup {
            id: "delegate".into(),
            name: "Delegate".into(),
            permissions: vec![GroupPermission::ManageGroups],
        },
    );
    groups.groups.insert(
        "helper".into(),
        ServerGroup {
            id: "helper".into(),
            name: "Helper".into(),
            permissions: vec![
                GroupPermission::Join,
                GroupPermission::Speak,
                GroupPermission::Chat,
                GroupPermission::Warn,
            ],
        },
    );
    groups
        .assignments
        .insert(moderator.identity_id.clone(), vec!["delegate".into()]);
    let equal_permissions = groups
        .permissions_for(&moderator.identity_id, ServerRole::Moderator)
        .into_iter()
        .collect();
    groups.groups.insert(
        "equal".into(),
        ServerGroup {
            id: "equal".into(),
            name: "Equal".into(),
            permissions: equal_permissions,
        },
    );
    save_group_data(&dir.0.join(GROUPS_FILE), &groups).unwrap();
    let mut channels = default_channels(&i18n::Translator::load("en", None));
    channels[2].min_role = ServerRole::Owner;
    std::fs::write(
        dir.0.join(CHANNELS_FILE),
        serde_json::to_vec(&channels).unwrap(),
    )
    .unwrap();
    let options = || ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    };
    let server = ServerHandle::start(options()).await.unwrap();
    let (_oe, _oc, mut owner_send, mut owner_recv, owner_id) =
        connect_identity(&server, &owner).await;
    let (_me, _mc, mut mod_send, mut mod_recv, _mod_id) =
        connect_identity(&server, &moderator).await;
    let (_ge, _gc, mut guest_send, mut guest_recv, guest_id) =
        connect_identity(&server, &guest).await;
    {
        let st = lock_state(&server.state);
        assert!(st.has_permission(guest_id, GroupPermission::Chat));
        assert!(!st.has_permission(guest_id, GroupPermission::Speak));
        assert!(!st.has_permission(guest_id, GroupPermission::Warn));
    }

    net::send_control(
        &mut guest_send,
        &ClientControlMsg::WarnUser {
            target_user_id: owner_id,
            reason: "denied".into(),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::MoveUser {
            target_user_id: guest_id,
            room_id: 3,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut owner_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(
        &mut mod_send,
        &ClientControlMsg::SetUserGroups {
            target_user_id: guest_id,
            group_ids: vec!["equal".into()],
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut mod_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(
        &mut mod_send,
        &ClientControlMsg::SaveGroup {
            group: ServerGroup {
                id: "helper".into(),
                name: "Helper".into(),
                permissions: vec![GroupPermission::Ban],
            },
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut mod_recv).await,
        ServerControlMsg::Error { .. }
    ));

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SaveGroup {
            group: ServerGroup {
                id: String::new(),
                name: "Images".into(),
                permissions: vec![GroupPermission::SendImages],
            },
        },
    )
    .await
    .unwrap();
    let updated = receive_matching(&mut owner_recv, |msg| {
        matches!(msg, ServerControlMsg::StateUpdated { groups, .. }
        if groups.iter().any(|group| group.name == "Images"))
    })
    .await;
    let ServerControlMsg::StateUpdated { groups, .. } = updated else {
        unreachable!()
    };
    let images_id = groups
        .iter()
        .find(|group| group.name == "Images")
        .unwrap()
        .id
        .clone();
    net::send_control(
        &mut mod_send,
        &ClientControlMsg::SetUserGroups {
            target_user_id: guest_id,
            group_ids: vec!["helper".into(), images_id.clone()],
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| matches!(msg, ServerControlMsg::StateUpdated { users, .. }
        if users.iter().any(|u| u.user_id == guest_id && u.groups.contains(&"helper".to_string()) &&
            u.groups.contains(&images_id) && u.effective_permissions.contains(&GroupPermission::Speak) &&
            u.effective_permissions.contains(&GroupPermission::SendImages) && !u.groups.contains(&"guest".to_string())))).await;
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::DeleteGroup {
            group_id: images_id.clone(),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut owner_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::WarnUser {
            target_user_id: owner_id,
            reason: "allowed".into(),
        },
    )
    .await
    .unwrap();
    receive_matching(
        &mut owner_recv,
        |msg| matches!(msg, ServerControlMsg::Notice { text } if text == "Warning: allowed"),
    )
    .await;
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SetChannelGroups {
            room_id: 3,
            group_ids: vec!["helper".into()],
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| matches!(msg, ServerControlMsg::StateUpdated { channels, .. }
        if channels.iter().any(|channel| channel.id == 3 && channel.allowed_groups == vec!["helper"]))).await;
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::SwitchRoom {
            room_id: 3,
            password: None,
            invite_code: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 3, .. }
    ));
    net::send_control(
        &mut mod_send,
        &ClientControlMsg::SetUserGroups {
            target_user_id: guest_id,
            group_ids: vec![],
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 1, .. }
    ));
    net::send_control(
        &mut mod_send,
        &ClientControlMsg::SetUserGroups {
            target_user_id: guest_id,
            group_ids: vec!["helper".into(), images_id.clone()],
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| {
        matches!(msg, ServerControlMsg::StateUpdated { users, .. }
        if users.iter().any(|u| u.user_id == guest_id && u.groups.contains(&images_id)))
    })
    .await;
    server.stop();

    let server = ServerHandle::start(options()).await.unwrap();
    let (_ge, _gc, _gs, mut guest_recv, welcome) = connect_with_welcome(&server, &guest).await;
    assert!(
        matches!(welcome, ServerControlMsg::Welcome { user_id, users, channels, .. }
        if users.iter().any(|u| u.user_id == user_id && u.groups.contains(&"helper".to_string()) &&
            u.groups.contains(&images_id) && u.effective_permissions.contains(&GroupPermission::Speak))
            && channels.iter().any(|c| c.id == 3 && c.allowed_groups == vec!["helper"]))
    );
    let (_me, _mc, mut mod_send, _mr, _mid) = connect_identity(&server, &moderator).await;
    let new_guest_id = server
        .snapshot()
        .users
        .iter()
        .find(|user| user.identity_id == guest.identity_id)
        .unwrap()
        .user_id;
    net::send_control(
        &mut mod_send,
        &ClientControlMsg::SetUserGroups {
            target_user_id: new_guest_id,
            group_ids: vec![],
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| {
        matches!(msg, ServerControlMsg::StateUpdated { users, .. }
        if users.iter().any(|u| u.user_id == new_guest_id && u.groups == vec!["guest"] &&
            !u.effective_permissions.contains(&GroupPermission::Speak) &&
            u.effective_permissions.contains(&GroupPermission::Chat)))
    })
    .await;
    server.stop();
}

#[tokio::test]
async fn server_stats_count_voice_and_require_administrator() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-stats-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([(
            owner.identity_id.clone(),
            ServerRole::Owner,
        )]))
        .unwrap(),
    )
    .unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_owner_endpoint, _owner_conn, mut owner_send, mut owner_recv, _) =
        connect_identity(&server, &owner).await;
    let (_guest_endpoint, guest_conn, mut guest_send, mut guest_recv, welcome) =
        connect_with_welcome(&server, &guest).await;
    assert!(matches!(
        welcome,
        ServerControlMsg::Welcome {
            supports_stats: true,
            ..
        }
    ));

    net::send_control(&mut guest_send, &ClientControlMsg::GetServerStats)
        .await
        .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::Error { .. }
    ));

    let mut packet = [0u8; MAX_UDP_PACKET];
    let len = protocol::encode(
        &protocol::PacketHeader::voice(1, 0, 1, 0),
        b"voice",
        &mut packet,
    )
    .unwrap();
    guest_conn
        .send_datagram(Bytes::copy_from_slice(&packet[..len]))
        .unwrap();

    let stats = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            net::send_control(&mut owner_send, &ClientControlMsg::GetServerStats)
                .await
                .unwrap();
            let reply = receive_matching(&mut owner_recv, |msg| {
                matches!(msg, ServerControlMsg::ServerStats { .. })
            })
            .await;
            let ServerControlMsg::ServerStats { stats } = reply else {
                unreachable!()
            };
            if stats.voice_out_packets > 0 {
                return stats;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("voice was not counted");

    assert_eq!(stats.clients, 2);
    assert_eq!((stats.voice_in_packets, stats.voice_out_packets), (1, 1));
    assert_eq!(stats.voice_in_bytes, len as u64);
    assert!(stats.memory_bytes > 0);
}

#[tokio::test]
async fn screen_frames_bypass_control_request_limit() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-screen-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let sender = net::ClientIdentity::load_or_create(&dir.0.join("sender.key")).unwrap();
    let viewer = net::ClientIdentity::load_or_create(&dir.0.join("viewer.key")).unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_sender_endpoint, sender_conn, mut sender_send, mut sender_recv, sender_id) =
        connect_identity(&server, &sender).await;
    let (_viewer_endpoint, viewer_conn, mut viewer_send, mut viewer_recv, viewer_id) =
        connect_identity(&server, &viewer).await;

    net::send_control(
        &mut sender_send,
        &ClientControlMsg::StartScreenShare {
            share_id: 42,
            has_app_audio: true,
        },
    )
    .await
    .unwrap();

    // Viewer should see `screen_sharing: true` in user state and `ScreenShareStarted`.
    receive_matching(&mut viewer_recv, |msg| match msg {
        ServerControlMsg::StateUpdated { users, .. }
        | ServerControlMsg::StateDelta { users, .. } => users
            .iter()
            .any(|u| u.user_id == sender_id && u.screen_sharing),
        _ => false,
    })
    .await;

    // Binary QUIC uni-stream video frame must reach viewer and NOT echo back to sender.
    let payload = b"raw-jpeg-frame-bytes";
    let hdr = protocol::ScreenFrameHeader {
        share_id: 42,
        sender_id: 0,
        sequence: 77,
        width: 1280,
        height: 720,
        codec: protocol::SCREEN_CODEC_JPEG,
        payload_len: payload.len() as u32,
    };
    let mut hdr_bytes = [0u8; protocol::SCREEN_FRAME_HEADER_LEN];
    hdr.encode(&mut hdr_bytes);
    let mut uni = sender_conn.open_uni().await.unwrap();
    uni.write_all(&hdr_bytes).await.unwrap();
    uni.write_all(payload).await.unwrap();
    uni.finish().unwrap();

    let mut rx_uni = tokio::time::timeout(Duration::from_secs(5), viewer_conn.accept_uni())
        .await
        .expect("viewer did not receive binary screen uni stream")
        .unwrap();
    let mut rx_hdr = [0u8; protocol::SCREEN_FRAME_HEADER_LEN];
    rx_uni.read_exact(&mut rx_hdr).await.unwrap();
    let decoded_hdr = protocol::ScreenFrameHeader::decode(&rx_hdr).unwrap();
    assert_eq!(decoded_hdr.share_id, 42);
    assert_eq!(decoded_hdr.sender_id, sender_id);
    assert_eq!(decoded_hdr.sequence, 77);
    let mut rx_payload = vec![0u8; decoded_hdr.payload_len as usize];
    rx_uni.read_exact(&mut rx_payload).await.unwrap();
    assert_eq!(&rx_payload, payload);

    // Sender must NOT receive its own binary video frame.
    assert!(
        tokio::time::timeout(Duration::from_millis(120), sender_conn.accept_uni())
            .await
            .is_err()
    );

    // H.264 keyframe + delta sent back-to-back must preserve keyframe ahead of delta,
    // and RequestScreenKeyframe must relay ScreenKeyframeRequested to the sender.
    for (seq_i, codec_i, bytes_i) in [
        (
            78u32,
            protocol::SCREEN_CODEC_H264_KEY,
            b"h264-key".as_slice(),
        ),
        (
            79u32,
            protocol::SCREEN_CODEC_H264_DELTA,
            b"h264-delta".as_slice(),
        ),
    ] {
        let h264_hdr = protocol::ScreenFrameHeader {
            share_id: 42,
            sender_id: 0,
            sequence: seq_i,
            width: 1920,
            height: 1080,
            codec: codec_i,
            payload_len: bytes_i.len() as u32,
        };
        let mut h264_hdr_bytes = [0u8; protocol::SCREEN_FRAME_HEADER_LEN];
        h264_hdr.encode(&mut h264_hdr_bytes);
        let mut huni = sender_conn.open_uni().await.unwrap();
        huni.write_all(&h264_hdr_bytes).await.unwrap();
        huni.write_all(bytes_i).await.unwrap();
        huni.finish().unwrap();
    }
    let mut got_seqs = Vec::new();
    for _ in 0..2 {
        let mut rx_u = tokio::time::timeout(Duration::from_secs(5), viewer_conn.accept_uni())
            .await
            .expect("viewer did not receive H.264 stream")
            .unwrap();
        let mut rh = [0u8; protocol::SCREEN_FRAME_HEADER_LEN];
        rx_u.read_exact(&mut rh).await.unwrap();
        let dh = protocol::ScreenFrameHeader::decode(&rh).unwrap();
        let mut rp = vec![0u8; dh.payload_len as usize];
        rx_u.read_exact(&mut rp).await.unwrap();
        got_seqs.push((dh.sequence, dh.codec));
    }
    got_seqs.sort_by_key(|x| x.0);
    assert_eq!(
        got_seqs,
        vec![
            (78, protocol::SCREEN_CODEC_H264_KEY),
            (79, protocol::SCREEN_CODEC_H264_DELTA),
        ]
    );

    net::send_control(
        &mut viewer_send,
        &ClientControlMsg::RequestScreenKeyframe {
            target_user_id: sender_id,
        },
    )
    .await
    .unwrap();
    let kf_req = receive_matching(&mut sender_recv, |msg| {
        matches!(msg, ServerControlMsg::ScreenKeyframeRequested { .. })
    })
    .await;
    assert!(matches!(
        kf_req,
        ServerControlMsg::ScreenKeyframeRequested { requester_id } if requester_id == viewer_id
    ));

    // `PacketType::ScreenAudio` datagram must reach viewer and NOT echo back to sender.
    let mut pkt = [0u8; MAX_UDP_PACKET];
    let len = protocol::encode(
        &protocol::PacketHeader::screen_audio(1, 0, 10, 960),
        b"screen-opus",
        &mut pkt,
    )
    .unwrap();
    sender_conn
        .send_datagram(Bytes::copy_from_slice(&pkt[..len]))
        .unwrap();
    let dgram = tokio::time::timeout(Duration::from_secs(5), viewer_conn.read_datagram())
        .await
        .expect("viewer did not receive screen audio datagram")
        .unwrap();
    let (aud_hdr, aud_payload) = protocol::decode(&dgram).unwrap();
    assert_eq!(aud_hdr.packet_type, protocol::PacketType::ScreenAudio);
    assert_eq!(aud_hdr.sender_id, sender_id);
    assert_eq!(aud_payload, b"screen-opus");
    assert!(
        tokio::time::timeout(Duration::from_millis(80), sender_conn.read_datagram())
            .await
            .is_err()
    );

    // A muted/deafened viewer still receives `ScreenAudio` (but not `Voice`).
    net::send_control(
        &mut viewer_send,
        &ClientControlMsg::SetStatus {
            muted: true,
            deafened: true,
        },
    )
    .await
    .unwrap();
    receive_matching(&mut viewer_recv, |msg| match msg {
        ServerControlMsg::StateUpdated { users, .. }
        | ServerControlMsg::StateDelta { users, .. } => users
            .iter()
            .any(|u| u.user_id == viewer_id && u.muted && u.deafened),
        _ => false,
    })
    .await;

    let vlen = protocol::encode(
        &protocol::PacketHeader::voice(1, 0, 11, 960),
        b"voice-muted",
        &mut pkt,
    )
    .unwrap();
    sender_conn
        .send_datagram(Bytes::copy_from_slice(&pkt[..vlen]))
        .unwrap();
    let slen = protocol::encode(
        &protocol::PacketHeader::screen_audio(1, 0, 12, 1920),
        b"stream-still-audible",
        &mut pkt,
    )
    .unwrap();
    sender_conn
        .send_datagram(Bytes::copy_from_slice(&pkt[..slen]))
        .unwrap();
    let dgram2 = tokio::time::timeout(Duration::from_secs(5), viewer_conn.read_datagram())
        .await
        .expect("deafened viewer should still receive screen audio")
        .unwrap();
    let (aud2_hdr, aud2_payload) = protocol::decode(&dgram2).unwrap();
    assert_eq!(aud2_hdr.packet_type, protocol::PacketType::ScreenAudio);
    assert_eq!(aud2_payload, b"stream-still-audible");

    for sequence in 0..30 {
        net::send_control(
            &mut sender_send,
            &ClientControlMsg::SendScreenFrame {
                share_id: 42,
                sequence,
                mime: "image/jpeg".into(),
                width: 1280,
                height: 720,
                data_base64: "aGVsbG8=".into(),
                has_app_audio: false,
            },
        )
        .await
        .unwrap();
    }
    net::send_control(
        &mut sender_send,
        &ClientControlMsg::SendScreenAudioFrame {
            share_id: 42,
            sequence: 7,
            sample_rate: 48000,
            pcm_s16le_base64: "aGVsbG8=".into(),
        },
    )
    .await
    .unwrap();

    // Sender must not get legacy frames/errors back.
    assert!(tokio::time::timeout(Duration::from_millis(80), async {
        loop {
            let msg = net::recv_control::<ServerControlMsg>(&mut sender_recv)
                .await
                .ok()?;
            if matches!(
                msg,
                ServerControlMsg::ScreenFrame { .. }
                    | ServerControlMsg::ScreenAudioFrame { .. }
                    | ServerControlMsg::Error { .. }
            ) {
                return Some(msg);
            }
        }
    })
    .await
    .is_err());

    let frame = receive_matching(&mut viewer_recv, |msg| {
        matches!(msg, ServerControlMsg::ScreenFrame { sequence: 29, .. })
    })
    .await;
    assert!(matches!(
        frame,
        ServerControlMsg::ScreenFrame {
            share_id: 42,
            sequence: 29,
            width: 1280,
            height: 720,
            ..
        }
    ));
    let audio = receive_matching(&mut viewer_recv, |msg| {
        matches!(msg, ServerControlMsg::ScreenAudioFrame { sequence: 7, .. })
    })
    .await;
    assert!(matches!(
        audio,
        ServerControlMsg::ScreenAudioFrame {
            share_id: 42,
            sequence: 7,
            sample_rate: 48000,
            ..
        }
    ));
    server.stop();
}

#[tokio::test]
async fn administrators_can_persist_server_settings() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-settings-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([(
            owner.identity_id.clone(),
            ServerRole::Owner,
        )]))
        .unwrap(),
    )
    .unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_owner_endpoint, _owner_conn, mut owner_send, mut owner_recv, _) =
        connect_identity(&server, &owner).await;
    let (_guest_endpoint, _guest_conn, mut guest_send, mut guest_recv, _) =
        connect_identity(&server, &guest).await;

    net::send_control(
        &mut guest_send,
        &ClientControlMsg::UpdateServerSettings {
            name: "Denied".into(),
            max_clients: 12,
            screen_share: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        receive_matching(&mut guest_recv, |msg| matches!(
            msg,
            ServerControlMsg::Error { .. }
        ))
        .await,
        ServerControlMsg::Error { .. }
    ));

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::UpdateServerSettings {
            name: "  Test Squad  ".into(),
            max_clients: 42,
            screen_share: None,
        },
    )
    .await
    .unwrap();
    let updated = receive_matching(&mut owner_recv, |msg| {
        matches!(
            msg,
            ServerControlMsg::StateUpdated {
                server_name: Some(name),
                max_clients: Some(42),
                ..
            } if name == "Test Squad"
        )
    })
    .await;
    assert!(matches!(
        updated,
        ServerControlMsg::StateUpdated {
            max_clients: Some(42),
            ..
        }
    ));

    let saved: ServerMetaFile =
        serde_json::from_slice(&std::fs::read(dir.0.join(SERVER_INFO_FILE)).unwrap()).unwrap();
    assert_eq!(saved.name, "Test Squad");
    assert_eq!(saved.max_clients, 42);
    server.stop();
}

#[tokio::test]
async fn group_changes_fail_without_persistence() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-group-save-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([(
            owner.identity_id.clone(),
            ServerRole::Owner,
        )]))
        .unwrap(),
    )
    .unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_endpoint, _conn, mut send, mut recv, _) = connect_identity(&server, &owner).await;
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    let (_ge, _gc, _gs, _gr, guest_id) = connect_identity(&server, &guest).await;
    std::fs::create_dir(dir.0.join(GROUPS_FILE)).unwrap();
    net::send_control(
        &mut send,
        &ClientControlMsg::SaveGroup {
            group: ServerGroup {
                id: String::new(),
                name: "Not saved".into(),
                permissions: vec![GroupPermission::Chat],
            },
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut recv).await,
        ServerControlMsg::Error { .. }
    ));
    assert!(!lock_state(&server.state)
        .groups
        .groups
        .values()
        .any(|group| group.name == "Not saved"));
    lock_state(&server.state).admins_path = dir.0.join("missing").join(ADMINS_FILE);
    net::send_control(
        &mut send,
        &ClientControlMsg::SetUserRole {
            target_user_id: guest_id,
            role: ServerRole::Moderator,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut recv).await,
        ServerControlMsg::Error { .. }
    ));
    assert_eq!(lock_state(&server.state).role(guest_id), ServerRole::User);
    server.stop();
}

#[tokio::test]
async fn editing_guest_permissions_applies_immediately_and_persists() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-guest-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([(
            owner.identity_id.clone(),
            ServerRole::Owner,
        )]))
        .unwrap(),
    )
    .unwrap();
    let options = || ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    };
    let server = ServerHandle::start(options()).await.unwrap();
    let (_oe, _oc, mut owner_send, _or, _) = connect_identity(&server, &owner).await;
    let (_ge, _gc, mut guest_send, mut guest_recv, guest_id) =
        connect_identity(&server, &guest).await;
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::SaveGroup {
            group: ServerGroup {
                id: String::new(),
                name: "unauthorized".into(),
                permissions: vec![GroupPermission::ManageGroups],
            },
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SaveGroup {
            group: ServerGroup {
                id: GUEST_GROUP_ID.into(),
                name: "Guest".into(),
                permissions: vec![GroupPermission::Join],
            },
        },
    )
    .await
    .unwrap();
    receive_matching(&mut guest_recv, |msg| matches!(msg, ServerControlMsg::StateUpdated { users, .. }
        if users.iter().any(|u| u.user_id == guest_id && u.effective_permissions == vec![GroupPermission::Join]))).await;
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::SendChat {
            scope: ChatScope::Server,
            text: "denied".into(),
            image_data_url: None,
            image_name: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::Error { .. }
    ));
    server.stop();

    let server = ServerHandle::start(options()).await.unwrap();
    let (_ge, _gc, _gs, _gr, welcome) = connect_with_welcome(&server, &guest).await;
    assert!(
        matches!(welcome, ServerControlMsg::Welcome { user_id, users, .. }
        if users.iter().any(|u| u.user_id == user_id && u.groups == vec!["guest"]
            && u.effective_permissions == vec![GroupPermission::Join]))
    );
    server.stop();
}

#[tokio::test]
async fn restricted_default_channel_never_receives_unauthorized_users() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-lobby-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let guest = net::ClientIdentity::load_or_create(&dir.0.join("guest.key")).unwrap();
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&HashMap::from([(
            owner.identity_id.clone(),
            ServerRole::Owner,
        )]))
        .unwrap(),
    )
    .unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_oe, _oc, mut owner_send, mut owner_recv, _) = connect_identity(&server, &owner).await;
    let (_ge, _gc, mut guest_send, mut guest_recv, _) = connect_identity(&server, &guest).await;
    net::send_control(
        &mut guest_send,
        &ClientControlMsg::SwitchRoom {
            room_id: 3,
            password: None,
            invite_code: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut guest_recv).await,
        ServerControlMsg::JoinedRoom { room_id: 3, .. }
    ));
    for room_id in [1, 3] {
        net::send_control(
            &mut owner_send,
            &ClientControlMsg::UpdateChannel {
                room_id,
                name: format!("Room {room_id}"),
                desc: String::new(),
                password: None,
                max_users: 0,
                min_role: ServerRole::Owner,
                parent_id: None,
            },
        )
        .await
        .unwrap();
        receive_matching(&mut owner_recv, |msg| {
            matches!(msg, ServerControlMsg::StateUpdated { channels, .. }
            if channels.iter().any(|c| c.id == room_id && c.min_role == ServerRole::Owner))
        })
        .await;
    }
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Ok(msg) = net::recv_control(&mut guest_recv).await {
            assert!(!matches!(
                msg,
                ServerControlMsg::JoinedRoom { room_id: 1, .. }
            ));
        }
    })
    .await
    .expect("guest was not disconnected");

    let (_endpoint, conn, _) = net::connect_quic(server.local_addr(), None).await.unwrap();
    let (mut send, mut recv) = conn.accept_bi().await.unwrap();
    let challenge = match net::recv_control(&mut recv).await.unwrap() {
        ServerControlMsg::AuthChallenge { challenge_hex } => challenge_hex,
        other => panic!("unexpected message: {other:?}"),
    };
    net::send_control(
        &mut send,
        &ClientControlMsg::Hello {
            nick: "test".into(),
            public_key_hex: guest.public_key_hex.clone(),
            signature_hex: guest.sign_challenge(&challenge).unwrap(),
            muted: false,
            deafened: false,
            password: None,
            supports_delta: false,
            initial_room_id: None,
            initial_room_name: None,
            initial_room_password: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), net::recv_control(&mut recv))
            .await
            .unwrap()
            .unwrap(),
        ServerControlMsg::Error { .. }
    ));
    server.stop();
}

#[test]
fn effective_group_permissions_match_authorization_checks() {
    let mut groups = GroupData::default();
    groups.groups.insert(
        "member".into(),
        ServerGroup {
            id: "member".into(),
            name: "Member".into(),
            permissions: vec![GroupPermission::Kick, GroupPermission::Chat],
        },
    );
    for role in [
        ServerRole::User,
        ServerRole::Moderator,
        ServerRole::Administrator,
        ServerRole::Owner,
    ] {
        for assigned in [false, true] {
            if assigned {
                groups
                    .assignments
                    .insert("identity".into(), vec!["member".into()]);
            } else {
                groups.assignments.remove("identity");
            }
            let effective = groups.permissions_for("identity", role);
            for permission in ALL_GROUP_PERMISSIONS {
                assert_eq!(
                    groups.has_permission("identity", role, *permission),
                    effective.contains(permission)
                );
            }
        }
    }
}

#[tokio::test]
async fn owner_claim_persists_and_owner_actions_need_no_confirmation() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-owner-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let owner = net::ClientIdentity::load_or_create(&dir.0.join("owner.key")).unwrap();
    let other = net::ClientIdentity::load_or_create(&dir.0.join("other.key")).unwrap();
    let admins = HashMap::from([(owner.identity_id.clone(), ServerRole::Administrator)]);
    std::fs::write(
        dir.0.join(ADMINS_FILE),
        serde_json::to_vec(&admins).unwrap(),
    )
    .unwrap();

    let options = || ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: Some("test-owner-token".into()),
        print_stdout: false,
    };
    let server = ServerHandle::start(options()).await.unwrap();
    let (_owner_endpoint, _owner_conn, mut owner_send, mut owner_recv, owner_id) =
        connect_identity(&server, &owner).await;
    let (_other_endpoint, _other_conn, mut other_send, mut other_recv, other_id) =
        connect_identity(&server, &other).await;

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SetUserRole {
            target_user_id: other_id,
            role: ServerRole::Moderator,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut owner_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(&mut other_send, &ClientControlMsg::RotateAdminToken)
        .await
        .unwrap();
    assert!(matches!(
        next_relevant(&mut other_recv).await,
        ServerControlMsg::Error { .. }
    ));
    net::send_control(&mut other_send, &ClientControlMsg::ApplyServerUpdate)
        .await
        .unwrap();
    assert!(matches!(
        next_relevant(&mut other_recv).await,
        ServerControlMsg::Error { .. }
    ));

    net::send_control(
        &mut owner_send,
        &ClientControlMsg::ClaimAdmin {
            token: "test-owner-token".into(),
        },
    )
    .await
    .unwrap();
    wait_for_role(&server, owner_id, ServerRole::Owner).await;
    assert_eq!(
        load_admins(&dir.0.join(ADMINS_FILE)).get(&owner.identity_id),
        Some(&ServerRole::Owner)
    );
    server.stop();

    let server = ServerHandle::start(options()).await.unwrap();
    let (_owner_endpoint, _owner_conn, mut owner_send, _owner_recv, owner_id) =
        connect_identity(&server, &owner).await;
    let (_other_endpoint, _other_conn, _other_send, _other_recv, other_id) =
        connect_identity(&server, &other).await;
    wait_for_role(&server, owner_id, ServerRole::Owner).await;
    net::send_control(
        &mut owner_send,
        &ClientControlMsg::SetUserRole {
            target_user_id: other_id,
            role: ServerRole::Moderator,
        },
    )
    .await
    .unwrap();
    wait_for_role(&server, other_id, ServerRole::Moderator).await;
    net::send_control(&mut owner_send, &ClientControlMsg::RotateAdminToken)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while server.snapshot().admin_token == "test-owner-token" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("token rotation timed out");
    server.stop();
}

#[tokio::test]
async fn owner_claim_fails_when_role_cannot_be_saved() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-owner-save-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    std::fs::create_dir(dir.0.join(ADMINS_FILE)).unwrap();
    let identity = net::ClientIdentity::load_or_create(&dir.0.join("identity.key")).unwrap();
    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: Some("test-owner-token".into()),
        print_stdout: false,
    })
    .await
    .unwrap();
    let (_endpoint, _conn, mut send, mut recv, user_id) =
        connect_identity(&server, &identity).await;
    net::send_control(
        &mut send,
        &ClientControlMsg::ClaimAdmin {
            token: "test-owner-token".into(),
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut recv).await,
        ServerControlMsg::Error { .. }
    ));
    wait_for_role(&server, user_id, ServerRole::User).await;
    server.stop();
}

#[tokio::test]
async fn channel_invites_are_rejected_without_bypassing_permissions() {
    let suffix = net::hex_encode(&net::random_bytes::<8>().unwrap());
    let dir = TestDir(std::env::temp_dir().join(format!("squadtalk-invites-test-{suffix}")));
    std::fs::create_dir(&dir.0).unwrap();
    let mut channels = default_channels(&i18n::Translator::load("en", None));
    channels[2].min_role = ServerRole::Moderator;
    std::fs::write(
        dir.0.join(CHANNELS_FILE),
        serde_json::to_vec(&channels).unwrap(),
    )
    .unwrap();

    let server = ServerHandle::start(ServerOptions {
        bind_addr: "127.0.0.1:0".parse().unwrap(),
        data_dir: dir.0.clone(),
        admin_token_override: None,
        print_stdout: false,
    })
    .await
    .unwrap();
    let identity = net::ClientIdentity::load_or_create(&dir.0.join("test_identity.key")).unwrap();
    let (_endpoint, conn, _) = net::connect_quic(server.local_addr(), None).await.unwrap();
    let (mut send, mut recv) = conn.accept_bi().await.unwrap();
    let challenge = match net::recv_control(&mut recv).await.unwrap() {
        ServerControlMsg::AuthChallenge { challenge_hex } => challenge_hex,
        other => panic!("unexpected message: {other:?}"),
    };
    let signature_hex = identity.sign_challenge(&challenge).unwrap();
    net::send_control(
        &mut send,
        &ClientControlMsg::Hello {
            nick: "test".into(),
            public_key_hex: identity.public_key_hex,
            signature_hex,
            muted: false,
            deafened: false,
            password: None,
            supports_delta: false,
            initial_room_id: None,
            initial_room_name: None,
            initial_room_password: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        net::recv_control(&mut recv).await.unwrap(),
        ServerControlMsg::Welcome { .. }
    ));

    net::send_control(
        &mut send,
        &ClientControlMsg::CreateChannelInvite {
            room_id: 3,
            max_uses: 1,
            expires_in_secs: 0,
            role: ServerRole::Moderator,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut recv).await,
        ServerControlMsg::Error { .. }
    ));

    for invite_code in [Some("old-code".to_string()), None] {
        net::send_control(
            &mut send,
            &ClientControlMsg::SwitchRoom {
                room_id: 3,
                password: None,
                invite_code,
            },
        )
        .await
        .unwrap();
        assert!(matches!(
            next_relevant(&mut recv).await,
            ServerControlMsg::Error { .. }
        ));
        assert_eq!(server.snapshot().users[0].room_id, 1);
    }
    net::send_control(
        &mut send,
        &ClientControlMsg::SwitchRoom {
            room_id: 2,
            password: None,
            invite_code: None,
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        next_relevant(&mut recv).await,
        ServerControlMsg::JoinedRoom { room_id: 2, .. }
    ));
    server.stop();
}
