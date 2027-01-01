//! What a Sync Rule lets a Node send and get.

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use storage_service::ResourceOwner;
use tokio::time::sleep;

use crate::support::{Member, Resources, Services, everything, on_large_stack, owner};

const QUIET: Duration = Duration::from_secs(6);

fn rule(applications: &[&ResourceOwner], users: &[&ResourceOwner]) -> Value {
    json!({
        "applications": applications.iter().map(|owner| owner.application_id).collect::<Vec<_>>(),
        "users": users.iter().map(|owner| &owner.user_sub).collect::<Vec<_>>(),
    })
}

async fn set_rule(services: &Services, member: &Member, rule: Value) {
    let path = format!("/devices/{}/rule", member.id);
    let (status, body) = services.admin(Method::PUT, &path, rule).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

/// Keeps checking while exchanges that could break the condition have time to run.
async fn stays(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let end = Instant::now() + QUIET;
    while Instant::now() < end {
        assert!(check().await, "{what}");
        sleep(Duration::from_millis(250)).await;
    }
}

#[test]
fn a_node_without_a_rule_gets_every_resource() {
    on_large_stack(async || {
        let services = Services::start().await;
        let before = Resources::create(&services.node, owner()).await;
        before.write(&services.node, "before").await;
        let member = Member::join(&services, "Full", everything()).await;
        before.arrives(&member.node, "before").await;
        let after = Resources::create(&services.node, owner()).await;
        after.write(&services.node, "after").await;
        after.arrives(&member.node, "after").await;
        after.files_name_arrives(&member.node).await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_rule_limits_a_node_to_matching_resources() {
    on_large_stack(async || {
        let services = Services::start().await;
        let (one, other) = (owner(), owner());
        let both = Resources::create(&services.node, one.clone()).await;
        let only_application = Resources::create(
            &services.node,
            ResourceOwner {
                user_sub: other.user_sub.clone(),
                application_id: one.application_id,
            },
        )
        .await;
        let only_user = Resources::create(
            &services.node,
            ResourceOwner {
                user_sub: one.user_sub.clone(),
                application_id: other.application_id,
            },
        )
        .await;
        for resources in [&both, &only_application, &only_user] {
            resources.write(&services.node, "first").await;
        }
        let member = Member::join(&services, "Limited", rule(&[&one], &[&one])).await;
        both.arrives(&member.node, "first").await;
        let later = Resources::create(&services.node, one.clone()).await;
        later.write(&services.node, "later").await;
        later.arrives(&member.node, "later").await;
        both.write(&member.node, "from the limited").await;
        both.arrives(&services.node, "from the limited").await;
        stays("a Resource that matches only one list", async || {
            only_application.unknown_to(&member).await && only_user.unknown_to(&member).await
        })
        .await;

        set_rule(&services, &member, rule(&[&one], &[])).await;
        only_application.arrives(&member.node, "first").await;
        stays("a Resource of another Application", async || {
            only_user.unknown_to(&member).await
        })
        .await;
        set_rule(&services, &member, rule(&[], &[&one])).await;
        only_user.arrives(&member.node, "first").await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_changed_rule_applies_to_a_live_exchange() {
    on_large_stack(async || {
        let services = Services::start().await;
        let member = Member::join(&services, "Member", everything()).await;
        let kept = Resources::create(&services.node, owner()).await;
        let dropped = Resources::create(&services.node, owner()).await;
        // Both directions are live on established connections.
        for resources in [&kept, &dropped] {
            resources.write(&services.node, "to the member").await;
            resources.arrives(&member.node, "to the member").await;
            resources.write(&member.node, "from the member").await;
            resources.arrives(&services.node, "from the member").await;
        }

        set_rule(&services, &member, rule(&[&kept.owner], &[])).await;
        for resources in [&kept, &dropped] {
            resources.write(&services.node, "late to the member").await;
            resources.write(&member.node, "late from the member").await;
        }
        // The Resource inside the rule shows that the two Nodes still sync.
        kept.arrives(&member.node, "late to the member").await;
        kept.arrives(&services.node, "late from the member").await;
        stays("a write outside the new rule", async || {
            dropped.absent(&member.node, "late to the member").await
                && dropped.absent(&services.node, "late from the member").await
        })
        .await;
        assert!(
            dropped.holds(&member.node, "to the member").await,
            "a narrower rule keeps the data on the Node"
        );

        set_rule(&services, &member, everything()).await;
        dropped.arrives(&member.node, "late to the member").await;
        dropped
            .arrives(&services.node, "late from the member")
            .await;
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_node_that_lifts_its_own_rule_gets_and_changes_nothing_outside_it() {
    on_large_stack(async || {
        let services = Services::start().await;
        let shared = Resources::create(&services.node, owner()).await;
        let hidden = Resources::create(&services.node, owner()).await;
        let guessed = Resources::create(&services.node, owner()).await;
        for resources in [&shared, &hidden, &guessed] {
            resources.write(&services.node, "first").await;
        }
        let limit = rule(&[&shared.owner], &[&shared.owner]);
        let member = Member::join(&services, "Limited", limit.clone()).await;
        shared.arrives(&member.node, "first").await;

        let member = member
            .restart_with_own_rule(&services, Vec::new(), Vec::new())
            .await;
        // The Node also knows the identities of one Resource outside the rule.
        guessed.copy_to(&member.node).await;
        guessed.write(&member.node, "intruder").await;
        shared.write(&services.node, "second").await;
        shared.arrives(&member.node, "second").await;
        shared.write(&member.node, "allowed").await;
        shared.arrives(&services.node, "allowed").await;
        stays("data outside the rule", async || {
            hidden.unknown_to(&member).await
                && guessed.absent(&member.node, "first").await
                && guessed.absent(&services.node, "intruder").await
        })
        .await;
        assert_eq!(
            member.own_rule().await,
            [Vec::<String>::new(), Vec::new()],
            "the Node still ignores its rule"
        );
        assert_eq!(
            services.list().await["devices"][1]["rule"],
            limit,
            "other Nodes refuse its group change"
        );
        member.stop().await;
        services.stop().await;
    });
}

#[test]
fn a_node_applies_its_rule_when_the_other_node_ignores_it() {
    on_large_stack(async || {
        let services = Services::start().await;
        let member = Member::join(&services, "Member", everything()).await;
        let shared = Resources::create(&services.node, owner()).await;
        let outside = Resources::create(&services.node, owner()).await;
        for resources in [&shared, &outside] {
            resources.write(&services.node, "first").await;
            resources.arrives(&member.node, "first").await;
        }

        let member = member
            .restart_with_own_rule(
                &services,
                vec![shared.owner.application_id.to_string()],
                vec![shared.owner.user_sub.clone()],
            )
            .await;
        let offered = Resources::create(&services.node, owner()).await;
        offered.write(&services.node, "offered").await;
        outside.write(&services.node, "offered").await;
        outside.write(&member.node, "withheld").await;
        shared.write(&services.node, "second").await;
        shared.arrives(&member.node, "second").await;
        shared.write(&member.node, "third").await;
        shared.arrives(&services.node, "third").await;
        stays("data outside the rule", async || {
            offered.unknown_to(&member).await
                && outside.absent(&member.node, "offered").await
                && outside.absent(&services.node, "withheld").await
        })
        .await;
        assert_eq!(
            services.list().await["devices"][1]["rule"],
            everything(),
            "the other Node never learned the rule, so it did not apply it"
        );
        member.stop().await;
        services.stop().await;
    });
}
