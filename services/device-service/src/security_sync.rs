/// Device records belong to the Installation Device authority, never the identity store.
pub const PUBLIC_DEVICE_TABLES: &[&str] = &["devices"];

#[must_use]
pub fn public_device_columns(table: &str) -> Option<&'static [&'static str]> {
    Some(match table {
        "devices" => &[
            "id",
            "name",
            "public_key",
            "address",
            "admin_allowed",
            "state",
            "approved_at",
            "revoked_at",
            "created_at",
            "updated_at",
        ],
        _ => return None,
    })
}

#[must_use]
pub fn permits_device_table(table: &str) -> bool {
    PUBLIC_DEVICE_TABLES.contains(&table)
}

#[cfg(test)]
mod tests {
    use crate::security_sync::permits_device_table;

    #[cfg(feature = "ofdb")]
    #[tokio::test]
    async fn public_device_columns_match_only_the_installation_device_schema() {
        let database = ofdb_sql::Database::in_memory();
        crate::ofdb::schema::up(&database)
            .await
            .expect("declare policy schema");
        for table in crate::security_sync::PUBLIC_DEVICE_TABLES {
            let expected = crate::security_sync::public_device_columns(table)
                .expect("explicitly reviewed policy table");
            let result = database
                .client()
                .translate_and_execute(
                    &alloc::format!("SELECT * FROM {table} LIMIT 0"),
                    &ofdb_sql::SqlTranslator,
                )
                .await
                .expect("public schema columns");
            assert_eq!(result[0].columns.len(), expected.len());
            assert!(
                result[0]
                    .columns
                    .iter()
                    .all(|column| expected.contains(&column.name.as_str()))
            );
        }
        assert_eq!(
            crate::security_sync::public_device_columns("local_client_secret_verifiers"),
            None
        );
        assert!(crate::security_sync::public_device_columns("devices").is_some());
        assert_eq!(
            crate::security_sync::public_device_columns("local_device_enrollments"),
            None
        );
        assert_eq!(crate::security_sync::public_device_columns("unknown"), None);
    }

    #[test]
    fn device_sync_is_installation_scoped_and_has_no_selection_tables() {
        assert!(permits_device_table("devices"));
        assert!(!permits_device_table("role_permissions"));
        for table in [
            "device_selection_policies",
            "device_resource_selections",
            "device_selection_denials",
            "local_device_copy_cleanup",
            "roles",
            "permissions",
            "application_user_roles",
            "users",
            "clients",
            "keys",
            "oauth2_refresh_tokens",
            "local_client_secret_verifiers",
            "local_user_password_verifiers",
            "local_device_enrollments",
            "local_device_pairing_requests",
            "unknown",
        ] {
            assert!(!permits_device_table(table));
        }
    }
}
