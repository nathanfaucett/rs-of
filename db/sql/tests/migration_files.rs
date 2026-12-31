#![cfg(all(feature = "sql", feature = "in-memory"))]

use futures::executor::block_on;
use ofdb_sql::{Database, ErrorKind, Migration, MigrationPhase, migrations};

#[test]
fn listed_files_run_in_numeric_version_order() {
    block_on(async {
        let client = Database::in_memory().client();
        let files = migrations![
            "fixtures/migrations/10_add_label.sql",
            "fixtures/migrations/2_create_entries.sql",
        ]
        .expect("valid file names");
        assert_eq!(
            files,
            [
                Migration::new(
                    2,
                    "create_entries",
                    "CREATE TABLE entries (id INTEGER PRIMARY KEY, text TEXT);\n"
                ),
                Migration::new(
                    10,
                    "add_label",
                    "ALTER TABLE entries ADD COLUMN label TEXT DEFAULT 'untitled';\n"
                ),
            ]
        );
        let result = client.migrate(&files).await.expect("run files");
        assert_eq!(result.applied_versions, [2, 10]);
        assert_eq!(result.current_version, 10);
        client
            .execute_sql("SELECT id, text, label FROM entries", None)
            .await
            .expect("both files ran");
    });
}

#[test]
fn an_empty_file_list_is_an_empty_plan() {
    assert_eq!(migrations![].expect("empty list"), []);
}

#[test]
fn invalid_file_names_are_rejected() {
    for path in [
        "",
        "migrations/",
        "create_entries.sql",
        "_create_entries.sql",
        "0_create_entries.sql",
        "0000_create_entries.sql",
        "+1_create_entries.sql",
        "-1_create_entries.sql",
        "4294967296_create_entries.sql",
        "1.sql",
        "1_.sql",
        "1_Create.sql",
        "1_create-entries.sql",
        "1_create entries.sql",
        "1_é.sql",
        "1_create_entries",
        "1_create_entries.SQL",
        "1_create_entries.sql.sql",
        "1_create_entries.sql/other",
    ] {
        let error = Migration::from_files([(path, "SELECT 1")]).expect_err(path);
        assert_eq!(error.version, None, "{path}");
        assert_eq!(error.phase, MigrationPhase::Plan, "{path}");
        assert_eq!(error.source.kind, ErrorKind::Validation, "{path}");
        assert_eq!(
            error.source.to_string(),
            format!("invalid migration file name: {path}")
        );
    }
}

#[test]
fn boundary_versions_and_descriptions_are_accepted() {
    let files = Migration::from_files([
        ("./deep/path/4294967295_v2__x_.sql", "SELECT 2"),
        ("0001_a.sql", "SELECT 1"),
    ])
    .expect("valid file names");
    assert_eq!(
        files,
        [
            Migration::new(1, "a", "SELECT 1"),
            Migration::new(u32::MAX, "v2__x_", "SELECT 2"),
        ]
    );
}

#[test]
fn duplicate_versions_are_rejected_across_spellings_and_directories() {
    let error = Migration::from_files([
        ("a/0002_first.sql", "SELECT 1"),
        ("1_start.sql", "SELECT 1"),
        ("b/2_second.sql", "SELECT 1"),
    ])
    .expect_err("duplicate version");
    assert_eq!(error.version, Some(2));
    assert_eq!(error.phase, MigrationPhase::Plan);
    assert_eq!(error.source.kind, ErrorKind::Validation);
}
