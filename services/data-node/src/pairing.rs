use std::{
    collections::BTreeMap,
    io,
    net::SocketAddr,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use db::{
    DatabaseTransport,
    device_group::{Device, Group},
};
use iroh::{EndpointId, SecretKey};
use iroh_chain::{DATA_ALPN, PairingOffer, Server};
use ofdb_sql::{Database, SessionConfig, SyncRole, SyncTransport};
use serde::{Deserialize, Serialize};
use tokio::{sync::oneshot, time::timeout};
use uuid::Uuid;

use crate::node_group::{GROUP_FILE, GROUP_STREAM, NodeEndpoint, TIMEOUT, endpoint_addr};

const LIFETIME: Duration = Duration::from_mins(5);
const MAX_INVITATIONS: usize = 8;
const MAX_NAME: usize = 80;
const MAX_ADDRESSES: usize = 16;
const ACCEPTED: &[u8] = b"accepted";

/// The address and one-time secret that a person carries to the new Node.
#[derive(Deserialize, Serialize)]
struct Ticket {
    endpoint: EndpointId,
    addresses: Vec<SocketAddr>,
    secret: [u8; 32],
}

#[derive(Deserialize, Serialize)]
struct Request {
    secret: [u8; 32],
    name: String,
    addresses: Vec<SocketAddr>,
}

/// A new invitation. The code is shown once.
#[derive(Deserialize, Serialize)]
pub struct Invite {
    pub id: String,
    pub code: String,
    pub expires_at: SystemTime,
}

/// An open invitation, and the Node that used it.
#[derive(Deserialize, Serialize)]
pub struct PendingInvite {
    pub id: String,
    pub expires_at: SystemTime,
    pub request: Option<(EndpointId, String)>,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum PairingError {
    NotFound,
    /// The key that asks to join is already a member.
    AlreadyMember,
    /// The change would limit or remove the Node that the services use.
    ServicesNode,
    TooManyInvitations,
    /// The new Node disconnected or did not save the group, so it was not added.
    Incomplete,
    Storage(String),
    /// The Node could not be reached.
    Unavailable(String),
}

pub struct JoinRequest {
    pub offer: PairingOffer,
    pub name: String,
    pub addresses: Vec<SocketAddr>,
}

struct Invitation {
    secret: [u8; 32],
    deadline: Instant,
    expires_at: SystemTime,
    request: Option<JoinRequest>,
}

#[derive(Default)]
struct Exchanges {
    invitations: BTreeMap<String, Invitation>,
    joining: BTreeMap<EndpointId, oneshot::Sender<()>>,
}

/// Pairing exchanges of the inviting Node. A restart cancels them.
#[derive(Default)]
pub struct Pairing(Mutex<Exchanges>);

impl Pairing {
    fn open(&self, server: &Server) -> std::sync::MutexGuard<'_, Exchanges> {
        let mut exchanges = self.0.lock().expect("pairing lock is unpoisoned");
        let now = Instant::now();
        exchanges.invitations.retain(|_, invitation| {
            invitation.deadline > now
                && !invitation
                    .request
                    .as_ref()
                    .is_some_and(|request| request.offer.is_closed())
        });
        if exchanges.invitations.is_empty() && server.pairing_enabled() {
            server.set_pairing_enabled(false);
        }
        exchanges
    }

    pub fn invite(&self, server: &Server) -> Result<Invite, PairingError> {
        let addresses = server.endpoint().addr().ip_addrs().copied().collect();
        let mut exchanges = self.open(server);
        if exchanges.invitations.len() >= MAX_INVITATIONS {
            return Err(PairingError::TooManyInvitations);
        }
        let ticket = Ticket {
            endpoint: server.endpoint().id(),
            addresses,
            // Only a source of 32 random bytes.
            secret: SecretKey::generate().to_bytes(),
        };
        let bytes = postcard::to_allocvec(&ticket)
            .map_err(|error| PairingError::Storage(error.to_string()))?;
        let id = Uuid::now_v7().to_string();
        let expires_at = SystemTime::now() + LIFETIME;
        exchanges.invitations.insert(
            id.clone(),
            Invitation {
                secret: ticket.secret,
                deadline: Instant::now() + LIFETIME,
                expires_at,
                request: None,
            },
        );
        drop(exchanges);
        server.set_pairing_enabled_for(LIFETIME);
        Ok(Invite {
            id,
            code: URL_SAFE_NO_PAD.encode(bytes),
            expires_at,
        })
    }

    pub fn pending(&self, server: &Server) -> Vec<PendingInvite> {
        self.open(server)
            .invitations
            .iter()
            .map(|(id, invitation)| PendingInvite {
                id: id.clone(),
                expires_at: invitation.expires_at,
                request: invitation
                    .request
                    .as_ref()
                    .map(|request| (request.offer.remote_id, request.name.clone())),
            })
            .collect()
    }

    /// Claims an invitation. A wrong or used secret gets no answer but a closed connection.
    pub fn receive(&self, server: &Server, offer: PairingOffer) {
        let Ok(mut request) = postcard::from_bytes::<Request>(&offer.payload) else {
            return;
        };
        let mut exchanges = self.open(server);
        let Some(invitation) = exchanges
            .invitations
            .values_mut()
            .find(|invitation| invitation.secret == request.secret && invitation.request.is_none())
        else {
            return;
        };
        request.addresses.truncate(MAX_ADDRESSES);
        invitation.request = Some(JoinRequest {
            offer,
            name: clean_name(&request.name),
            addresses: request.addresses,
        });
        drop(exchanges);
    }

    pub fn take(
        &self,
        server: &Server,
        id: &str,
        public_key: &str,
    ) -> Result<JoinRequest, PairingError> {
        let mut exchanges = self.open(server);
        let matches = exchanges.invitations.get(id).is_some_and(|invitation| {
            invitation
                .request
                .as_ref()
                .is_some_and(|request| request.offer.remote_id.to_string() == public_key)
        });
        if !matches {
            return Err(PairingError::NotFound);
        }
        exchanges
            .invitations
            .remove(id)
            .and_then(|invitation| invitation.request)
            .ok_or(PairingError::NotFound)
    }

    /// Tells the new Node to restore the group. Returns whether it saved the group.
    pub async fn finish(&self, request: &JoinRequest) -> bool {
        let peer = request.offer.remote_id;
        let (sender, joined) = oneshot::channel();
        self.0
            .lock()
            .expect("pairing lock is unpoisoned")
            .joining
            .insert(peer, sender);
        let restored = async {
            request.offer.reply(ACCEPTED).await?;
            joined.await.map_err(io::Error::other)
        };
        let done = matches!(timeout(TIMEOUT, restored).await, Ok(Ok(())));
        self.0
            .lock()
            .expect("pairing lock is unpoisoned")
            .joining
            .remove(&peer);
        done
    }

    pub fn joined(&self, peer: EndpointId) {
        let sender = self
            .0
            .lock()
            .expect("pairing lock is unpoisoned")
            .joining
            .remove(&peer);
        if let Some(sender) = sender {
            let _ = sender.send(());
        }
    }

    /// Withdraws an invitation. An empty reply tells a waiting Node that it was rejected.
    pub async fn reject(&self, server: &Server, id: &str) -> bool {
        let Some(invitation) = self.open(server).invitations.remove(id) else {
            return false;
        };
        if let Some(request) = invitation.request {
            let _ = request.offer.reply(&[]).await;
            let _ = timeout(Duration::from_secs(1), request.offer.closed()).await;
        }
        true
    }
}

fn clean_name(name: &str) -> String {
    let name = name
        .chars()
        .filter(|character| !character.is_control() && !is_bidi_control(*character))
        .take(MAX_NAME)
        .collect::<String>();
    match name.trim() {
        "" => "Unnamed device".to_owned(),
        name => name.to_owned(),
    }
}

const fn is_bidi_control(character: char) -> bool {
    matches!(character, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Joins the group of the Node that made an invitation. A person must confirm the key there.
///
/// # Errors
/// Returns an error for an invalid, expired or rejected invitation. Nothing is joined then.
pub async fn join(root: &Path, key: SecretKey, code: &str, name: &str) -> io::Result<()> {
    if root.join(GROUP_FILE).try_exists()? {
        return Err(io::Error::other("this Node already belongs to a group"));
    }
    let local = key.public();
    let ticket: Ticket = URL_SAFE_NO_PAD
        .decode(code.trim())
        .ok()
        .and_then(|bytes| postcard::from_bytes(&bytes).ok())
        .ok_or_else(|| io::Error::other("Invalid pairing invitation"))?;
    let mut endpoint = NodeEndpoint::bind(root, key).await?;
    endpoint.trust(ticket.endpoint, ticket.addresses.clone())?;
    let server = endpoint.server.clone();
    let result = async {
        let request = postcard::to_allocvec(&Request {
            secret: ticket.secret,
            name: name.to_owned(),
            addresses: server.endpoint().addr().ip_addrs().copied().collect(),
        })
        .map_err(io::Error::other)?;
        let target = endpoint_addr(ticket.endpoint, &ticket.addresses);
        let reply = timeout(LIFETIME, server.send_pairing_offer(target, &request))
            .await
            .map_err(|_elapsed| io::Error::other("Invitation expired. Create a new invitation."))?
            .map_err(|_error| io::Error::other("Invitation is no longer available"))?;
        if reply != ACCEPTED {
            return Err(io::Error::other("Pairing rejected"));
        }
        timeout(TIMEOUT, restore(root, &server, ticket.endpoint, local))
            .await
            .map_err(|_elapsed| io::Error::other("Pairing incomplete. Create a new invitation."))?
    }
    .await;
    server.close().await;
    result
}

async fn restore(
    root: &Path,
    server: &Server,
    peer: EndpointId,
    local: EndpointId,
) -> io::Result<()> {
    let connection = server.connect_direct_with_alpn(peer, DATA_ALPN).await?;
    let (mut send, recv) = connection.open_bi().await?;
    send.write_all(&[GROUP_STREAM])
        .await
        .map_err(io::Error::other)?;
    let mut wire = DatabaseTransport::new(send, recv);
    let revision = wire.receive().await?;
    // An empty revision asks for the whole group.
    wire.send(Vec::new()).await?;
    let remote = Database::in_memory();
    remote
        .history_session()
        .exchange(
            &mut wire,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .map_err(io::Error::other)?;
    let group = Group::read(&remote).await.map_err(io::Error::other)?;
    if remote.history_revision().await.map_err(io::Error::other)? != revision.as_slice()
        || !group.trusted(&peer.to_string()).is_some_and(Device::full)
        || group.trusted(&local.to_string()).is_none()
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let units = remote.export_history().await.map_err(io::Error::other)?;
    // Only a complete group gets the final name, so an interrupted join can start again.
    let temporary = root.join("group.tmp");
    if temporary.try_exists()? {
        std::fs::remove_file(&temporary)?;
    }
    let database = Database::open(&temporary).map_err(io::Error::other)?;
    database
        .import_history(units)
        .await
        .map_err(io::Error::other)?;
    drop(database);
    std::fs::rename(temporary, root.join(GROUP_FILE))?;
    wire.send(b"saved".to_vec()).await?;
    let _ = timeout(Duration::from_secs(5), wire.receive()).await;
    Ok(())
}
