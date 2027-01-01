//! What a Node does with data that its new Sync Rule does not include.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use file_system::Residency;
use serde_json::{Value, json};
use tokio::time::sleep;

use crate::support::{
    Member, Resources, Services, eventually, everything, on_large_stack, owner, rule, set_rule,
    stays,
};

async fn resources(services: &Services) -> Resources {
    let resources = Resources::create(&services.node, owner()).await;
    resources.write(&services.node, "first").await;
    resources
}

async fn warning_clears(services: &Services, member: &str) {
    eventually("the warning stays", async || {
        services.holds_data_outside_rule(member).await == json!(false)
    })
    .await;
}

#[test]
fn a_narrowed_node_frees_data_that_a_full_node_holds() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (kept, dropped) = (resources(&services).await, resources(&services).await);
        let member = Member::join(&services, "Member", everything()).await;
        for resources in [&kept, &dropped] {
            resources.arrives(&member.node, "first").await;
            resources.write(&member.node, "from the member").await;
            resources.arrives(&services.node, "from the member").await;
        }

        set_rule(&services, &member.id, rule(&[&kept.owner], &[])).await;
        // The full Node can be ahead of the copy that it confirms.
        dropped.write(&services.node, "later").await;
        dropped.freed(&member).await;
        warning_clears(&services, &member.id).await;
        assert!(kept.holds(&member.node, "from the member").await);
        assert_eq!(dropped.deleted_on(&services.node).await, [false; 3]);
        for entry in ["first", "from the member", "later"] {
            assert!(dropped.holds(&services.node, entry).await, "{entry}");
        }

        set_rule(&services, &member.id, everything()).await;
        for entry in ["first", "from the member", "later"] {
            dropped.arrives(&member.node, entry).await;
        }
        dropped.write(&member.node, "again").await;
        dropped.arrives(&services.node, "again").await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_write_that_no_other_node_holds_stays_until_it_syncs() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (kept, dropped) = (resources(&services).await, resources(&services).await);
        let member = Member::join(&services, "Member", everything()).await;
        for resources in [&kept, &dropped] {
            resources.arrives(&member.node, "first").await;
        }
        let member = member.stop_node().await;
        let (databases, files) = member.stores();
        let written = dropped.write_in(&databases, &files, "only here").await;
        written.expect("write");
        drop((databases, files));
        let narrow = rule(&[&kept.owner], &[]);
        set_rule(&services, &member.id, narrow.clone()).await;
        assert_eq!(
            services.holds_data_outside_rule(&member.id).await,
            Value::Null,
            "the Node did not apply this rule yet"
        );

        let member = member.start().await;
        eventually("no warning", async || {
            services.holds_data_outside_rule(&member.id).await == json!(true)
        })
        .await;
        stays("a write that only this Node holds", async || {
            dropped.holds(&member.node, "only here").await
                && services.holds_data_outside_rule(&member.id).await == json!(true)
        })
        .await;

        set_rule(&services, &member.id, everything()).await;
        dropped.arrives(&services.node, "only here").await;
        set_rule(&services, &member.id, narrow).await;
        dropped.freed(&member).await;
        warning_clears(&services, &member.id).await;
        assert!(dropped.holds(&services.node, "only here").await);
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_passthrough_copy_does_not_confirm_files() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (kept, dropped) = (resources(&services).await, resources(&services).await);
        let member = Member::join(&services, "Member", everything()).await;
        for resources in [&kept, &dropped] {
            resources.arrives(&member.node, "first").await;
        }
        let passthrough = dropped.set_residency(&services.node, Residency::Passthrough);
        passthrough.await.expect("Passthrough");
        let narrow = rule(&[&kept.owner], &[]);
        set_rule(&services, &member.id, narrow.clone()).await;
        eventually("the databases stay", async || {
            dropped.on_disk(member.directory.path()) == [false, false, true]
        })
        .await;
        stays("the only file content", async || {
            dropped.held(&member.node, "first").await == [false, false, true]
                && services.holds_data_outside_rule(&member.id).await == json!(true)
        })
        .await;

        // The full Node can fetch the content again only while the rule permits it.
        set_rule(&services, &member.id, everything()).await;
        eventually("the content did not come back", async || {
            let full = dropped.set_residency(&services.node, Residency::Full);
            full.await.is_ok()
        })
        .await;
        set_rule(&services, &member.id, narrow).await;
        dropped.freed(&member).await;
        assert!(dropped.holds(&services.node, "first").await);
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_write_that_succeeds_while_a_node_frees_data_is_not_lost() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (kept, dropped) = (resources(&services).await, resources(&services).await);
        let member = Member::join(&services, "Member", everything()).await;
        for resources in [&kept, &dropped] {
            resources.arrives(&member.node, "first").await;
        }
        let dropped = Arc::new(dropped);
        let narrowed = Arc::new(AtomicBool::new(false));
        let writer = tokio::spawn({
            let (dropped, narrowed) = (Arc::clone(&dropped), Arc::clone(&narrowed));
            let (databases, files) = (
                Arc::clone(&member.node.databases),
                Arc::clone(&member.node.files),
            );
            async move {
                let mut written = Vec::new();
                let mut after = 0;
                while after < 40 {
                    let entry = format!("entry {}", written.len());
                    if dropped.write_in(&databases, &files, &entry).await.is_err() {
                        break;
                    }
                    written.push(entry);
                    after += usize::from(narrowed.load(Ordering::Relaxed));
                    sleep(Duration::from_millis(25)).await;
                }
                written
            }
        });
        sleep(Duration::from_secs(1)).await;
        set_rule(&services, &member.id, rule(&[&kept.owner], &[])).await;
        narrowed.store(true, Ordering::Relaxed);
        let written = writer.await.expect("writer");
        assert!(!written.is_empty());
        sleep(Duration::from_secs(5)).await;
        for entry in &written {
            let here = dropped.held(&member.node, entry).await;
            let there = dropped.held(&services.node, entry).await;
            for (store, (here, there)) in here.into_iter().zip(there).enumerate() {
                assert!(here || there, "store {store} lost {entry}");
            }
        }
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_node_that_stopped_while_it_freed_data_continues_without_another_node() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (kept, dropped) = (resources(&services).await, resources(&services).await);
        let member = Member::join(&services, "Member", everything()).await;
        for resources in [&kept, &dropped] {
            resources.arrives(&member.node, "first").await;
        }
        let member = member.stop_node().await;
        let (databases, files) = member.stores();
        dropped.retire(&databases, &files).await;
        drop((databases, files));
        assert_eq!(dropped.on_disk(member.directory.path()), [true; 3]);
        services.stop().await;

        let member = member.start().await;
        dropped.freed(&member).await;
        assert!(kept.holds(&member.node, "first").await);
        member.stop().await;
    });
}

#[test]
fn a_deleted_resource_is_freed_when_both_nodes_know_the_deletion() {
    on_large_stack(async || {
        let services = Services::start().await;
        let kept = resources(&services).await;
        let deleted_there = resources(&services).await;
        let deleted_here = resources(&services).await;
        let member = Member::join(&services, "Member", everything()).await;
        for resources in [&kept, &deleted_there, &deleted_here] {
            resources.arrives(&member.node, "first").await;
        }
        let member = member.stop_node().await;
        deleted_there
            .delete(&services.node.databases, &services.node.files)
            .await;
        let (databases, files) = member.stores();
        deleted_here.delete(&databases, &files).await;
        drop((databases, files));
        set_rule(&services, &member.id, rule(&[&kept.owner], &[])).await;

        let member = member.start().await;
        deleted_there.freed(&member).await;
        stays("a deletion that only this Node knows", async || {
            deleted_here.on_disk(member.directory.path()) == [true; 3]
        })
        .await;
        assert_eq!(deleted_here.deleted_on(&services.node).await, [false; 3]);

        set_rule(&services, &member.id, everything()).await;
        deleted_here.deletion_arrives(&services.node).await;
        set_rule(&services, &member.id, rule(&[&kept.owner], &[])).await;
        eventually("the deleted data stays", async || {
            deleted_here.on_disk(member.directory.path()) == [false; 3]
        })
        .await;
        assert_eq!(deleted_here.deleted_on(&member.node).await, [true; 3]);
        warning_clears(&services, &member.id).await;
        member.stop().await;
        services.stop().await;
    });
}
