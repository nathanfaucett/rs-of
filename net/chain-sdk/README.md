# Direct Chain SDK

`of-chain-sdk` exchanges SQL history without Installation services. The caller
shares a random Chain UUID and an application protocol separately from key
approval. Each Peer approves the other's Endpoint public key in its own ACL.
The signing key stays in its Endpoint.

The SDK consumes one fresh channel per attempt. A channel adapter must provide
confidentiality, integrity, bounded ordered frames, and a unique channel binding
from its security context. The SDK authenticates both Peers before attachment.
The lower public key starts; a second attempt for the same peer and store fails
without queuing. Revocation fences later work without erasing committed history.

`ChainPeer::register_sql` is for already trusted SQL stores. For restore and
independent-history merge, both applications use
`ChainPeer::register_validated_sql` with the same store ID and application
protocol, a dedicated native database, a record policy, and a validator. Open
an empty database for a missing store. Incoming history never goes directly
into that database. The initiator stages the merge with the supplied record
policy; both applications validate the exact candidate before publication. The
validator must not change the candidate. Use a new application protocol when the
validation or record policy changes.

Validated SQL uses the same `ChainPeer::synchronize` channel interface. An exact
snapshot revision and operation receipt come from the SQL facade. The responder
records the receipt and applies the candidate in the same guarded transaction.
If the response is lost, retry resolves the exact operation and restages from
fresh history. There is no transaction across two Peers: a committed responder
can be ahead of the initiator until retry. Work that has already crossed the
final commit check can finish. Routine exchange skips application validation
only when both sides retain the validated binding for this peer and store.

The default `native-replica` feature adds a distinct version 1 attachment and a
local-only binding and pending-operation tag. It does not change the existing
trusted attachment, SQL history wire format, or exported data. Use a dedicated
file per registration. Validated history is staged in bounded memory. This
slice is qualified on Linux with controlled channels and reopened databases;
it does not qualify durable Endpoint keys, real transport, browser direct sync,
or Password Manager integration.
