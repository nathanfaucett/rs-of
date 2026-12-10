# Direct Chain SDK

`of-chain-sdk` demonstrates two ephemeral Peers exchanging SQL history without
Installation services. The caller shares a random Chain UUID and an application
protocol separately from key approval. Each Peer approves the other's Endpoint
public key in its own ACL and registers a trusted local database under the same
application store ID. The signing key stays in its Endpoint.

The SDK consumes one fresh channel per attempt. A channel adapter must provide
confidentiality, integrity, bounded ordered frames, and a unique channel binding
from its security context. The SDK authenticates both Peers before negotiating
the store ID, then calls the public SQL history facade. The lower public key
starts; a second attempt for the same peer and store fails without queuing.
Revocation cancels local work without erasing history already committed.

This slice uses controlled in-process channels. It does not ship a production
transport, invitations, durable trust, or application-validated SQL restore and
publication. Do not use it to restore a vault. The direct protocol starts at
version 1 and has no legacy mode; the existing SQL history wire and persisted
formats are unchanged.
