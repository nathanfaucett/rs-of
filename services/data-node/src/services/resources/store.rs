use std::{io, sync::Arc};

use file_system::FileSystemId;
use iroh::EndpointId;
use of_model::{
    id::Id,
    server::storage::residency::ResidencyMode,
    storage::{
        database_resource::DatabaseResource, resource_catalog::ResourceKind,
        session::StorageSession,
    },
};
use serde::Serialize;
use storage_service::{
    ResourceOwner, ScopedStorageService, database_runtime::DatabaseRuntime,
    scoped_file_system::ScopedFileSystemRuntime,
};

use super::{
    api::{Operation, Resolved},
    checkpoints::MetadataCheckpoints,
};

type Files = ScopedFileSystemRuntime<EndpointId>;

/// The Resources of one Node, as the Storage service may use them.
pub struct ResourceStore {
    pub(super) databases: Option<Arc<DatabaseRuntime>>,
    pub(super) files: Option<Arc<Files>>,
    pub(super) checkpoints: MetadataCheckpoints,
}

fn unavailable() -> io::Error {
    io::Error::other("this Node does not serve that Resource kind")
}

fn file_system_id(id: Id) -> io::Result<FileSystemId> {
    FileSystemId::parse(&id.to_string()).map_err(|error| io::Error::other(format!("{error:?}")))
}

fn encode(value: impl Serialize) -> io::Result<Vec<u8>> {
    serde_json::to_vec(&value).map_err(io::Error::other)
}

impl ResourceStore {
    #[must_use]
    pub fn new(databases: Option<Arc<DatabaseRuntime>>, files: Option<Arc<Files>>) -> Self {
        Self {
            databases,
            files,
            checkpoints: MetadataCheckpoints::default(),
        }
    }

    pub(super) fn databases(&self) -> io::Result<&DatabaseRuntime> {
        self.databases.as_deref().ok_or_else(unavailable)
    }

    pub(super) fn files(&self) -> io::Result<&Arc<Files>> {
        self.files.as_ref().ok_or_else(unavailable)
    }

    /// Runs one operation and returns its JSON reply.
    pub(super) async fn call(&self, operation: Operation) -> io::Result<Vec<u8>> {
        match operation {
            Operation::Resolve(call) => encode(
                self.resolve(call.kind, call.id, call.application_id, &call.caller)
                    .await?,
            ),
            Operation::Create(call) => {
                encode(self.create(&call.owner, call.kind, call.name).await?)
            }
            Operation::Ensure(call) => encode(
                self.ensure(&call.owner, call.kind, call.key, call.name)
                    .await?,
            ),
            Operation::FindByCreationKey(call) => encode(
                self.databases()?
                    .get_by_creation_key(&call.owner, &call.key)?,
            ),
            Operation::List(call) => encode(self.list(&call.owner, call.kind).await?),
            Operation::Delete(call) => encode(self.delete(&call.owner, call.kind, call.id).await?),
            Operation::Watermark(call) => {
                encode(self.watermark(&call.owner, call.kind, call.id).await?)
            }
            Operation::GetResidency(call) => encode(
                self.residency(&call.owner, file_system_id(call.id)?)
                    .await?,
            ),
            Operation::Files(call) => {
                let service = ScopedStorageService::open_resource(
                    self.files()?,
                    call.owner,
                    file_system_id(call.id)?,
                )
                .await
                .map_err(|error| io::Error::other(error.to_string()))?;
                encode(service.execute_session(call.request).await)
            }
            grant => self.grant(grant),
        }
    }

    fn grant(&self, operation: Operation) -> io::Result<Vec<u8>> {
        let grants = self.databases()?.catalog().grants();
        match operation {
            Operation::PutGrant(call) => {
                encode(grants.put(call.application_id, call.kind, call.id, &call.grant)?)
            }
            Operation::GetGrant(call) => {
                encode(grants.get(call.application_id, call.kind, call.id, &call.member)?)
            }
            Operation::GrantsOnResource(call) => {
                encode(grants.for_resource(call.application_id, call.kind, call.id)?)
            }
            Operation::GrantsToMember(call) => {
                encode(grants.for_member(call.application_id, call.kind, &call.member)?)
            }
            Operation::SubmitGrantKey(call) => encode(grants.submit_public_key(
                call.application_id,
                call.kind,
                call.id,
                &call.member,
                call.key,
            )?),
            Operation::WrapGrant(call) => encode(grants.wrap(
                call.application_id,
                call.kind,
                call.id,
                &call.member,
                call.key,
            )?),
            Operation::ClaimGrant(call) => {
                encode(grants.claim(call.application_id, call.kind, call.id, &call.member)?)
            }
            Operation::RemoveGrant(call) => {
                encode(grants.remove(call.application_id, call.kind, call.id, &call.member)?)
            }
            _ => unreachable!("catalog operations are handled before grants"),
        }
    }

    /// Finds a live Resource of the Application that the caller owns or has a grant for.
    async fn resolve(
        &self,
        kind: ResourceKind,
        id: Id,
        application: Id,
        caller: &str,
    ) -> io::Result<Option<Resolved>> {
        let owner = match kind {
            ResourceKind::Sql | ResourceKind::Kv => {
                self.databases()?.catalog().owner_scope(kind, id)?
            }
            ResourceKind::FileSystem => match file_system_id(id) {
                Ok(id) => self
                    .files()?
                    .owner_scope(id)
                    .await
                    .map_err(io::Error::other)?,
                Err(_) => None,
            },
        };
        let Some(owner) = owner.filter(|owner| owner.application_id == application) else {
            return Ok(None);
        };
        let name = match kind {
            ResourceKind::Sql => self.databases()?.get(&owner, id)?.map(|entry| entry.name),
            ResourceKind::Kv => self
                .databases()?
                .get_kv(&owner, id)?
                .map(|entry| entry.name),
            ResourceKind::FileSystem => self
                .files()?
                .catalog_entry(&owner, file_system_id(id)?)
                .await
                .map_err(io::Error::other)?
                .filter(|entry| !entry.deleted)
                .map(|entry| entry.resource.name),
        };
        let Some(name) = name else {
            return Ok(None);
        };
        if owner.user_sub == caller {
            return Ok(Some(Resolved {
                owner,
                role: None,
                name,
            }));
        }
        let Some(databases) = &self.databases else {
            return Ok(None);
        };
        let grant = databases
            .catalog()
            .grants()
            .get(application, kind, id, caller)?;
        Ok(grant.map(|grant| Resolved {
            owner,
            role: Some(grant.role),
            name,
        }))
    }

    async fn create(
        &self,
        owner: &ResourceOwner,
        kind: ResourceKind,
        name: Option<String>,
    ) -> io::Result<DatabaseResource> {
        match kind {
            ResourceKind::Sql => self
                .databases()?
                .create(owner, name)
                .map(|(resource, _)| resource),
            ResourceKind::Kv => self
                .databases()?
                .create_kv(owner, name)
                .map(|(resource, _)| resource),
            ResourceKind::FileSystem => self
                .files()?
                .create_resource(owner, name)
                .await
                .map(resource)
                .map_err(io::Error::other),
        }
    }

    async fn list(
        &self,
        owner: &ResourceOwner,
        kind: ResourceKind,
    ) -> io::Result<Vec<DatabaseResource>> {
        match kind {
            ResourceKind::Sql => self.databases()?.list(owner),
            ResourceKind::Kv => self.databases()?.list_kv(owner),
            ResourceKind::FileSystem => Ok(self
                .files()?
                .list_registered_resources(owner)
                .await
                .map_err(io::Error::other)?
                .into_iter()
                .map(resource)
                .collect()),
        }
    }

    async fn watermark(
        &self,
        owner: &ResourceOwner,
        kind: ResourceKind,
        id: Id,
    ) -> io::Result<Option<String>> {
        match kind {
            ResourceKind::Sql => self
                .databases()?
                .open_existing_for_pull(owner, id)?
                .map_or(Ok(None), |database| {
                    database.change_watermark().map_err(io::Error::other)
                }),
            ResourceKind::Kv => Err(io::ErrorKind::Unsupported.into()),
            ResourceKind::FileSystem => self
                .file_system_watermark(owner, file_system_id(id)?)
                .await
                .map(Some),
        }
    }

    async fn file_system_watermark(
        &self,
        owner: &ResourceOwner,
        id: FileSystemId,
    ) -> io::Result<String> {
        let files = self.files()?;
        let watermark = files
            .open_resource(owner, id)
            .await
            .map_err(io::Error::other)?
            .change_watermark()
            .await
            .map_err(io::Error::other)?;
        files
            .require_local_copy(owner, id)
            .map_err(io::Error::other)?;
        Ok(watermark)
    }

    async fn ensure(
        &self,
        owner: &ResourceOwner,
        kind: ResourceKind,
        key: String,
        name: Option<String>,
    ) -> io::Result<DatabaseResource> {
        match kind {
            ResourceKind::Sql => self.databases()?.ensure(owner, &key, name),
            ResourceKind::FileSystem => self
                .files()?
                .ensure_resource_by_name(owner, key)
                .await
                .map(resource),
            ResourceKind::Kv => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    async fn delete(&self, owner: &ResourceOwner, kind: ResourceKind, id: Id) -> io::Result<bool> {
        match kind {
            ResourceKind::Sql => self.databases()?.delete(owner, id),
            ResourceKind::Kv => self.databases()?.delete_kv(owner, id),
            ResourceKind::FileSystem => self
                .files()?
                .delete_resource(owner, file_system_id(id)?)
                .await
                .map_err(io::Error::other),
        }
    }

    async fn residency(
        &self,
        owner: &ResourceOwner,
        id: FileSystemId,
    ) -> io::Result<ResidencyMode> {
        let files = self.files()?;
        let copy = || {
            files
                .require_local_copy(owner, id)
                .map_err(|error| io::Error::new(io::ErrorKind::PermissionDenied, error))
        };
        copy()?;
        let opened = files
            .open_resource(owner, id)
            .await
            .map_err(io::Error::other)?;
        let mode = match opened.residency("").map_err(io::Error::other)? {
            file_system::Residency::Full => ResidencyMode::Full,
            file_system::Residency::Passthrough => ResidencyMode::Passthrough,
        };
        copy()?;
        Ok(mode)
    }
}

fn resource(entry: file_system::FileSystemResource) -> DatabaseResource {
    DatabaseResource {
        id: entry.id.as_uuid(),
        name: entry.name,
    }
}
