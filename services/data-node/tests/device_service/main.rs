//! The Device API on a Node, and the Nodes that join through it.
#![cfg(unix)]

mod narrowing;
mod resources;
mod support;
mod sync_rules;

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use data_node::{Node, NodeGroup, device_key};
use iroh::SecretKey;
use of_model::id::Id;
use serde_json::{Value, json};
use tokio::{task::spawn_blocking, time::sleep};
use tokio_util::sync::CancellationToken;

use support::{
    Joiner, Member, Resources, Services, eventually, everything, on_large_stack, owner, text,
};

#[test]
fn a_new_node_joins_with_an_invitation_that_an_administrator_confirms() {
    on_large_stack(async || {
        let services = Services::start().await;
        let list = services.list().await;
        assert_eq!(list["devices"].as_array().expect("devices").len(), 1);
        assert_eq!(list["devices"][0]["name"], "My Node");
        assert_eq!(list["devices"][0]["servicesNode"], true);

        let (id, code) = services.invite().await;
        let other = tempfile::tempdir().expect("other machine");
        let joiner = Joiner::start(other.path(), &code, "Attic server");
        let request = services.request(&id).await;
        assert_eq!(
            request,
            json!({"publicKey": joiner.key, "name": "Attic server"})
        );
        assert_eq!(
            services.list().await["devices"]
                .as_array()
                .expect("devices")
                .len(),
            1,
            "a waiting Node is not a member"
        );

        let (status, body) = services
            .confirm(&id, &request["publicKey"], everything())
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let key = joiner.key.clone();
        let (complete, printed) = spawn_blocking(move || joiner.finish()).await.expect("join");
        assert!(complete, "{printed}");
        assert!(printed.contains("Pairing complete"), "{printed}");
        let list = services.list().await;
        assert_eq!(list["invitations"], json!([]));
        let added = &list["devices"][1];
        assert_eq!(
            *added,
            json!({"id": id, "publicKey": key, "name": "Attic server",
                "rule": everything(), "servicesNode": false, "holdsDataOutsideRule": false})
        );

        // The Node restarts with only what it saved.
        let notes = Resources::create(&services.node, owner()).await;
        notes.write(&services.node, "before").await;
        let root = other.path();
        let group = NodeGroup::open(root, device_key(root, false).expect("saved key"))
            .await
            .expect("saved group");
        let shutdown = CancellationToken::new();
        let node = Node::start(root, &group, shutdown.clone()).expect("restarted Node");
        notes.arrives(&node, "before").await;
        shutdown.cancel();
        node.shutdown().await.expect("stop Node");
        services.stop().await;
    });
}

#[test]
fn an_invitation_works_once_and_only_for_the_compared_key() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (id, code) = services.invite().await;
        let first = tempfile::tempdir().expect("first machine");
        let joiner = Joiner::start(first.path(), &code, "First");
        let request = services.request(&id).await;

        let second = tempfile::tempdir().expect("second machine");
        let reused = Joiner::start(second.path(), &code, "Second");
        let (complete, printed) = spawn_blocking(move || reused.finish()).await.expect("join");
        assert!(!complete);
        assert!(
            printed.contains("Invitation is no longer available"),
            "{printed}"
        );

        let other = json!(SecretKey::generate().public().to_string());
        let (status, _) = services.confirm(&id, &other, everything()).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a different key");

        // Removing an open invitation rejects the Node that waits on it.
        let (status, _) = services
            .admin(Method::DELETE, &format!("/devices/{id}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        let (complete, printed) = spawn_blocking(move || joiner.finish()).await.expect("join");
        assert!(!complete);
        assert!(printed.contains("Pairing rejected"), "{printed}");
        assert!(!first.path().join("group.redb").exists());
        let (status, _) = services
            .confirm(&id, &request["publicKey"], everything())
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "a rejected Node");
        let list = services.list().await;
        assert_eq!(list["devices"].as_array().expect("devices").len(), 1);
        assert_eq!(list["invitations"], json!([]));
        services.stop().await;
    });
}

#[test]
fn a_node_that_leaves_before_it_saved_the_group_is_not_a_member() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (id, code) = services.invite().await;
        let other = tempfile::tempdir().expect("other machine");
        let mut joiner = Joiner::start(other.path(), &code, "Gone");
        let request = services.request(&id).await;
        joiner.child.kill().expect("stop join");
        joiner.child.wait().expect("stopped");
        let (status, _) = services
            .confirm(&id, &request["publicKey"], everything())
            .await;
        assert!(
            [StatusCode::CONFLICT, StatusCode::NOT_FOUND].contains(&status),
            "{status}"
        );
        assert_eq!(
            services.list().await["devices"]
                .as_array()
                .expect("devices")
                .len(),
            1
        );
        services.stop().await;
    });
}

#[test]
fn removing_a_connected_node_stops_its_live_sync() {
    on_large_stack(async || {
        let services = Services::start().await;
        let removed = Member::join(&services, "Removed", everything()).await;
        let kept = Member::join(&services, "Kept", everything()).await;
        let notes = Resources::create(&services.node, owner()).await;
        notes.write(&services.node, "first").await;
        notes.arrives(&removed.node, "first").await;
        notes.arrives(&kept.node, "first").await;
        // Both directions are live on established connections.
        notes.write(&removed.node, "from the member").await;
        notes.arrives(&services.node, "from the member").await;
        notes.write(&services.node, "live").await;
        notes.arrives(&removed.node, "live").await;

        let (status, body) = services
            .admin(
                Method::DELETE,
                &format!("/devices/{}", removed.id),
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");

        notes.write(&services.node, "after removal").await;
        notes.write(&removed.node, "from the removed").await;
        // The other member shows that sync still works after the removal.
        notes.arrives(&kept.node, "after removal").await;
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            assert!(notes.absent(&removed.node, "after removal").await);
            assert!(notes.absent(&services.node, "from the removed").await);
            assert!(notes.absent(&kept.node, "from the removed").await);
            sleep(Duration::from_millis(250)).await;
        }
        assert!(
            notes.holds(&removed.node, "live").await,
            "a removed Node keeps its data"
        );
        let list = services.list().await;
        let names = list["devices"]
            .as_array()
            .expect("devices")
            .iter()
            .map(|device| text(&device["name"]))
            .collect::<Vec<_>>();
        assert_eq!(names, ["My Node", "Kept"]);
        eventually("the other member did not learn the removal", async || {
            !kept
                .group
                .members()
                .await
                .iter()
                .any(|member| member.id == removed.id)
        })
        .await;
        removed.stop().await;
        kept.stop().await;
        services.stop().await;
    });
}

#[test]
fn names_and_rules_reach_the_other_node() {
    on_large_stack(async || {
        let services = Services::start().await;
        let member = Member::join(&services, "Old name", everything()).await;
        let path = format!("/devices/{}", member.id);
        let (status, body) = services
            .admin(Method::PATCH, &path, json!({"name": " New name "}))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        let application = Id::now_v7().to_string();
        let user = Id::now_v7().to_string();
        let rule = json!({"applications": [application], "users": [user]});
        let (status, body) = services
            .admin(Method::PUT, &format!("{path}/rule"), rule.clone())
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        assert_eq!(services.list().await["devices"][1]["rule"], rule);
        eventually("the change did not reach the Node", async || {
            member.group.members().await.iter().any(|known| {
                known.id == member.id
                    && known.name == "New name"
                    && known.applications == [application.clone()]
                    && known.users == [user.clone()]
            })
        })
        .await;
        // A Node with a rule still learns later changes.
        let (status, body) = services
            .admin(Method::PATCH, &path, json!({"name": "Renamed"}))
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
        eventually("the limited Node did not learn its name", async || {
            let members = member.group.members().await;
            members.iter().any(|known| known.name == "Renamed")
        })
        .await;

        for (path, body) in [
            (path.clone(), json!({"name": "  "})),
            (path.clone(), json!({"name": "x".repeat(513)})),
            (
                format!("{path}/rule"),
                json!({"applications": [application, application], "users": []}),
            ),
        ] {
            let method = if path.ends_with("/rule") {
                Method::PUT
            } else {
                Method::PATCH
            };
            let (status, _) = services.admin(method, &path, body.clone()).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        }
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn the_services_node_cannot_be_limited_or_removed() {
    on_large_stack(async || {
        let services = Services::start().await;
        let id = text(&services.list().await["devices"][0]["id"]);
        let limited = json!({"applications": [Id::now_v7()], "users": []});
        let (status, _) = services
            .admin(Method::PUT, &format!("/devices/{id}/rule"), limited)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = services
            .admin(Method::DELETE, &format!("/devices/{id}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(services.list().await["devices"][0]["rule"], everything());
        let unknown = Id::now_v7();
        for (method, path, body) in [
            (Method::DELETE, format!("/devices/{unknown}"), Value::Null),
            (
                Method::PATCH,
                format!("/devices/{unknown}"),
                json!({"name": "Name"}),
            ),
            (
                Method::PUT,
                format!("/devices/{unknown}/rule"),
                everything(),
            ),
        ] {
            let (status, _) = services.admin(method, &path, body).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        services.stop().await;
    });
}

#[test]
fn each_operation_needs_its_own_permission() {
    on_large_stack(async || {
        let services = Services::start().await;
        let id = Id::now_v7();
        let key = SecretKey::generate().public().to_string();
        let operations = [
            (
                "management.devices.read",
                Method::GET,
                "/devices".to_owned(),
                Value::Null,
                StatusCode::OK,
            ),
            (
                "management.devices.enroll",
                Method::POST,
                "/devices".to_owned(),
                Value::Null,
                StatusCode::OK,
            ),
            (
                "management.devices.enroll",
                Method::POST,
                format!("/devices/{id}/confirm"),
                json!({"publicKey": key, "rule": everything()}),
                StatusCode::NOT_FOUND,
            ),
            (
                "management.devices.rename",
                Method::PATCH,
                format!("/devices/{id}"),
                json!({"name": "Name"}),
                StatusCode::NOT_FOUND,
            ),
            (
                "management.devices.set_rule",
                Method::PUT,
                format!("/devices/{id}/rule"),
                everything(),
                StatusCode::NOT_FOUND,
            ),
            (
                "management.devices.revoke",
                Method::DELETE,
                format!("/devices/{id}"),
                Value::Null,
                StatusCode::NOT_FOUND,
            ),
        ];
        let mut granted: Vec<&str> = operations.iter().map(|operation| operation.0).collect();
        granted.dedup();
        for permission in granted {
            let user = services.user_with(permission).await;
            for (needed, method, path, body, allowed) in &operations {
                let (status, response) = services
                    .call(&user, method.clone(), path, body.clone())
                    .await;
                let expected = if *needed == permission {
                    *allowed
                } else {
                    StatusCode::FORBIDDEN
                };
                assert_eq!(
                    status, expected,
                    "{permission} on {method} {path}: {response}"
                );
            }
        }
        let administrator = services.administrator.replace("user:", "other-audience:");
        for token in [
            "unknown",
            administrator.as_str(),
            "storage:management.device.list",
        ] {
            for (_, method, path, body, _) in &operations[1..] {
                let (status, _) = services
                    .call(token, method.clone(), path, body.clone())
                    .await;
                assert_eq!(
                    status,
                    StatusCode::UNAUTHORIZED,
                    "{token} on {method} {path}"
                );
            }
        }
        services.stop().await;
    });
}

#[test]
fn storage_reads_the_nodes_but_not_the_open_invitations() {
    on_large_stack(async || {
        let services = Services::start().await;
        services.invite().await;
        let administrator = services.administrator.replace("user:", "other-audience:");
        let (status, list) = services
            .call(
                "storage:management.device.list",
                Method::GET,
                "/devices",
                Value::Null,
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(list["devices"].as_array().expect("devices").len(), 1);
        assert_eq!(list["invitations"], json!([]));
        for token in ["storage:other", "unknown", administrator.as_str()] {
            let (status, _) = services
                .call(token, Method::GET, "/devices", Value::Null)
                .await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{token}");
        }
        services.stop().await;
    });
}

#[test]
fn a_node_holds_at_most_eight_open_invitations() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (first, _) = services.invite().await;
        for _ in 1..8 {
            services.invite().await;
        }
        let (status, _) = services.admin(Method::POST, "/devices", Value::Null).await;
        assert_eq!(status, StatusCode::CONFLICT);
        let (status, _) = services
            .admin(Method::DELETE, &format!("/devices/{first}"), Value::Null)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        services.invite().await;
        services.stop().await;
    });
}
