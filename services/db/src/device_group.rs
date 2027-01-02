use std::collections::{BTreeMap, BTreeSet};

use ofdb_sql::{Database, HistoryRecord, QueryParams, Transaction, Value};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Protocol<'a> {
    /// SQL text of each migration file, by file name.
    #[serde(borrow)]
    pub migrations: BTreeMap<&'a str, &'a str>,
    pub devices: &'a str,
    pub removals: &'a str,
    pub add: &'a str,
    pub rename: &'a str,
    pub rule: &'a str,
    pub remove: &'a str,
    #[serde(borrow)]
    records: Vec<Record<'a>>,
}

#[derive(Debug, Deserialize)]
struct Record<'a> {
    table: &'a str,
    identity: &'a str,
    stable: Vec<&'a str>,
    envelope: Vec<&'a str>,
}

impl Protocol<'_> {
    #[must_use]
    pub fn records(&self) -> Vec<HistoryRecord<'_>> {
        self.records
            .iter()
            .map(|r| HistoryRecord {
                table: r.table,
                identity: r.identity,
                stable: &r.stable,
                envelope: &r.envelope,
                resolve_by: &[],
            })
            .collect()
    }
}

/// # Panics
/// Panics if the embedded protocol file is invalid.
#[must_use]
pub fn protocol() -> Protocol<'static> {
    serde_json::from_str(include_str!("../../../packages/sdk/src/device-group.json"))
        .expect("embedded Device Group protocol must be valid")
}

#[derive(Debug)]
pub struct Device {
    pub key: String,
    pub name: String,
    pub applications: Vec<String>,
    pub users: Vec<String>,
}

impl Device {
    #[must_use]
    pub fn permits(&self, application: &str, owner: &str) -> bool {
        (self.applications.is_empty() || self.applications.iter().any(|id| id == application))
            && (self.users.is_empty() || self.users.iter().any(|id| id == owner))
    }
    #[must_use]
    pub const fn full(&self) -> bool {
        self.applications.is_empty() && self.users.is_empty()
    }
}

#[derive(Default, Debug)]
pub struct Group {
    devices: BTreeMap<String, Device>,
    removals: BTreeSet<String>,
}

async fn rows(client: &mut Transaction, sql: &str) -> Result<Vec<Vec<Value>>, String> {
    Ok(client
        .execute_sql(sql, None)
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .flat_map(|r| r.rows)
        .map(|r| r.values)
        .collect())
}

fn ids(encoded: &str) -> Result<Vec<String>, String> {
    let values: Vec<String> = serde_json::from_str(encoded).map_err(|e| e.to_string())?;
    if values.iter().any(String::is_empty) {
        return Err("Empty rule ID".into());
    }
    Ok(values)
}

#[derive(Debug)]
pub enum Change {
    Add(Device),
    Rename(String),
    SetRule {
        applications: Vec<String>,
        users: Vec<String>,
    },
    Remove,
}

#[derive(Clone, Copy, Debug)]
pub enum Data<'a> {
    Group,
    Resource {
        application: &'a str,
        owner: &'a str,
    },
    Service,
}

fn encode(values: &[String]) -> Result<String, String> {
    serde_json::to_string(values).map_err(|e| e.to_string())
}

impl Group {
    /// Checks a directed transfer using both devices' current rules.
    #[must_use]
    pub fn permits(&self, sender: &str, recipient: &str, data: Data<'_>) -> bool {
        if sender == recipient {
            return false;
        }
        let (Some(source), Some(target)) = (self.trusted(sender), self.trusted(recipient)) else {
            return false;
        };
        match data {
            Data::Group => source.full(),
            Data::Service => source.full() && target.full(),
            Data::Resource { application, owner } => {
                source.permits(application, owner) && target.permits(application, owner)
            }
        }
    }

    /// Apply an administrator-authorized change to the Node group.
    /// The service connection must always point to a full member.
    ///
    /// # Errors
    /// Rejects invalid records, reused IDs and changes that would disconnect services.
    pub async fn change(
        db: &Database,
        service_key: &str,
        id: &str,
        change: Change,
    ) -> Result<(), String> {
        let p = protocol();
        let mut tx = db.client().transaction().await.map_err(|e| e.to_string())?;
        let result = async {
            let before = Self::snapshot(&mut tx).await?;
            if !before.devices.is_empty() && !before.trusted(service_key).is_some_and(Device::full)
            {
                return Err("Services require a full Node".into());
            }
            if before.removals.contains(id)
                || before.devices.contains_key(id) == matches!(&change, Change::Add(_))
            {
                return Err("Invalid device ID".into());
            }
            let mut args = vec![id.to_owned()];
            let sql = match change {
                Change::Add(d) => {
                    args.extend([d.key, d.name, encode(&d.applications)?, encode(&d.users)?]);
                    p.add
                }
                Change::Rename(name) => {
                    args.push(name);
                    p.rename
                }
                Change::SetRule {
                    applications,
                    users,
                } => {
                    args.extend([encode(&applications)?, encode(&users)?]);
                    p.rule
                }
                Change::Remove => p.remove,
            };
            let params = QueryParams::Positional(args.into_iter().map(Value::Text).collect());
            tx.execute_sql(sql, Some(&params))
                .await
                .map_err(|e| e.to_string())?;
            let next = Self::snapshot(&mut tx).await?;
            before.validate(&next)?;
            if !next.trusted(service_key).is_some_and(Device::full) {
                return Err("Services require a full Node".into());
            }
            Ok(())
        }
        .await;
        if let Err(error) = result {
            tx.rollback().await.map_err(|e| e.to_string())?;
            return Err(error);
        }
        tx.commit().await.map_err(|e| e.to_string())
    }

    /// Reconcile into a private database. Publication must still fence both snapshots.
    ///
    /// # Errors
    /// Rejects incompatible histories and any loss of a previously observed removal.
    pub async fn stage(local: &Database, remote: &Database) -> Result<Database, String> {
        let p = protocol();
        let before = Self::read(local).await?;
        let incoming = Self::read(remote).await?;
        let candidate = local
            .stage_history(remote, &p.records())
            .await
            .map_err(|e| e.to_string())?
            .into_memory_database()
            .await
            .map_err(|e| e.to_string())?;
        let next = Self::read(&candidate).await?;
        before.validate(&next)?;
        incoming.validate(&next)?;
        Ok(candidate)
    }

    /// Trusted devices by ID.
    pub fn members(&self) -> impl Iterator<Item = (&str, &Device)> {
        self.devices
            .iter()
            .filter(|(id, _)| !self.removals.contains(*id))
            .map(|(id, device)| (id.as_str(), device))
    }

    /// The Node that started the group, also after its removal. IDs are in the order of their
    /// creation.
    #[must_use]
    pub fn first(&self) -> Option<&Device> {
        self.devices.values().next()
    }

    #[must_use]
    pub fn trusted(&self, key: &str) -> Option<&Device> {
        self.members()
            .find(|(_, device)| device.key == key)
            .map(|(_, device)| device)
    }

    /// # Errors
    /// Rejects malformed members, ambiguous active keys and dangling removals.
    pub async fn read(db: &Database) -> Result<Self, String> {
        let mut tx = db.client().transaction().await.map_err(|e| e.to_string())?;
        let result = Self::snapshot(&mut tx).await;
        tx.rollback().await.map_err(|e| e.to_string()).and(result)
    }

    async fn snapshot(client: &mut Transaction) -> Result<Self, String> {
        let p = protocol();
        let mut group = Self::default();
        for row in rows(client, p.devices).await? {
            let [
                Value::Text(id),
                Value::Text(key),
                Value::Text(name),
                Value::Text(apps),
                Value::Text(users),
            ] = row.as_slice()
            else {
                return Err("Invalid device".into());
            };
            if id.is_empty()
                || key.len() != 64
                || !key
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                || group.devices.contains_key(id)
            {
                return Err("Invalid device identity".into());
            }
            group.devices.insert(
                id.clone(),
                Device {
                    key: key.clone(),
                    name: name.clone(),
                    applications: ids(apps)?,
                    users: ids(users)?,
                },
            );
        }
        for row in rows(client, p.removals).await? {
            let [Value::Text(id), Value::Text(marker)] = row.as_slice() else {
                return Err("Invalid removal".into());
            };
            if marker != "yes" || !group.devices.contains_key(id) {
                return Err("Invalid removal".into());
            }
            group.removals.insert(id.clone());
        }
        let mut keys = BTreeSet::new();
        for (id, d) in &group.devices {
            if !group.removals.contains(id) && !keys.insert(&d.key) {
                return Err("Duplicate active key".into());
            }
        }
        Ok(group)
    }

    /// # Errors
    /// Rejects a candidate that rewrites an identity or forgets a removal.
    pub fn validate(&self, next: &Self) -> Result<(), String> {
        if !self.removals.is_subset(&next.removals)
            || self
                .devices
                .iter()
                .any(|(id, d)| next.devices.get(id).is_none_or(|other| other.key != d.key))
        {
            return Err("Invalid group history".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use ofdb_sql::{Database, Migration, QueryParams, Value};
    use serde::Deserialize;

    use super::{Change, Data, Group, protocol};

    #[derive(Deserialize)]
    struct Fixtures {
        initial: Vec<Vec<String>>,
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        title: String,
        rows: Vec<Vec<String>>,
        removed: Vec<String>,
        valid: bool,
        keys: Vec<String>,
    }

    async fn database(rows: Vec<Vec<String>>, removed: Vec<String>) -> Database {
        let db = Database::in_memory();
        let client = db.client();
        let p = protocol();
        let migrations = Migration::from_files(p.migrations).expect("group migrations");
        client.migrate(&migrations).await.expect("group schema");
        for row in rows {
            let params = QueryParams::Positional(row.into_iter().map(Value::Text).collect());
            client
                .execute_sql(p.add, Some(&params))
                .await
                .expect("add member");
        }
        for id in removed {
            let params = QueryParams::Positional(vec![Value::Text(id)]);
            client
                .execute_sql(p.remove, Some(&params))
                .await
                .expect("remove member");
        }
        db
    }

    #[tokio::test]
    async fn both_endpoints_enforce_rules_and_protect_the_service_node() {
        let fixtures: Fixtures = serde_json::from_str(include_str!(
            "../../../packages/sdk/src/device-group.cases.json"
        ))
        .expect("shared cases");
        let db = database(fixtures.initial, vec![]).await;
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let group = Group::read(&db).await.expect("read group");
        assert!(group.permits(&a, &b, Data::Group));
        assert!(!group.permits(&b, &a, Data::Group));
        for (from, to) in [(&a, &b), (&b, &a)] {
            assert!(group.permits(
                from,
                to,
                Data::Resource {
                    application: "app",
                    owner: "owner"
                }
            ));
            assert!(!group.permits(
                from,
                to,
                Data::Resource {
                    application: "app",
                    owner: "other"
                }
            ));
            assert!(!group.permits(from, to, Data::Service));
        }
        assert!(Group::change(&db, &a, "a", Change::Remove).await.is_err());
        Group::change(
            &db,
            &a,
            "b",
            Change::SetRule {
                applications: vec![],
                users: vec![],
            },
        )
        .await
        .expect("widen");
        assert!(
            Group::read(&db)
                .await
                .expect("read")
                .permits(&a, &b, Data::Service)
        );
        Group::change(&db, &a, "b", Change::Remove)
            .await
            .expect("remove");
        assert!(
            !Group::read(&db)
                .await
                .expect("read")
                .permits(&a, &b, Data::Group)
        );
    }

    #[tokio::test]
    async fn reject_deleted_removal_without_mutating_source() {
        let fixtures: Fixtures = serde_json::from_str(include_str!(
            "../../../packages/sdk/src/device-group.cases.json"
        ))
        .expect("shared cases");
        let local = database(fixtures.initial, vec!["a".into()]).await;
        let other = Group::stage(&local, &local).await.expect("copy group");
        other
            .client()
            .execute_sql("DELETE FROM removals WHERE id = 'a'", None)
            .await
            .expect("simulate deleted removal");
        Group::stage(&local, &other)
            .await
            .expect_err("a deleted removal must reject the stage");
        let original = Group::read(&local).await.expect("original");
        assert!(original.removals.contains("a"));
        assert!(original.members().all(|(id, _)| id != "a"));
        assert_eq!(
            original.first().map(|device| &device.key),
            original.devices.get("a").map(|device| &device.key),
            "a removed Node stays the first one"
        );
    }

    #[tokio::test]
    async fn shared_cases() {
        let fixtures: Fixtures = serde_json::from_str(include_str!(
            "../../../packages/sdk/src/device-group.cases.json"
        ))
        .expect("shared cases");
        let db = database(fixtures.initial, vec!["a".into()]).await;
        let before = Group::read(&db).await.expect("initial group");
        for case in fixtures.cases {
            let candidate = database(case.rows, case.removed).await;
            let result = Group::read(&candidate)
                .await
                .and_then(|next| before.validate(&next).map(|()| next));
            assert_eq!(result.is_ok(), case.valid, "{}", case.title);
            if let Ok(next) = result {
                let mut keys = next
                    .devices
                    .values()
                    .filter(|d| {
                        next.trusted(&d.key)
                            .is_some_and(|member| ptr::eq(member, *d))
                    })
                    .map(|d| d.key.clone())
                    .collect::<Vec<_>>();
                keys.sort();
                assert_eq!(keys, case.keys);
                let tablet = &next.devices["b"];
                assert!(tablet.permits("app", "owner"));
                assert!(!tablet.permits("other", "owner"));
                assert!(!tablet.permits("app", "other"));
            }
        }
    }
}
