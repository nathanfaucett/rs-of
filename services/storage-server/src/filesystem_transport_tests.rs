use std::{
    cell::RefCell,
    env,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use file_system::{
    FileHandle, FileSessionService, FileSystem, OpenRequest, OperationControl, Residency,
};
use iroh::{Endpoint, address_lookup::MemoryLookup, endpoint::presets};
use uuid::Uuid;

use super::{Access, FILESYSTEM_STREAM_KIND, IrohFileTransport, IrohResourceDescriptor};

fn allow_all<PeerId>() -> OperationControl<PeerId> {
    OperationControl::new(|_, _| Box::pin(async { true }))
}

fn root() -> std::path::PathBuf {
    env::temp_dir().join(format!("file-system-iroh-{}", Uuid::now_v7()))
}

async fn accept_transport<F, Fut>(
    connection: &iroh::endpoint::Connection,
    send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
    authorize: F,
) -> Result<(IrohFileTransport, IrohResourceDescriptor), std::io::Error>
where
    F: Fn(IrohResourceDescriptor) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Access> + Send + 'static,
{
    let mut marker = [0];
    recv.read_exact(&mut marker)
        .await
        .map_err(std::io::Error::other)?;
    assert_eq!(marker[0], FILESYSTEM_STREAM_KIND);
    IrohFileTransport::accept_authorized_after_marker(
        connection,
        send,
        recv,
        authorize,
        |_| async { Err(std::io::Error::other("unexpected test tombstone")) },
    )
    .await?
    .ok_or_else(|| std::io::Error::other("expected live transport"))
}

#[tokio::test]
async fn forged_acknowledgement_cannot_deliver_resource_responses() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let lookup = MemoryLookup::new();
        let server = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"forged-resource-ack".to_vec()])
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("server");
        let client = Endpoint::builder(presets::Minimal)
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("client");
        lookup.add_endpoint_info(server.addr());
        let (outgoing, incoming) =
            tokio::join!(client.connect(server.id(), b"forged-resource-ack"), async {
                server
                    .accept()
                    .await
                    .expect("incoming")
                    .accept()
                    .expect("accept")
                    .await
            });
        let outgoing = outgoing.expect("connect");
        let incoming = incoming.expect("authenticate");
        let resource = IrohResourceDescriptor {
            owner_subject: Uuid::now_v7().to_string(),
            application_id: Uuid::now_v7().to_string(),
            filesystem_id: Uuid::now_v7().to_string(),
        };
        let transport =
            IrohFileTransport::open_authorized(&outgoing, resource.clone(), |_| async {
                Access::Granted
            })
            .await
            .expect("authorized resource");
        let request = tokio::spawn(async move {
            transport
                .rpc(file_system::FileOperation::Open(OpenRequest {
                    path: "file".into(),
                    revision: None,
                }))
                .await
        });
        let (mut send, mut recv) = incoming.accept_bi().await.expect("stream");
        recv.read_exact(&mut [0]).await.expect("marker");
        super::read_message::<iroh::EndpointId>(&mut recv)
            .await
            .expect("hello");
        let mut forged = resource;
        forged.filesystem_id = Uuid::now_v7().to_string();
        super::write_frame(
            &mut send,
            &super::encode(&super::WireMessage::<iroh::EndpointId>::Hello {
                resource: forged,
                deleted: false,
            })
            .expect("encode ack"),
        )
        .await
        .expect("send forged ack");
        super::write_frame(
            &mut send,
            &super::encode(&super::WireMessage::<iroh::EndpointId>::Response {
                id: 1,
                response: file_system::FileResponse::ReadEnd,
            })
            .expect("encode response"),
        )
        .await
        .expect("send response");
        assert!(
            request.await.expect("RPC task").is_err(),
            "foreign acknowledgement cannot authorize responses"
        );
        server.close().await;
        client.close().await;
    })
    .await
    .expect("forged acknowledgement test completes");
}

#[tokio::test]
async fn delivered_read_chunk_then_channel_closure_is_not_successful_eof() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let lookup = MemoryLookup::new();
        let server = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-truncated-read".to_vec()])
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("bind server");
        let client = Endpoint::builder(presets::Minimal)
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("bind client");
        lookup.add_endpoint_info(server.addr());
        let (outgoing, incoming) = tokio::join!(
            client.connect(server.id(), b"filesystem-truncated-read"),
            async {
                server
                    .accept()
                    .await
                    .expect("incoming connection")
                    .accept()
                    .expect("accept connection")
                    .await
            }
        );
        let outgoing = outgoing.expect("connect client");
        let incoming = incoming.expect("accept client");
        let resource = IrohResourceDescriptor {
            owner_subject: "owner".into(),
            application_id: Uuid::now_v7().to_string(),
            filesystem_id: Uuid::now_v7().to_string(),
        };
        let transport =
            IrohFileTransport::open_authorized(&outgoing, resource.clone(), |_| async {
                Access::Granted
            })
            .await
            .expect("open file transport");
        let (mut send, mut recv) = incoming.accept_bi().await.expect("accept file stream");
        let mut marker = [0];
        recv.read_exact(&mut marker)
            .await
            .expect("read stream marker");
        assert_eq!(marker[0], FILESYSTEM_STREAM_KIND);
        assert!(matches!(
            super::read_message::<iroh::EndpointId>(&mut recv)
                .await
                .expect("read hello"),
            super::WireMessage::Hello { .. }
        ));
        let directory = root();
        let filesystem = FileSystem::open(&directory, server.id())
            .await
            .expect("open peer filesystem");
        filesystem
            .set_residency("", Residency::Full)
            .await
            .expect("enable local peer content");
        filesystem
            .write("file", b"complete content")
            .await
            .expect("write peer file");
        let entry = filesystem.entry("file").await.expect("read peer entry");
        let (close_tx, close_rx) = tokio::sync::oneshot::channel();
        let peer = tokio::spawn(async move {
            async fn send_message(
                send: &mut iroh::endpoint::SendStream,
                message: super::WireMessage<iroh::EndpointId>,
            ) {
                super::write_frame(send, &super::encode(&message).expect("encode peer frame"))
                    .await
                    .expect("send peer frame");
            }
            send_message(
                &mut send,
                super::WireMessage::Hello {
                    resource,
                    deleted: false,
                },
            )
            .await;
            let super::WireMessage::Request {
                id,
                operation: file_system::FileOperation::Open(_),
            } = super::read_message::<iroh::EndpointId>(&mut recv)
                .await
                .expect("receive open")
            else {
                panic!("expected open");
            };
            send_message(
                &mut send,
                super::WireMessage::Response {
                    id,
                    response: file_system::FileResponse::Opened {
                        handle: file_system::FileHandleId(Uuid::now_v7()),
                        revision: entry.meta.revision,
                        entry: entry.clone(),
                    },
                },
            )
            .await;
            let super::WireMessage::Request {
                id,
                operation: file_system::FileOperation::Read { .. },
            } = super::read_message::<iroh::EndpointId>(&mut recv)
                .await
                .expect("receive read")
            else {
                panic!("expected read");
            };
            send_message(
                &mut send,
                super::WireMessage::Response {
                    id,
                    response: file_system::FileResponse::ReadChunk(Bytes::from_static(b"partial")),
                },
            )
            .await;
            let super::WireMessage::Request {
                id,
                operation: file_system::FileOperation::Open(_),
            } = super::read_message::<iroh::EndpointId>(&mut recv)
                .await
                .expect("receive delivery barrier")
            else {
                panic!("expected barrier open");
            };
            send_message(
                &mut send,
                super::WireMessage::Response {
                    id,
                    response: file_system::FileResponse::Opened {
                        handle: file_system::FileHandleId(Uuid::now_v7()),
                        revision: entry.meta.revision,
                        entry,
                    },
                },
            )
            .await;
            close_rx
                .await
                .expect("client consumed chunk before stream closure");
            send.finish().expect("close peer stream without ReadEnd");
        });
        let mut handle = transport
            .open(
                server.id(),
                OpenRequest {
                    path: "file".into(),
                    revision: None,
                },
            )
            .await
            .expect("open remote file");
        let mut read = handle.read(0, 32);
        core::future::poll_fn(|cx| {
            assert!(core::future::Future::poll(read.as_mut(), cx).is_pending());
            core::task::Poll::Ready(())
        })
        .await;
        let barrier = transport
            .open(
                server.id(),
                OpenRequest {
                    path: "file".into(),
                    revision: None,
                },
            )
            .await
            .expect("ordered response proves the earlier chunk was dispatched");
        core::future::poll_fn(|cx| {
            assert!(
                core::future::Future::poll(read.as_mut(), cx).is_pending(),
                "consume delivered chunk while EOF is held back"
            );
            core::task::Poll::Ready(())
        })
        .await;
        close_tx
            .send(())
            .expect("release EOF after chunk consumption");
        let error = read
            .await
            .expect_err("delivered chunks without ReadEnd must not become successful data");
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe);
        peer.await.expect("peer task joins");
        drop(barrier);
        drop(handle);
        transport.close();
        drop(filesystem);
        client.close().await;
        server.close().await;
        std::fs::remove_dir_all(directory).expect("remove peer store");
    })
    .await
    .expect("truncated-read regression finishes");
}

#[tokio::test]
async fn cancelled_sync_closes_its_peer_stream_and_releases_local_filesystem() {
    tokio::time::timeout(Duration::from_secs(20), async {
        let lookup = MemoryLookup::new();
        let responder = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-cancel-test".to_vec()])
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("bind responder");
        lookup.add_endpoint_info(responder.addr());
        let initiator = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-cancel-test".to_vec()])
            .address_lookup(lookup)
            .bind()
            .await
            .expect("bind initiator");
        let (connection, incoming) = tokio::join!(
            initiator.connect(responder.id(), b"filesystem-cancel-test"),
            async {
                responder
                    .accept()
                    .await
                    .expect("incoming connection")
                    .accept()
                    .expect("accept connection")
                    .await
            }
        );
        let connection = connection.expect("connect");
        let incoming = incoming.expect("accept connection");
        let resource = IrohResourceDescriptor {
            owner_subject: "cancel-owner".to_owned(),
            application_id: "cancel-app".to_owned(),
            filesystem_id: "cancel-files".to_owned(),
        };
        let initiator_transport =
            IrohFileTransport::open_authorized(&connection, resource.clone(), |_| async {
                Access::Granted
            })
            .await
            .expect("open authorized stream");
        let (send, recv) = incoming.accept_bi().await.expect("accept stream");
        let (responder_transport, _) =
            accept_transport(&incoming, send, recv, |_| async { Access::Granted })
                .await
                .expect("accept authorized stream");

        let initiator_root = root();
        let responder_root = root();
        let initiator_fs = Arc::new(
            FileSystem::open(&initiator_root, initiator.id())
                .await
                .expect("open initiator filesystem"),
        );
        let responder_fs = Arc::new(
            FileSystem::open(&responder_root, responder.id())
                .await
                .expect("open responder filesystem"),
        );
        initiator_fs
            .set_residency("", Residency::Full)
            .await
            .expect("initiator full residency");
        responder_fs
            .set_residency("", Residency::Full)
            .await
            .expect("responder full residency");
        initiator_fs
            .write("before-cancel.txt", b"sync is active")
            .await
            .expect("write before sync");

        let initiator_sync = {
            let filesystem = Arc::clone(&initiator_fs);
            tokio::spawn(
                async move { initiator_transport.run_sync(&filesystem, allow_all()).await },
            )
        };
        let responder_sync = {
            let filesystem = Arc::clone(&responder_fs);
            tokio::spawn(
                async move { responder_transport.run_sync(&filesystem, allow_all()).await },
            )
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if responder_fs.entry("before-cancel.txt").await.is_ok() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("sync becomes active before cancellation");
        initiator_sync.abort();
        assert!(
            initiator_sync
                .await
                .expect_err("sync task is aborted")
                .is_cancelled()
        );
        tokio::time::timeout(Duration::from_secs(3), responder_sync)
            .await
            .expect("peer sync exits after stream cancellation")
            .expect("peer sync task joins")
            .expect("peer sync exits without an error");

        initiator_fs
            .write("still-usable.txt", b"ok")
            .await
            .expect("canceled sync releases local filesystem");
        assert_eq!(
            initiator_fs
                .read("still-usable.txt")
                .await
                .expect("read local file"),
            b"ok"
        );
        initiator.close().await;
        responder.close().await;
        std::fs::remove_dir_all(initiator_root).expect("remove initiator test data");
        std::fs::remove_dir_all(responder_root).expect("remove responder test data");
    })
    .await
    .expect("sync cancellation cleanup test timed out");
}

thread_local! {
    static LOADS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Records KV document loads. The test runtime runs both peers on one thread.
struct LoadLog;

impl log::Log for LoadLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("ofdb_kv_store")
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            LOADS.with_borrow_mut(|loads| loads.push(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

/// Total connection bytes after the exchange stops sending.
async fn quiet_bytes(connection: &iroh::endpoint::Connection) -> u64 {
    let total = || {
        let stats = connection.stats();
        stats.udp_tx.bytes + stats.udp_rx.bytes
    };
    let mut last = total();
    loop {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let next = total();
        // Acknowledgements and keep-alives are small.
        if next - last < 512 {
            return next;
        }
        last = next;
    }
}

#[tokio::test]
async fn syncs_metadata_and_remote_file_sessions_over_one_stream() {
    tokio::time::timeout(Duration::from_secs(60), async {
        let lookup = MemoryLookup::new();
        let b = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-test".to_vec()])
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("bind responder");
        lookup.add_endpoint_info(b.addr());
        let a = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-test".to_vec()])
            .address_lookup(lookup)
            .bind()
            .await
            .expect("bind initiator");

        let (connection, incoming) = tokio::join!(a.connect(b.id(), b"filesystem-test"), async {
            b.accept()
                .await
                .expect("incoming connection")
                .accept()
                .expect("accept")
                .await
        });

        let connection = connection.expect("connect");
        let incoming = incoming.expect("accept connection");
        let resource = IrohResourceDescriptor {
            owner_subject: "test-owner".to_owned(),
            application_id: "test-app".to_owned(),
            filesystem_id: "shared-files".to_owned(),
        };
        let initiator_authorization_checks = Arc::new(AtomicUsize::new(0));
        let initiator_checks = Arc::clone(&initiator_authorization_checks);
        let left_transport =
            IrohFileTransport::open_authorized(&connection, resource.clone(), move |_| {
                let checks = Arc::clone(&initiator_checks);
                async move {
                    checks.fetch_add(1, Ordering::SeqCst);
                    Access::Granted
                }
            })
            .await
            .expect("open authorized stream");
        let (send, recv) = incoming.accept_bi().await.expect("accept stream");
        let authorization_checks = Arc::new(AtomicUsize::new(0));
        let allowed = Arc::new(AtomicBool::new(true));
        let checks = Arc::clone(&authorization_checks);
        let authorized = Arc::clone(&allowed);
        let (right_transport, accepted_resource) =
            accept_transport(&incoming, send, recv, move |_| {
                let checks = Arc::clone(&checks);
                let authorized = Arc::clone(&authorized);
                async move {
                    checks.fetch_add(1, Ordering::SeqCst);
                    if authorized.load(Ordering::SeqCst) {
                        Access::Granted
                    } else {
                        Access::Denied
                    }
                }
            })
            .await
            .expect("validate accepted stream");
        assert_eq!(accepted_resource, resource);

        let left_root = root();
        let right_root = root();
        let left = Arc::new(
            FileSystem::open(&left_root, a.id())
                .await
                .expect("open left filesystem"),
        );
        let right = Arc::new(
            FileSystem::open(&right_root, b.id())
                .await
                .expect("open right filesystem"),
        );
        left.set_residency("", Residency::Full)
            .await
            .expect("left full residency");
        right
            .set_residency("", Residency::Full)
            .await
            .expect("right full residency");

        left.write("shared.txt", b"before")
            .await
            .expect("write initial content");

        // More than 1 MiB in metadata keys alone; no content transfer is needed.
        let suffix = "x".repeat(8192);
        for index in 0..132 {
            left.create_dir(&format!("{index:03}{suffix}"))
                .await
                .expect("create large metadata fixture");
        }

        let left_sync = {
            let left = Arc::clone(&left);
            tokio::spawn(async move { left_transport.run_sync(&left, allow_all()).await })
        };

        let right_sync = {
            let right = Arc::clone(&right);
            let sync_transport = right_transport.clone();
            tokio::spawn(async move { sync_transport.run_sync(&right, allow_all()).await })
        };

        tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                if right.list("").await.expect("list replica").len() == 133 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("metadata larger than the old frame cap replicated");
        assert!(
            !right
                .has_content("shared.txt")
                .await
                .expect("inspect content availability")
        );
        assert!(
            authorization_checks.load(Ordering::SeqCst) > 1,
            "responder authorization is rechecked after the stream handshake"
        );
        assert!(
            initiator_authorization_checks.load(Ordering::SeqCst) > 1,
            "initiator authorization is rechecked during the stream"
        );

        let handle = right_transport
            .open(
                a.id(),
                OpenRequest {
                    path: "shared.txt".to_owned(),
                    revision: None,
                },
            )
            .await
            .expect("open remote file");
        let mut handle = Box::new(handle);
        assert_eq!(
            handle.read(0, 32).await.expect("read remote file"),
            Bytes::from_static(b"before")
        );
        handle
            .write(0, Bytes::from_static(b"after!"))
            .await
            .expect("write remote file");
        assert_eq!(
            left.read("shared.txt")
                .await
                .expect("read updated local file"),
            b"after!"
        );

        right
            .write("responder.txt", b"responder-only change")
            .await
            .expect("write on the responder");
        tokio::time::timeout(Duration::from_secs(5), async {
            while left.entry("responder.txt").await.is_err() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("responder wakes an idle checked exchange");

        // The 1 MiB of unrelated keys dominates any broad comparison.
        log::set_logger(&LoadLog).expect("install the load log");
        log::set_max_level(log::LevelFilter::Trace);
        let mut before = quiet_bytes(&connection).await;
        for (writer, reader, path) in [
            (&left, &right, "one-initiator-edit"),
            (&right, &left, "one-responder-edit"),
        ] {
            LOADS.take();
            writer.create_dir(path).await.expect("one edit");
            while reader.entry(path).await.is_err() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let after = quiet_bytes(&connection).await;
            assert!(
                after - before < 64 * 1024,
                "{path} moved {} bytes",
                after - before
            );
            before = after;
            let loads = LOADS.take();
            assert!(
                !loads.is_empty() && loads.iter().all(|load| load.contains(path)),
                "{path} loaded {loads:?}"
            );
        }

        let checks_before_revocation = authorization_checks.load(Ordering::SeqCst);
        allowed.store(false, Ordering::SeqCst);
        let denied_write = handle
            .write(0, Bytes::from_static(b"denied"))
            .await
            .expect_err(
                "local revocation must stop an established-handle request before transmission",
            );
        assert_eq!(denied_write.kind(), std::io::ErrorKind::PermissionDenied);
        assert_eq!(
            left.read("shared.txt")
                .await
                .expect("read retained peer content"),
            b"after!"
        );
        left.write("revoked.txt", b"must not replicate")
            .await
            .expect("write after revocation");
        tokio::time::timeout(Duration::from_secs(5), async {
            while authorization_checks.load(Ordering::SeqCst) == checks_before_revocation {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("revoked frame is checked");
        tokio::time::sleep(Duration::from_millis(50)).await;
        right.entry("revoked.txt").await.unwrap_err();

        tokio::time::timeout(Duration::from_secs(5), async {
            assert!(
                left_sync.await.expect("initiator sync task").is_ok(),
                "initiator sync ends cleanly when its stream closes"
            );
            assert!(
                right_sync.await.expect("responder sync task").is_ok(),
                "responder sync ends cleanly when its stream closes"
            );
        })
        .await
        .expect("revoked sync tasks close naturally");

        left.write("offline.txt", b"offline progress")
            .await
            .expect("write without a sync session");
        allowed.store(true, Ordering::SeqCst);
        let retry_left =
            IrohFileTransport::open_authorized(&connection, resource.clone(), |_| async {
                Access::Granted
            })
            .await
            .expect("open fresh stream on the same authenticated connection");
        let (send, recv) = incoming.accept_bi().await.expect("accept fresh stream");
        let (retry_right, accepted_resource) =
            accept_transport(&incoming, send, recv, move |candidate| {
                let expected = resource.clone();
                async move {
                    if candidate == expected {
                        Access::Granted
                    } else {
                        Access::Denied
                    }
                }
            })
            .await
            .expect("authorize exact resource on retry");
        assert_eq!(accepted_resource.owner_subject, "test-owner");
        let retry_client = retry_right.clone();
        let left_retry = {
            let left = Arc::clone(&left);
            tokio::spawn(async move { retry_left.run_sync(&left, allow_all()).await })
        };
        let right_retry = {
            let right = Arc::clone(&right);
            tokio::spawn(async move { retry_right.run_sync(&right, allow_all()).await })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while right.entry("offline.txt").await.is_err() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("fresh stream reconciles offline metadata");
        let mut offline = Box::new(
            retry_client
                .open(
                    a.id(),
                    OpenRequest {
                        path: "offline.txt".into(),
                        revision: None,
                    },
                )
                .await
                .expect("open offline content through public session API"),
        );
        assert_eq!(
            offline.read(0, 64).await.expect("read reconciled content"),
            Bytes::from_static(b"offline progress")
        );
        offline.close().await.expect("close remote handle");
        retry_client.close();
        tokio::time::timeout(Duration::from_secs(5), async {
            left_retry
                .await
                .expect("left retry task joins")
                .expect("left retry closes cleanly");
            right_retry
                .await
                .expect("right retry task joins")
                .expect("right retry closes cleanly");
        })
        .await
        .expect("fresh stream resources close");
        drop(handle);
        drop(right_transport);
        drop(retry_client);
        drop(left);
        drop(right);
        a.close().await;
        b.close().await;
        std::fs::remove_dir_all(left_root).expect("remove left test store");
        std::fs::remove_dir_all(right_root).expect("remove right test store");
    })
    .await
    .expect("Iroh file transport test timed out");
}

#[tokio::test]
async fn shutdown_during_live_multichunk_file_read_closes_stream() {
    tokio::time::timeout(Duration::from_secs(30), async {
        let lookup = MemoryLookup::new();
        let responder = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-multichunk-cancel-test".to_vec()])
            .address_lookup(lookup.clone())
            .bind()
            .await
            .expect("bind responder");
        lookup.add_endpoint_info(responder.addr());
        let initiator = Endpoint::builder(presets::Minimal)
            .alpns(vec![b"filesystem-multichunk-cancel-test".to_vec()])
            .address_lookup(lookup)
            .bind()
            .await
            .expect("bind initiator");
        let (connection, incoming) = tokio::join!(
            initiator.connect(responder.id(), b"filesystem-multichunk-cancel-test"),
            async {
                responder
                    .accept()
                    .await
                    .expect("incoming connection")
                    .accept()
                    .expect("accept connection")
                    .await
            }
        );
        let connection = connection.expect("connect");
        let incoming = incoming.expect("accept connection");
        let resource = IrohResourceDescriptor {
            owner_subject: "multi-chunk-owner".to_owned(),
            application_id: "multi-chunk-app".to_owned(),
            filesystem_id: "multi-chunk-files".to_owned(),
        };
        let pause_authorization = Arc::new(AtomicBool::new(false));
        let checks_after_pause = Arc::new(AtomicUsize::new(0));
        let (paused_tx, paused_rx) = tokio::sync::oneshot::channel();
        let paused_tx = Arc::new(std::sync::Mutex::new(Some(paused_tx)));
        let pause_flag = Arc::clone(&pause_authorization);
        let check_count = Arc::clone(&checks_after_pause);
        let pause_signal = Arc::clone(&paused_tx);
        let initiator_transport =
            IrohFileTransport::open_authorized(&connection, resource.clone(), move |_| {
                let pause_flag = Arc::clone(&pause_flag);
                let check_count = Arc::clone(&check_count);
                let pause_signal = Arc::clone(&pause_signal);
                async move {
                    if pause_flag.load(Ordering::SeqCst)
                        && check_count.fetch_add(1, Ordering::SeqCst) == 3
                    {
                        let signal = pause_signal
                            .lock()
                            .expect("pause signal lock poisoned")
                            .take();
                        if let Some(signal) = signal {
                            let _ = signal.send(());
                        }
                        core::future::pending::<()>().await;
                    }
                    Access::Granted
                }
            })
            .await
            .expect("open initiator transport");
        let (send, recv) = incoming.accept_bi().await.expect("accept stream");
        let (responder_transport, _) =
            accept_transport(&incoming, send, recv, |_| async { Access::Granted })
                .await
                .expect("accept responder transport");

        let initiator_root = root();
        let responder_root = root();
        let initiator_fs = Arc::new(
            FileSystem::open(&initiator_root, initiator.id())
                .await
                .expect("open initiator filesystem"),
        );
        let responder_fs = Arc::new(
            FileSystem::open(&responder_root, responder.id())
                .await
                .expect("open responder filesystem"),
        );
        initiator_fs
            .set_residency("", Residency::Full)
            .await
            .expect("initiator full residency");
        responder_fs
            .set_residency("", Residency::Full)
            .await
            .expect("responder full residency");
        initiator_fs
            .write("multi-chunk.bin", &vec![0xA5; 1024 * 1024])
            .await
            .expect("write file larger than one response chunk");

        let client_transport = responder_transport.clone();
        let initiator_sync = {
            let filesystem = Arc::clone(&initiator_fs);
            tokio::spawn(
                async move { initiator_transport.run_sync(&filesystem, allow_all()).await },
            )
        };
        let responder_sync = {
            let filesystem = Arc::clone(&responder_fs);
            tokio::spawn(
                async move { responder_transport.run_sync(&filesystem, allow_all()).await },
            )
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if responder_fs.entry("multi-chunk.bin").await.is_ok() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("file metadata replicates before the read");

        let mut file = client_transport
            .open(
                initiator.id(),
                OpenRequest {
                    path: "multi-chunk.bin".to_owned(),
                    revision: None,
                },
            )
            .await
            .expect("open remote file");
        pause_authorization.store(true, Ordering::SeqCst);
        let read_task = tokio::spawn(async move { file.read(0, 1024 * 1024).await });
        tokio::time::timeout(Duration::from_secs(5), paused_rx)
            .await
            .expect("authorization pauses between response chunks")
            .expect("pause signal sent");
        initiator.close().await;
        assert!(
            tokio::time::timeout(Duration::from_secs(3), read_task)
                .await
                .expect("endpoint shutdown cancels the pending read")
                .expect("read task joins")
                .is_err(),
            "partial multi-chunk read fails when Iroh shuts down"
        );
        tokio::time::timeout(Duration::from_secs(3), responder_sync)
            .await
            .expect("peer sync exits after endpoint shutdown")
            .expect("peer sync task joins")
            .expect("peer sync exits cleanly");
        responder_fs
            .write("still-usable.txt", b"ok")
            .await
            .expect("peer filesystem remains usable");
        assert_eq!(
            responder_fs
                .read("still-usable.txt")
                .await
                .expect("read peer-local file"),
            b"ok"
        );
        let _ = initiator_sync.await;
        responder.close().await;
        std::fs::remove_dir_all(initiator_root).expect("remove initiator data");
        std::fs::remove_dir_all(responder_root).expect("remove responder data");
    })
    .await
    .expect("live multi-chunk shutdown test timed out");
}

#[tokio::test]
async fn filesystem_iroh_round_deadline_closes_stalled_streams() {
    use file_system::{Error, OrderedFrames};
    use iroh::endpoint::QuicTransportConfig;
    use ofdb_kv::history::{Message as KvMessage, encode_frame};
    use tokio::time::{advance, pause, resume, timeout};

    const ALPN: &[u8] = b"filesystem-round-deadline";
    let lookup = MemoryLookup::new();
    // The round deadline must fire independently of QUIC's idle timeout.
    let transport_config = QuicTransportConfig::builder()
        .max_idle_timeout(None)
        .build();
    let server = Endpoint::builder(presets::Minimal)
        .alpns(vec![ALPN.to_vec()])
        .transport_config(transport_config.clone())
        .address_lookup(lookup.clone())
        .bind()
        .await
        .expect("bind responder");
    lookup.add_endpoint_info(server.addr());
    let client = Endpoint::builder(presets::Minimal)
        .transport_config(transport_config)
        .address_lookup(lookup)
        .bind()
        .await
        .expect("bind initiator");
    let (client_link, server_link) = timeout(Duration::from_secs(10), async {
        tokio::join!(client.connect(server.id(), ALPN), async {
            server
                .accept()
                .await
                .expect("incoming")
                .accept()
                .expect("accept")
                .await
        })
    })
    .await
    .expect("connect deadline");
    let client_link = client_link.expect("connect initiator");
    let server_link = server_link.expect("connect responder");

    for initiator in [true, false] {
        let resource = IrohResourceDescriptor {
            owner_subject: "deadline-owner".into(),
            application_id: "deadline-app".into(),
            filesystem_id: Uuid::now_v7().to_string(),
        };
        let outbound = IrohFileTransport::open_authorized(&client_link, resource, |_| async {
            Access::Granted
        })
        .await
        .expect("open authorized stream");
        let (send, recv) = server_link.accept_bi().await.expect("accept stream");
        let (inbound, _) =
            accept_transport(&server_link, send, recv, |_| async { Access::Granted })
                .await
                .expect("accept authorized stream");
        let (active, stalled_peer, active_id) = if initiator {
            (outbound, inbound, client.id())
        } else {
            (inbound, outbound, server.id())
        };
        let replica_root = root();
        let fs = FileSystem::open(&replica_root, active_id)
            .await
            .expect("open replica");
        let observed = active.clone();
        let session = tokio::spawn(async move { active.run_sync(&fs, allow_all()).await });
        let config = ofdb_kv::SyncConfig {
            max_frame_bytes: ofdb_kv::MAX_SYNC_FRAME_BYTES - super::METADATA_ENVELOPE_BYTES,
            ..ofdb_kv::SyncConfig::default()
        };
        let hello = encode_frame(
            &KvMessage::Selection {
                all: true,
                limits: config,
            },
            config,
        )
        .expect("encode selection");

        if !initiator {
            tokio::task::yield_now().await;
            pause();
            advance(Duration::from_secs(121)).await;
            resume();
            assert!(!session.is_finished(), "idle responder keeps its stream");
            stalled_peer
                .send(hello.clone())
                .await
                .expect("start responder round");
        }
        assert_eq!(
            timeout(Duration::from_secs(5), stalled_peer.receive(hello.len()))
                .await
                .expect("hello deadline")
                .expect("round hello"),
            hello
        );

        pause();
        advance(Duration::from_secs(121)).await;
        resume();
        let result = timeout(Duration::from_secs(3), session)
            .await
            .expect("stalled round ends")
            .expect("join session");
        assert!(
            matches!(result, Err(Error::Io(error)) if error.kind() == std::io::ErrorKind::TimedOut)
        );
        assert!(matches!(observed.check(), Err(Error::Offline)));
        std::fs::remove_dir_all(replica_root).expect("remove replica");
    }
}
