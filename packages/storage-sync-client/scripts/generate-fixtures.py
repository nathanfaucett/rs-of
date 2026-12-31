import argparse
import json
import subprocess
import tempfile
from pathlib import Path

package = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser()
parser.add_argument("--check", action="store_true")
parser.add_argument(
    "--server-source", type=Path, default=package / "../../services/storage-server/src/sync.rs"
)
args = parser.parse_args()
source = args.server_source.read_text()
protocol = source[
    source.index("pub const MAX_FRAME_PAYLOAD") : source.index("pub struct SyncAuth")
]
# Keep the actual server types and codec, without its authentication code.
protocol = protocol[: protocol.rfind("#[derive")]
protocol = "\n".join(line for line in protocol.splitlines() if not line.startswith("const "))
history = (package / "../../db/sql-history/src/state.rs").read_text()
wire = (package / "../../db/sql-history/src/wire.rs").read_text()
limits = "\n".join(
    line for line in wire.splitlines()
    if line.startswith(("pub const MAX_MESSAGE_BYTES:", "pub const DEFAULT_MAX_SESSION_BYTES:"))
)
limits = limits.replace("pub const ", "const ")
publication = history[history.index("pub type HistoryRevision") : history.index("/// Computes a revision")]
main = r"""
fn main() {
    let identity = StoreIdentity {
        store_id: Uuid::from_bytes([0x11; 16]),
        replica_id: Uuid::from_bytes([0x22; 16]),
        creation_epoch: 300,
        schema_fingerprint: [0x33; 32],
    };
    let emit_payload = |name: &str, payload: Vec<u8>| {
        let bytes = FrameCodec::encode(&Frame {version: 1, flags: 0, payload}).expect("encode frame");
        println!("{} {}", name, bytes.iter().map(|b| format!("{b:02x}")).collect::<String>());
    };
    let emit = |name: &str, message: SyncMessage| emit_payload(name, message.encode().expect("encode message"));
    emit_payload("invalidBoolean", vec![2, 2]);
    emit_payload("trailingPostcard", vec![5, 0]);
    emit_payload("wrongClientAbortTag", vec![9, 0]);
    let mut max_identity = identity.clone();
    max_identity.creation_epoch = u64::MAX;
    emit("maxEpochHello", SyncMessage::Hello(Hello {protocol_version: SYNC_PROTOCOL_VERSION, manifest: vec![], store_identity: max_identity.clone(), supported_protocols: vec![ProtocolId::OfdbSqlV10]}));
    emit("maxEpochAttach", SyncMessage::AttachRequest(AttachRequest {store_identity: max_identity, auth_token: AuthToken("idp-token-é".as_bytes().to_vec()), direction: AttachDirection::Push}));
    emit("hello", SyncMessage::Hello(Hello {protocol_version: SYNC_PROTOCOL_VERSION, manifest: vec![], store_identity: identity.clone(), supported_protocols: vec![ProtocolId::OfdbSqlV10]}));
    for (name, direction) in [("Push", AttachDirection::Push), ("Pull", AttachDirection::Pull), ("Bidirectional", AttachDirection::Bidirectional)] {
        emit(&format!("attach{name}"), SyncMessage::AttachRequest(AttachRequest {store_identity: identity.clone(), auth_token: AuthToken("idp-token-é".as_bytes().to_vec()), direction}));
        emit(&format!("accept{name}"), SyncMessage::AttachResponse(AttachResponse {accepted: true, backend_replica_id: Uuid::from_bytes([0x44; 16]), session_id: Uuid::from_bytes([0x55; 16]), granted_direction: direction, max_frame_bytes: MAX_FRAME_PAYLOAD, max_session_bytes: MAX_SESSION_BYTES}));
    }
    for (name, max_frame_bytes, max_session_bytes) in [("maxLimits", u32::MAX, u64::MAX), ("tinyFrame", 8, 1024), ("tinySession", MAX_FRAME_PAYLOAD, 1), ("budget", MAX_FRAME_PAYLOAD, 512)] {
        emit(name, SyncMessage::AttachResponse(AttachResponse {accepted: true, backend_replica_id: Uuid::from_bytes([0x44; 16]), session_id: Uuid::from_bytes([0x55; 16]), granted_direction: AttachDirection::Bidirectional, max_frame_bytes, max_session_bytes}));
    }
    emit("firstUpload", SyncMessage::FirstUpload(AttachRequest {store_identity: identity.clone(), auth_token: AuthToken("idp-token-é".as_bytes().to_vec()), direction: AttachDirection::Bidirectional}));
    emit("firstUploadPublished", SyncMessage::FirstUploadPublished(Some("epoch:7".into())));
    emit("firstUploadPublishedUnwatermarked", SyncMessage::FirstUploadPublished(None));
    let request = |direction| AttachRequest {store_identity: identity.clone(), auth_token: AuthToken("idp-token-é".as_bytes().to_vec()), direction};
    let publication = HistoryPublication {operation: Uuid::from_bytes([0x66; 16]), expected: [0x77; 32], candidate: [0x88; 32]};
    emit("revisionedPull", SyncMessage::RevisionedPull(request(AttachDirection::Pull)));
    emit("snapshotRevision", SyncMessage::SnapshotRevision(publication.expected));
    emit("comparePublish", SyncMessage::ComparePublish(request(AttachDirection::Bidirectional), publication));
    emit("comparePublished", SyncMessage::ComparePublished(publication, Some("epoch:7".into())));
    emit("checkPublication", SyncMessage::CheckPublication(request(AttachDirection::Bidirectional), publication));
    emit("publicationFound", SyncMessage::PublicationStatus(true));
    emit("publicationNotFound", SyncMessage::PublicationStatus(false));
    emit("resolvePublication", SyncMessage::ResolvePublication(request(AttachDirection::Bidirectional), publication));
    emit("resolutionPublished", SyncMessage::PublicationResolved(true));
    emit("resolutionCancelled", SyncMessage::PublicationResolved(false));
    emit("destinationChanged", SyncMessage::Abort(AbortReason::DestinationChanged));
    emit("destinationHasHistory", SyncMessage::Abort(AbortReason::DestinationHasHistory));
    emit("rejected", SyncMessage::AttachResponse(AttachResponse {accepted: false, backend_replica_id: Uuid::nil(), session_id: Uuid::nil(), granted_direction: AttachDirection::Push, max_frame_bytes: MAX_FRAME_PAYLOAD, max_session_bytes: MAX_SESSION_BYTES}));
    emit("unauthorized", SyncMessage::Abort(AbortReason::Unauthorized));
    emit("unavailable", SyncMessage::Abort(AbortReason::BackendUnavailable));
    emit("malformed", SyncMessage::Abort(AbortReason::MalformedMessage));
    emit("internal", SyncMessage::Abort(AbortReason::InternalError("private server details".into())));
    emit("unsupportedProtocol", SyncMessage::Abort(AbortReason::UnsupportedProtocol));
    emit("ping", SyncMessage::Ping);
    emit("pong", SyncMessage::Pong);
    emit("largeOwner", SyncMessage::OwnerMessage {protocol_id: ProtocolId::OfdbSqlV10, payload: vec![7; 14]});
    emit("owner", SyncMessage::OwnerMessage {protocol_id: ProtocolId::OfdbSqlV10, payload: vec![7, 8, 9]});
}
"""
with tempfile.TemporaryDirectory(prefix="of-sync-wire-") as directory:
    root = Path(directory)
    (root / "src").mkdir()
    (root / "Cargo.toml").write_text("""[package]
name = "of-sync-wire-fixtures"
version = "0.1.0"
edition = "2024"
[dependencies]
serde = { version = "1.0", default-features = false, features = ["derive", "std"] }
uuid = { version = "1.0", default-features = false, features = ["serde"] }
postcard = { version = "1.1", default-features = false, features = ["alloc"] }
crc32fast = { version = "1.0", default-features = false }
""")
    (root / "src/main.rs").write_text(
        "use serde::{Deserialize, Serialize};\nuse uuid::Uuid;\n"
        + limits + "\n"
        + publication
        + protocol
        + main
    )
    result = subprocess.run(
        [
            "cargo",
            "run",
            "--quiet",
            "--offline",
            "--manifest-path",
            str(root / "Cargo.toml"),
        ],
        capture_output=True,
        text=True,
    )
    if result.returncode:
        raise SystemExit(result.stderr)
    fixtures = dict(line.split() for line in result.stdout.splitlines())
    output = json.dumps(fixtures, indent=4) + "\n"
    destination = package / "src/wire-fixtures.json"
    if args.check:
        if destination.read_text() != output:
            raise SystemExit(
                "Server wire fixtures changed; run pnpm fixtures and review compatibility"
            )
    else:
        destination.write_text(output)
