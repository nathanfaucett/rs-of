//! Resources that are large, deleted, or in transfer when a Node stops.

use std::time::Duration;

use iroh::SecretKey;
use storage_service::ResourceOwner;
use tokio::time::{Instant, sleep};

use crate::support::{
    LargeStore, Member, Resources, Services, everything, on_large_stack, owner, text,
};

async fn resources(services: &Services, owner: ResourceOwner) -> Resources {
    let resources = Resources::create(&services.node, owner).await;
    resources.write(&services.node, "first").await;
    resources
}

#[test]
fn a_kv_store_larger_than_one_sync_session_arrives() {
    on_large_stack(async || {
        let services = Services::start().await;
        let store = LargeStore::create_kv(&services.node, owner()).await;
        let member = Member::join(&services, "Member", everything()).await;
        store.arrives(&member.node).await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_sql_store_over_its_limits_does_not_stop_other_resources() {
    on_large_stack(async || {
        let services = Services::start().await;
        let healthy = resources(&services, owner()).await;
        let store = LargeStore::create_sql(&services.node, healthy.owner.clone()).await;
        store.refuses_a_row_over_the_limit(&services.node).await;
        let member = Member::join(&services, "Member", everything()).await;
        healthy.arrives(&member.node, "first").await;
        healthy.write(&member.node, "second").await;
        healthy.arrives(&services.node, "second").await;
        store.arrives(&member.node).await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_node_that_restarts_while_it_replicates_gets_the_rest() {
    on_large_stack(async || {
        let services = Services::start().await;
        let notes = resources(&services, owner()).await;
        let store = LargeStore::create_kv(&services.node, notes.owner.clone()).await;
        let member = Member::join(&services, "Member", everything()).await;
        notes.arrives(&member.node, "first").await;
        store.starts_to_arrive(&member.node).await;
        notes.write(&member.node, "from the member").await;
        let member = member.stop_node().await;
        notes.write(&services.node, "while it was stopped").await;

        let member = member.start().await;
        assert!(
            !store.holds(&member.node).await,
            "the Node stopped after the whole store arrived"
        );
        store.arrives(&member.node).await;
        notes.arrives(&member.node, "while it was stopped").await;
        notes.arrives(&services.node, "from the member").await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_deletion_reaches_a_node_that_was_offline() {
    on_large_stack(async || {
        let services = Services::start().await;
        let member = Member::join(&services, "Member", everything()).await;
        let here = resources(&services, owner()).await;
        let there = resources(&services, owner()).await;
        let kept = resources(&services, owner()).await;
        for resources in [&here, &there, &kept] {
            resources.arrives(&member.node, "first").await;
        }

        let member = member.stop_node().await;
        here.delete(&services.node.databases, &services.node.files)
            .await;
        // The stopped Node must deliver this Tombstone from what it saved.
        let (databases, files) = member.stores();
        there.delete(&databases, &files).await;
        drop((databases, files));

        let member = member.start().await;
        here.deletion_arrives(&member.node).await;
        there.deletion_arrives(&services.node).await;
        kept.write(&services.node, "second").await;
        kept.arrives(&member.node, "second").await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_node_announces_new_resources_while_another_node_does_not_answer() {
    on_large_stack(async || {
        let services = Services::start().await;
        let full = text(&services.list().await["devices"][0]["publicKey"]);
        // Of two Nodes, the one with the smaller key starts the exchanges.
        let key = loop {
            let key = SecretKey::generate();
            if key.public().to_string() < full {
                break key;
            }
        };
        let member = Member::join_with_key(&services, "Member", everything(), key).await;
        services.stop().await;
        for _ in 0..5 {
            let created = Resources::create(&member.node, owner()).await;
            let end = Instant::now() + Duration::from_secs(5);
            while !created.announced_by(&member).await {
                assert!(Instant::now() < end, "the Node did not announce a Resource");
                sleep(Duration::from_millis(50)).await;
            }
        }
        member.stop().await;
    });
}
