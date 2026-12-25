# S3 content adapter

Native service hosts can pass `S3ContentAdapter` to the
[File System content adapter operations](../file-system/README.md#external-content-adapters).
Build the `AmazonS3` client with `object_store` in the host and use a dedicated
bucket prefix for each File System. Replicas of that File System use the same
prefix. The host owns the bucket, credentials, encryption settings, and object
retention policy. The File System keeps its catalog and metadata locally.

Each object key contains the prefix, File ID, and Content Revision. The provider
must support single-request, atomic S3 PUT and conditional creation with
`If-None-Match: *`. A retry accepts an existing object only if its bytes match.
Each operation has a byte limit and a deadline. A failed download discards its
buffer. The File System checks the digest before retaining content. A lost PUT
response can leave a complete object for retry. Single-request uploads leave no
multipart uploads to abort.

Keep objects while any replica can request their revisions. Remove obsolete
objects through the host's retention policy. Local replica deletion or stage
cleanup does not delete bucket objects. No persisted metadata or wire format
changes are required.

Run the protocol and interruption tests with Moto server and boto3 installed:

```sh
python3 fs/file-system-s3/tests/run_moto.py
```
