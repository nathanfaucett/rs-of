use std::ops::Bound;

use automerge::{ActorId, AutoCommit, ROOT, ReadDoc, transaction::Transactable};
use btree::{BTree, BTreeRead, BTreeTransaction, InMemoryBTree};
use btree_automerge::{
    AutomergeBTree, AutomergeChangeStore, DocumentChangeKey, DocumentId, DocumentType, hash_heads,
};
use futures::{StreamExt, executor::block_on, pin_mut};

fn inner_tree() -> InMemoryBTree<DocumentChangeKey, Vec<u8>> {
    InMemoryBTree::new()
}

fn actor(byte: u8) -> ActorId {
    ActorId::from(vec![byte; 16])
}

#[test]
fn missing_document_returns_none() {
    block_on(async {
        let tree = AutomergeBTree::new(inner_tree(), actor(1));

        assert!(tree.get(&DocumentId::from([1])).await.unwrap().is_none());
    });
}

#[test]
fn summaries_sort_before_snapshot_and_incremental_and_do_not_hide_document() {
    block_on(async {
        let inner = inner_tree();
        let id = DocumentId::from([1]);
        let mut document = AutoCommit::new().with_actor(actor(1));
        let summary = DocumentChangeKey::new_summary(id.clone());
        let snapshot = DocumentChangeKey::new_snapshot(id.clone(), [0; 32]);
        let incremental = DocumentChangeKey::new_incremental(id.clone(), [1; 32]);

        let mut tx = inner.transaction().await.unwrap();
        tx.insert(summary.clone(), b"summary-bytes".to_vec())
            .await
            .unwrap();
        tx.insert(snapshot, document.save()).await.unwrap();
        document.put(ROOT, "value", "changed").unwrap();
        tx.insert(incremental, document.save_incremental())
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let tree = AutomergeBTree::new(inner.clone(), actor(2));
        let loaded = tree.get(&id).await.unwrap().unwrap();
        let (value, _) = loaded.get(ROOT, "value").unwrap().unwrap();
        assert_eq!(value.to_string(), "\"changed\"");

        let range_id = id.clone();
        let raw = inner.range(DocumentChangeKey::range_for(&range_id));
        pin_mut!(raw);
        assert_eq!(
            raw.next().await.unwrap().unwrap().0.r#type(),
            DocumentType::Summary
        );
        assert_eq!(
            raw.next().await.unwrap().unwrap().0.r#type(),
            DocumentType::Snapshot
        );
        assert_eq!(
            raw.next().await.unwrap().unwrap().0.r#type(),
            DocumentType::Incremental
        );
        assert!(raw.next().await.is_none());

        assert_eq!(
            DocumentChangeKey::decode_ordered(&summary.encode_ordered()).unwrap(),
            summary
        );
    });
}

#[test]
fn change_store_range_honors_included_and_excluded_bounds() {
    block_on(async {
        let inner = InMemoryBTree::<Vec<u8>, Vec<u8>>::new();
        let ids = [vec![1], vec![2], vec![3]];
        let mut tx = inner.transaction().await.unwrap();
        for id in &ids {
            tx.insert(
                DocumentChangeKey::new_snapshot(id.clone(), [0; 32]).encode_ordered(),
                Vec::new(),
            )
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();

        let store = AutomergeChangeStore::new(inner);
        let entries = store.range(
            DocumentChangeKey::min_for_id(ids[1].clone())
                ..=DocumentChangeKey::max_for_id(ids[1].clone()),
        );
        pin_mut!(entries);
        assert_eq!(entries.next().await.unwrap().unwrap().0.id(), &ids[1]);
        assert!(entries.next().await.is_none());

        let entries = store.range((
            Bound::Excluded(DocumentChangeKey::max_for_id(ids[0].clone())),
            Bound::Excluded(DocumentChangeKey::min_for_id(ids[2].clone())),
        ));
        pin_mut!(entries);
        assert_eq!(entries.next().await.unwrap().unwrap().0.id(), &ids[1]);
        assert!(entries.next().await.is_none());
    });
}

#[test]
fn multiple_sequential_updates_reconstruct_after_reopening() {
    block_on(async {
        let inner = inner_tree();
        let tree = AutomergeBTree::new(inner.clone(), actor(1));
        let id = DocumentId::from([1]);

        let mut tx = tree.transaction().await.unwrap();
        Box::pin(tx.insert(id.clone(), AutoCommit::new().with_actor(actor(1))))
            .await
            .unwrap();
        tx.commit().await.unwrap();

        for value in ["first", "second", "third"] {
            let mut tx = tree.transaction().await.unwrap();
            Box::pin(tx.update(id.clone(), |document| {
                document.put(ROOT, "value", value).unwrap();
                Ok(())
            }))
            .await
            .unwrap();
            tx.commit().await.unwrap();
        }

        let reopened = AutomergeBTree::new(inner, actor(2));
        let document = reopened.get(&id).await.unwrap().unwrap();
        let (value, _) = document.get(ROOT, "value").unwrap().unwrap();
        assert_eq!(value.to_string(), "\"third\"");
    });
}

#[test]
fn distinct_tree_actors_emit_distinct_change_actors_on_same_document_id() {
    block_on(async {
        let inner = inner_tree();
        let id = DocumentId::from([42; 16]);
        let left_actor = actor(10);
        let right_actor = actor(20);

        let left_tree = AutomergeBTree::new(inner.clone(), left_actor.clone());
        let right_tree = AutomergeBTree::new(inner.clone(), right_actor.clone());

        let mut tx = left_tree.transaction().await.unwrap();
        Box::pin(tx.update(id.clone(), |doc| {
            doc.put(ROOT, "left", "a").unwrap();
            Ok(())
        }))
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let mut tx = right_tree.transaction().await.unwrap();
        Box::pin(tx.update(id.clone(), |doc| {
            doc.put(ROOT, "right", "b").unwrap();
            Ok(())
        }))
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let mut doc = left_tree.get(&id).await.unwrap().unwrap();
        let actors: Vec<_> = doc
            .get_changes(&[])
            .into_iter()
            .map(|c| c.actor_id().clone())
            .collect();
        assert_eq!(actors, vec![left_actor, right_actor]);
    });
}

#[test]
fn concurrent_incrementals_reconstruct_both_changes() {
    block_on(async {
        let inner = inner_tree();
        let id = DocumentId::from([7]);
        let mut base = AutoCommit::new();
        base.put(ROOT, "base", true).unwrap();
        let snapshot = base.save();
        let mut left = AutoCommit::load(&snapshot)
            .unwrap()
            .with_actor(ActorId::from(vec![1]));
        let mut right = AutoCommit::load(&snapshot)
            .unwrap()
            .with_actor(ActorId::from(vec![2]));
        left.put(ROOT, "left", true).unwrap();
        right.put(ROOT, "right", true).unwrap();
        let left_heads = hash_heads(left.get_heads());
        let right_heads = hash_heads(right.get_heads());
        let mut tx = inner.transaction().await.unwrap();
        tx.insert(
            DocumentChangeKey::new_snapshot(id.clone(), hash_heads(base.get_heads())),
            snapshot,
        )
        .await
        .unwrap();
        tx.insert(
            DocumentChangeKey::new_incremental(id.clone(), left_heads),
            left.save_incremental(),
        )
        .await
        .unwrap();
        tx.insert(
            DocumentChangeKey::new_incremental(id.clone(), right_heads),
            right.save_incremental(),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let document = AutomergeBTree::new(inner, actor(3))
            .get(&id)
            .await
            .unwrap()
            .unwrap();
        assert!(document.get(ROOT, "base").unwrap().is_some());
        assert!(document.get(ROOT, "left").unwrap().is_some());
        assert!(document.get(ROOT, "right").unwrap().is_some());
    });
}

#[test]
fn compaction_preserves_summary_and_does_not_self_delete_matching_heads() {
    block_on(async {
        let inner = inner_tree();
        let tree = AutomergeBTree::new(inner.clone(), actor(1));
        let id = DocumentId::from([1]);

        let mut tx = tree.transaction().await.unwrap();
        Box::pin(tx.insert(id.clone(), AutoCommit::new().with_actor(actor(1))))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let mut tx = tree.transaction().await.unwrap();
        Box::pin(tx.update(id.clone(), |document| {
            document.put(ROOT, "value", "compacted").unwrap();
            Ok(())
        }))
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let mut inner_tx = inner.transaction().await.unwrap();
        inner_tx
            .insert(
                DocumentChangeKey::new_summary(id.clone()),
                b"keep-me".to_vec(),
            )
            .await
            .unwrap();
        inner_tx.commit().await.unwrap();

        let mut document = tree.get(&id).await.unwrap().unwrap();
        let mut tx = inner.transaction().await.unwrap();
        let saved = btree_automerge::run_compaction(&mut tx, &id, &mut document)
            .await
            .unwrap();
        assert!(saved > 0);
        tx.commit().await.unwrap();

        let mut tx = inner.transaction().await.unwrap();
        btree_automerge::run_compaction(&mut tx, &id, &mut document)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let document = tree.get(&id).await.unwrap().unwrap();
        let (value, _) = document.get(ROOT, "value").unwrap().unwrap();
        assert_eq!(value.to_string(), "\"compacted\"");

        let entries = inner.range(DocumentChangeKey::range_for(&id));
        pin_mut!(entries);
        let mut types = Vec::new();
        while let Some(entry) = entries.next().await {
            let (key, val) = entry.unwrap();
            if key.r#type() == DocumentType::Summary {
                assert_eq!(val, b"keep-me");
            }
            types.push(key.r#type());
        }
        assert_eq!(types, [DocumentType::Summary, DocumentType::Snapshot]);
    });
}

#[test]
fn update_compacts_only_when_delta_count_exceeds_one_and_threshold_crossed() {
    block_on(async {
        let inner = inner_tree();
        let tree = AutomergeBTree::with_compaction(inner.clone(), actor(1), 2, 1);
        let id = DocumentId::from([9]);

        let mut doc = AutoCommit::new().with_actor(actor(1));
        doc.put(ROOT, "value", "initial").unwrap();
        let mut tx = tree.transaction().await.unwrap();
        Box::pin(tx.insert(id.clone(), doc)).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = tree.transaction().await.unwrap();
        Box::pin(tx.update(id.clone(), |document| {
            document.put(ROOT, "value", "second").unwrap();
            Ok(())
        }))
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let entries = inner.range(DocumentChangeKey::range_for(&id));
        pin_mut!(entries);
        let mut types = Vec::new();
        while let Some(entry) = entries.next().await {
            types.push(entry.unwrap().0.r#type());
        }
        assert_eq!(types, [DocumentType::Snapshot]);

        let single_inner = inner_tree();
        let single_tree = AutomergeBTree::with_compaction(single_inner.clone(), actor(1), 100, 1);
        let mut tx = single_tree.transaction().await.unwrap();
        Box::pin(tx.update(id.clone(), |document| {
            document.put(ROOT, "value", "large-single").unwrap();
            Ok(())
        }))
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let entries = single_inner.range(DocumentChangeKey::range_for(&id));
        pin_mut!(entries);
        let mut types = Vec::new();
        while let Some(entry) = entries.next().await {
            types.push(entry.unwrap().0.r#type());
        }
        assert_eq!(types, [DocumentType::Snapshot]);
    });
}

#[test]
fn bounded_document_range_respects_excluded_and_included_ids() {
    block_on(async {
        let tree = AutomergeBTree::new(inner_tree(), actor(1));
        for id in [vec![1], vec![2], vec![3]] {
            let mut tx = tree.transaction().await.unwrap();
            Box::pin(tx.insert(id, AutoCommit::new())).await.unwrap();
            tx.commit().await.unwrap();
        }

        let documents = tree.range((
            Bound::Excluded(DocumentId::from([1])),
            Bound::Included(DocumentId::from([3])),
        ));
        pin_mut!(documents);
        assert_eq!(documents.next().await.unwrap().unwrap().0, [2]);
        assert_eq!(documents.next().await.unwrap().unwrap().0, [3]);
        assert!(documents.next().await.is_none());
    });
}

#[test]
fn remove_range_skips_malformed_documents_and_removes_their_changes() {
    block_on(async {
        let inner = inner_tree();
        let malformed_id = DocumentId::from([1]);
        let valid_id = DocumentId::from([2]);
        let malformed_key = DocumentChangeKey::new_incremental(malformed_id.clone(), [0; 32]);
        let valid_key = DocumentChangeKey::new_snapshot(valid_id.clone(), [1; 32]);
        let mut document = AutoCommit::new();

        let mut inner_tx = inner.transaction().await.unwrap();
        inner_tx
            .insert(malformed_key.clone(), vec![0])
            .await
            .unwrap();
        inner_tx
            .insert(valid_key.clone(), document.save())
            .await
            .unwrap();
        inner_tx.commit().await.unwrap();

        let tree = AutomergeBTree::new(inner.clone(), actor(1));
        let mut tx = tree.transaction().await.unwrap();
        {
            let stream = tx.remove_range(malformed_id.clone()..=valid_id.clone());
            pin_mut!(stream);

            stream.next().await.unwrap().unwrap_err();
            assert_eq!(stream.next().await.unwrap().unwrap().0, valid_id);
            assert!(stream.next().await.is_none());
        };
        tx.commit().await.unwrap();

        assert_eq!(inner.get(&malformed_key).await.unwrap(), None);
        assert_eq!(inner.get(&valid_key).await.unwrap(), None);
    });
}
