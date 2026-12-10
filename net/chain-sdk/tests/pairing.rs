use std::collections::BTreeSet;
use std::time::Duration;

use of_chain_sdk::{ChainPeer, EndpointKey, PairingInvitation, Uuid};
use serde_json::Value;

#[test]
fn invitation_is_public_only_fresh_and_scoped_to_the_receiving_peer() {
    let chain = Uuid::new_v4();
    let inviter = peer(chain, "example/vault");
    let invite = || {
        inviter
            .invite(
                Some("https://rendezvous.example/chain"),
                Duration::from_secs(300),
            )
            .expect("create invitation")
            .encode()
            .expect("encode invitation")
    };
    let first = invite();
    let second = invite();
    let mut public: Value = serde_json::from_str(&first).expect("public JSON");
    let repeat: Value = serde_json::from_str(&second).expect("second public JSON");
    let fields: BTreeSet<_> = public
        .as_object()
        .expect("invitation object")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        fields,
        BTreeSet::from([
            "version",
            "chain",
            "protocol",
            "rendezvous",
            "inviter",
            "expires_at",
            "nonce"
        ])
    );
    assert_eq!(public["inviter"], serde_json::json!(inviter.public_key()));
    assert_ne!(public["nonce"], repeat["nonce"]);
    assert!(!format!("{:?}", EndpointKey::generate().expect("private key")).contains("SigningKey"));
    inviter
        .invite(
            Some("https://rendezvous.example/?secret=not-public"),
            Duration::from_secs(300),
        )
        .expect_err("reject credentials in public rendezvous URL");

    let invitation = PairingInvitation::decode(&first).expect("read invitation without approving");
    assert!(
        peer(Uuid::new_v4(), "example/vault")
            .approve_invitation(&invitation)
            .is_err()
    );
    assert!(
        peer(chain, "other/vault")
            .approve_invitation(&invitation)
            .is_err()
    );
    peer(chain, "example/vault")
        .approve_invitation(&invitation)
        .expect("explicit local approval");
    public["expires_at"] = 0.into();
    PairingInvitation::decode(&public.to_string()).expect_err("reject expired invitations");
}

fn peer(chain: Uuid, protocol: &str) -> ChainPeer {
    ChainPeer::new(
        chain,
        protocol,
        EndpointKey::generate().expect("endpoint key"),
    )
    .expect("peer")
}
