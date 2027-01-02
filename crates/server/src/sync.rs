//! Sends state changes to clients. Changes are collected for a short moment and
//! each client receives only what differs from what it already has; sending the
//! full state on every change grows quadratically with the number of users.

use super::*;

/// Latest state clients can see, with the revision at which each item changed.
#[derive(Default)]
pub(super) struct Published {
    revision: u64,
    users: BTreeMap<u32, (u64, UserInfo)>,
    channels: (u64, Vec<ChannelInfo>),
    groups: (u64, Vec<ServerGroup>),
}

/// Revisions one client has already received.
#[derive(Default)]
pub(super) struct SentView {
    users: HashMap<u32, u64>,
    channels: u64,
    groups: u64,
}

struct Changes {
    users: Vec<UserInfo>,
    removed_user_ids: Vec<u32>,
    channels: bool,
    groups: bool,
}

/// Effective permissions are only needed by their owner.
fn info_for(viewer_id: u32, info: &UserInfo) -> UserInfo {
    let mut info = info.clone();
    if info.user_id != viewer_id {
        info.effective_permissions.clear();
    }
    info
}

impl ServerState {
    fn refresh_published(&mut self) {
        let published = &mut self.published;
        published
            .users
            .retain(|id, _| self.clients.contains_key(id));
        for client in self.clients.values() {
            let mut info = client.to_info();
            info.groups = self.groups.groups_for(&client.identity_id, client.role);
            info.effective_permissions = self
                .groups
                .permissions_for(&client.identity_id, client.role)
                .into_iter()
                .collect();
            info.effective_permissions.sort();
            if published
                .users
                .get(&client.user_id)
                .is_none_or(|(_, old)| *old != info)
            {
                published.revision += 1;
                published
                    .users
                    .insert(client.user_id, (published.revision, info));
            }
        }
        let channels: Vec<ChannelInfo> =
            self.channels.values().map(ChannelRecord::to_info).collect();
        if published.channels.1 != channels {
            published.revision += 1;
            published.channels = (published.revision, channels);
        }
        let groups: Vec<ServerGroup> = self.groups.groups.values().cloned().collect();
        if published.groups.1 != groups {
            published.revision += 1;
            published.groups = (published.revision, groups);
        }
    }

    fn visible_rooms(&self, viewer: &ClientHandle) -> HashSet<u16> {
        self.channels
            .keys()
            .copied()
            .filter(|room| self.can_view_channel_members(viewer, *room))
            .collect()
    }

    /// Marks everything visible as sent and returns what was not sent before.
    fn take_changes(
        published: &Published,
        viewer_id: u32,
        rooms: &HashSet<u16>,
        view: &mut SentView,
    ) -> Changes {
        let visible = |info: &UserInfo| info.user_id == viewer_id || rooms.contains(&info.room_id);
        let mut removed_user_ids = Vec::new();
        view.users.retain(|id, _| {
            let keep = published
                .users
                .get(id)
                .is_some_and(|(_, info)| visible(info));
            if !keep {
                removed_user_ids.push(*id);
            }
            keep
        });
        let mut users = Vec::new();
        for (id, (revision, info)) in &published.users {
            if visible(info) && view.users.insert(*id, *revision) != Some(*revision) {
                users.push(info_for(viewer_id, info));
            }
        }
        let channels =
            std::mem::replace(&mut view.channels, published.channels.0) != published.channels.0;
        let groups = std::mem::replace(&mut view.groups, published.groups.0) != published.groups.0;
        Changes {
            users,
            removed_user_ids,
            channels,
            groups,
        }
    }

    /// Full state for a new client, as sent in its `Welcome`.
    pub(super) fn first_view(
        &mut self,
        user_id: u32,
    ) -> (Vec<ChannelInfo>, Vec<UserInfo>, Vec<ServerGroup>) {
        self.refresh_published();
        let rooms = self
            .clients
            .get(&user_id)
            .map(|viewer| self.visible_rooms(viewer))
            .unwrap_or_default();
        let mut users = Vec::new();
        if let Some(viewer) = self.clients.get_mut(&user_id) {
            users = Self::take_changes(&self.published, user_id, &rooms, &mut viewer.view).users;
        }
        (
            self.published.channels.1.clone(),
            users,
            self.published.groups.1.clone(),
        )
    }

    pub(super) fn publish_state(&mut self) {
        self.refresh_published();
        let viewers: Vec<(u32, HashSet<u16>)> = self
            .clients
            .values()
            .map(|viewer| (viewer.user_id, self.visible_rooms(viewer)))
            .collect();
        let published = &self.published;
        for (viewer_id, rooms) in viewers {
            let Some(viewer) = self.clients.get_mut(&viewer_id) else {
                continue;
            };
            let changes = Self::take_changes(published, viewer_id, &rooms, &mut viewer.view);
            if changes.users.is_empty()
                && changes.removed_user_ids.is_empty()
                && !changes.channels
                && !changes.groups
            {
                continue;
            }
            let message = if viewer.supports_delta {
                ServerControlMsg::StateDelta {
                    users: changes.users,
                    removed_user_ids: changes.removed_user_ids,
                    channels: changes.channels.then(|| published.channels.1.clone()),
                    groups: changes.groups.then(|| published.groups.1.clone()),
                }
            } else {
                ServerControlMsg::StateUpdated {
                    channels: published.channels.1.clone(),
                    users: published
                        .users
                        .values()
                        .filter(|(_, info)| {
                            info.user_id == viewer_id || rooms.contains(&info.room_id)
                        })
                        .map(|(_, info)| info_for(viewer_id, info))
                        .collect(),
                    groups: published.groups.1.clone(),
                    server_name: None,
                    max_clients: None,
                    screen_share: None,
                }
            };
            viewer.send_or_drop(message);
        }
    }

    pub(super) fn publish_server_settings(&mut self) {
        self.refresh_published();
        let server_name = self.server_name.clone();
        let max_clients = self.client_limit() as u32;
        let viewers: Vec<(u32, HashSet<u16>)> = self
            .clients
            .values()
            .map(|viewer| (viewer.user_id, self.visible_rooms(viewer)))
            .collect();
        for (viewer_id, rooms) in viewers {
            let Some(viewer) = self.clients.get_mut(&viewer_id) else {
                continue;
            };
            viewer.send_or_drop(ServerControlMsg::StateUpdated {
                channels: self.published.channels.1.clone(),
                users: self
                    .published
                    .users
                    .values()
                    .filter(|(_, info)| info.user_id == viewer_id || rooms.contains(&info.room_id))
                    .map(|(_, info)| info_for(viewer_id, info))
                    .collect(),
                groups: self.published.groups.1.clone(),
                server_name: Some(server_name.clone()),
                max_clients: Some(max_clients),
                screen_share: Some(self.screen_share),
            });
        }
    }
}

/// Publishes pending changes. The pause grows with the server size, so a burst
/// of joins costs a few updates per second instead of one per join.
pub(super) async fn run_publisher(state: Arc<Mutex<ServerState>>, changed: Arc<Notify>) {
    loop {
        changed.notified().await;
        let clients = lock_state(&state).clients.len() as u64;
        tokio::time::sleep(Duration::from_millis(clients / 2)).await;
        lock_state(&state).publish_state();
    }
}
