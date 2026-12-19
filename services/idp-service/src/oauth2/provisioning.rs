use std::io;

use bip32::DerivationPath;
use key::derived_key::DerivedKey;
use key::master_key::MasterKey;

use super::{
    ApplicationRepo, ClientRegistration, ClientRepo, EntityType, Id, JwkPublic, Key, KeyRepo,
    KeyService, OAuth2AuthorizationCodeRepo, OAuth2RefreshTokenRepo, OAuth2Service,
    OAuth2UserConsentRepo, PrivateKeyRepo, UserRepo, verify_password,
};
use crate::oauth2::node_signer::{NodeSignerBinding, public_jwk};
use crate::repo::RepoError;

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[allow(
    clippy::future_not_send,
    reason = "repository futures support single-threaded executors"
)]
impl<A, C, AC, RT, U, G, K, P> OAuth2Service<A, C, AC, RT, U, G, K, P>
where
    A: ApplicationRepo,
    C: ClientRepo,
    AC: OAuth2AuthorizationCodeRepo,
    RT: OAuth2RefreshTokenRepo,
    U: UserRepo,
    G: OAuth2UserConsentRepo,
    K: KeyRepo,
    P: PrivateKeyRepo,
{
    /// The configured issuer identity used to bind retained setup evidence.
    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.oauth_config.issuer
    }

    /// Returns the active Client's internal identity and Application, without credentials.
    ///
    /// # Errors
    /// Returns an error if the active Client cannot be read.
    pub async fn active_client_binding(&self, external: &str) -> io::Result<Option<(Id, Id)>> {
        Ok(self
            .client_repo
            .find_client_by_client_id(external)
            .await
            .map_err(io::Error::other)?
            .map(|client| (client.id, client.application_id)))
    }

    /// Verifies the retained Client secret without exposing its verifier.
    ///
    /// # Errors
    /// Returns an error if the Client is unavailable, or the verifier is invalid or does not match.
    pub async fn verify_local_client_secret(&self, external: &str, secret: &str) -> io::Result<()> {
        let client = self
            .client_repo
            .find_client_by_client_id(external)
            .await
            .map_err(io::Error::other)?
            .ok_or_else(|| invalid("embedded IdP Client is missing or inactive"))?;
        if !verify_password(secret, &client.client_secret_hash).map_err(|error| {
            invalid(&format!(
                "invalid embedded IdP Client secret verifier: {error}"
            ))
        })? {
            return Err(invalid("embedded IdP Client secret does not match"));
        }
        Ok(())
    }

    /// Verifies an existing local operator and, during fresh setup only, creates a missing root.
    ///
    /// # Errors
    /// Returns an error if the User, verifier, or root is missing, invalid, or unavailable.
    pub async fn verify_local_operator(&self, user: Id, name: &str, fresh: bool) -> io::Result<()> {
        if !self
            .user_repo
            .find_user_by_id(user)
            .await
            .map_err(io::Error::other)?
            .is_some_and(|user| !user.blocked && user.name == name)
            || self
                .user_repo
                .find_user_password_hash(user)
                .await
                .map_err(io::Error::other)?
                .is_none_or(|hash| hash.is_empty())
        {
            return Err(invalid(
                "embedded IdP operator or password verifier is missing or changed",
            ));
        }
        if fresh
            && self
                .key_service
                .key_repo()
                .find_active_entity_root_key(EntityType::User, user)
                .await
                .map_err(io::Error::other)?
                .is_none()
        {
            self.provision_initial_user_root(user, |_, _| Ok(()))
                .await?;
        }
        self.verify_metadata_root(EntityType::User, user, None)
            .await
    }

    /// Checks whether any User key history contradicts fresh setup.
    ///
    /// # Errors
    /// Returns an error if User key history cannot be read.
    pub async fn has_user_key_history(&self, user: Id) -> io::Result<bool> {
        Ok(!self
            .key_service
            .key_repo()
            .list_by_entity_type_and_id(EntityType::User, user)
            .await
            .map_err(io::Error::other)?
            .is_empty())
    }

    /// Creates a metadata-only User root and records its setup evidence.
    ///
    /// # Errors
    /// Returns an error if the metadata write or setup evidence capture fails.
    pub async fn provision_initial_user_root(
        &self,
        user: Id,
        capture: impl FnOnce(&Key, &[DerivationPath]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.key_service
            .create_initial_root_with_capture(
                EntityType::User,
                user,
                "Local User".into(),
                |key, paths| {
                    capture(key, paths).map_err(|error| RepoError::InvalidInput(error.to_string()))
                },
            )
            .await
            .map_err(io::Error::other)?;
        Ok(())
    }

    /// Verifies active metadata and, when supplied, the original captured root and paths.
    /// This operation never creates or repairs a key.
    ///
    /// # Errors
    /// Returns an error if the retained evidence is missing, invalid, or unavailable.
    pub async fn verify_metadata_root(
        &self,
        entity: EntityType,
        id: Id,
        captured: Option<(Id, &[String])>,
    ) -> io::Result<()> {
        let repo = self.key_service.key_repo();
        if let Some((root, paths)) = captured {
            let initial = repo
                .find_by_id(root)
                .await
                .map_err(io::Error::other)?
                .ok_or_else(|| {
                    invalid(
                        "captured root metadata is missing or inactive; explicit recovery required",
                    )
                })?;
            validate_metadata_root(&initial, entity, id)?;
            let expected = KeyService::<K, P>::private_paths(&initial).map_err(io::Error::other)?;
            if !expected
                .iter()
                .map(ToString::to_string)
                .eq(paths.iter().cloned())
            {
                return Err(invalid(
                    "captured root metadata conflicts with retained identity",
                ));
            }
        }
        let active = repo
            .find_active_entity_root_key(entity, id)
            .await
            .map_err(io::Error::other)?
            .ok_or_else(|| {
                invalid("active Principal root is missing; no replacement was created")
            })?;
        validate_metadata_root(&active, entity, id)
    }

    /// Denies reset when private material contradicts metadata-only setup.
    ///
    /// # Errors
    /// Returns an error if private material exists at a checked path or custody cannot confirm its absence.
    pub fn require_metadata_only(
        &self,
        entity: EntityType,
        id: Id,
        paths: &[DerivationPath],
        message: &str,
    ) -> io::Result<()> {
        let namespace = self.key_service.scoped_namespace(entity, id);
        for path in paths {
            if self
                .key_service
                .private_key_repo()
                .load(&namespace, path)
                .map_err(io::Error::other)?
                .is_some()
            {
                return Err(invalid(message));
            }
        }
        Ok(())
    }

    /// Removes Principal key metadata after the setup reset has verified the captured evidence.
    ///
    /// # Errors
    /// Returns an error if the owner cannot delete the retained metadata.
    pub async fn reset_metadata_root(&self, entity: EntityType, id: Id) -> io::Result<()> {
        self.key_service
            .key_repo()
            .delete_by_entity_type_and_id(entity, id)
            .await
            .map_err(io::Error::other)
    }

    /// Prepares a fresh signer. Record the public attempt durably before any private-store write.
    /// A `None` attempt means unexpected private material already exists; it is not replaced.
    ///
    /// # Errors
    /// Returns an error if there is an existing signer, or recording the attempt or writing the signer fails.
    pub fn provision_node_signer(
        &self,
        binding: &NodeSignerBinding,
        record_attempt: impl FnOnce(Option<&JwkPublic>) -> io::Result<()>,
    ) -> io::Result<()> {
        let namespace = self
            .key_service
            .node_namespace(binding.member_id, binding.key_id);
        let store = self.key_service.private_key_repo();
        if store
            .load(&namespace, &DerivationPath::default())
            .map_err(io::Error::other)?
            .is_some()
        {
            record_attempt(None)?;
            return Err(invalid(
                "unexpected existing Node private material contradicts fresh preparation; explicit recovery required",
            ));
        }
        let private: DerivedKey =
            MasterKey::from_entropy(MasterKey::entropy().map_err(io::Error::other)?)
                .map_err(io::Error::other)?
                .into();
        let public = public_jwk(binding, &private).map_err(io::Error::other)?;
        record_attempt(Some(&public))?;
        store.store(&namespace, &private).map_err(io::Error::other)
    }

    /// Verifies an attempted signer against retained public evidence without repairing it.
    ///
    /// # Errors
    /// Returns an error if the signer cannot be read or does not match the recorded public key.
    pub fn verify_prepared_signer(
        &self,
        binding: &NodeSignerBinding,
        expected: &JwkPublic,
    ) -> io::Result<()> {
        let private = self.key_service.private_key_repo().load(&self.key_service.node_namespace(binding.member_id, binding.key_id), &DerivationPath::default())
            .map_err(io::Error::other)?.ok_or_else(|| invalid("attempted Node private signer is missing; explicit recovery required, no signer was recreated"))?;
        let public = public_jwk(binding, &private).map_err(io::Error::other)?;
        if public != *expected {
            return Err(invalid(
                "Node private signer conflicts with captured public material; no signer was changed",
            ));
        }
        Ok(())
    }

    /// Returns public evidence of a local signer that matches current issuer trust.
    ///
    /// # Errors
    /// Returns an error if the issuer key is unavailable or does not match the local signer.
    pub async fn verify_issuer_signer(
        &self,
        binding: &NodeSignerBinding,
        now: i64,
    ) -> io::Result<JwkPublic> {
        self.key_service
            .load_node_signer(binding, self.issuer(), now)
            .await
            .map(JwkPublic::from)
            .map_err(io::Error::other)
    }

    /// Checks reset evidence without exposing private signer material.
    ///
    /// # Errors
    /// Returns an error if custody read fails or retained private material contradicts fresh setup.
    pub fn check_signer_reset(&self, member: Id, key: Id, never_started: bool) -> io::Result<()> {
        let store = self.key_service.private_key_repo();
        let exists = store
            .load(
                &self.key_service.node_namespace(member, key),
                &DerivationPath::default(),
            )
            .map_err(io::Error::other)?
            .is_some();
        if exists && never_started {
            return Err(invalid(
                "unexpected Node private material contradicts never-started inventory",
            ));
        }
        Ok(())
    }

    /// Deletes the retained local signer and confirms the custody store removed it.
    ///
    /// # Errors
    /// Returns an error if custody read, deletion, or verification fails.
    pub fn reset_node_signer(&self, member: Id, key: Id) -> io::Result<()> {
        let store = self.key_service.private_key_repo();
        let namespace = self.key_service.node_namespace(member, key);
        let path = DerivationPath::default();
        if store
            .load(&namespace, &path)
            .map_err(io::Error::other)?
            .is_some()
        {
            store.delete(&namespace, &path).map_err(io::Error::other)?;
            if store
                .load(&namespace, &path)
                .map_err(io::Error::other)?
                .is_some()
            {
                return Err(io::Error::other(
                    "secure-store deletion was not durable; retry local reset",
                ));
            }
        }
        Ok(())
    }
}

fn validate_metadata_root(key: &Key, entity: EntityType, id: Id) -> io::Result<()> {
    let path = key.derivation_path().map_err(io::Error::other)?;
    if id.is_nil()
        || key.id.is_nil()
        || key.entity_id.is_nil()
        || key.entity_type != entity
        || key.entity_id != id
        || key.parent_id.is_some()
        || key.public_jwk.is_some()
        || !key.hardened
        || path.to_string() != key.derivation_path
        || key.derivation_path != Key::build_derivation_path(None, key.derivation_index, true)
    {
        return Err(invalid(
            "invalid Principal metadata-root shape; explicit recovery required",
        ));
    }
    Ok(())
}

#[cfg(feature = "ofdb")]
impl<A, AC, RT, U, G, K, P> OAuth2Service<A, crate::ofdb::DbClientRepo<P>, AC, RT, U, G, K, P>
where
    A: Sync,
    AC: Sync,
    RT: Sync,
    U: Sync,
    G: Sync,
    K: Send + Sync,
    P: PrivateKeyRepo + Send + Sync,
{
    /// Provisions a local Client and records its initial metadata-root evidence.
    /// No secret verifier is returned to the caller.
    ///
    /// # Errors
    /// Returns an error if the registration, persistence, or setup evidence capture fails.
    pub async fn provision_local_client(
        &self,
        request: ClientRegistration,
        capture: impl FnOnce(&Key, &[DerivationPath]) -> io::Result<()> + Send,
    ) -> io::Result<(ClientRegistration, Id)> {
        let client = self
            .client_repo
            .create_client_with_capture(request, true, |key, paths| {
                capture(key, paths).map_err(|error| RepoError::InvalidInput(error.to_string()))
            })
            .await
            .map_err(io::Error::other)?;
        let application = client.application_id;
        Ok((client.into(), application))
    }
}

#[cfg(feature = "ofdb")]
impl<A, C, AC, RT, U, G, P> OAuth2Service<A, C, AC, RT, U, G, crate::ofdb::DbKeyRepo, P>
where
    A: ApplicationRepo + Sync,
    C: ClientRepo + Sync,
    AC: OAuth2AuthorizationCodeRepo + Sync,
    RT: OAuth2RefreshTokenRepo + Sync,
    U: UserRepo + Sync,
    G: OAuth2UserConsentRepo + Sync,
    P: PrivateKeyRepo + Send + Sync,
{
    /// Installs the verified prepared key if the local issuer catalog is empty.
    ///
    /// # Errors
    /// Returns an error if custody does not match or the issuer catalog cannot be read or written.
    pub async fn trust_initial_signer(
        &self,
        binding: &NodeSignerBinding,
        public: &JwkPublic,
    ) -> io::Result<()> {
        let issuer = &self.oauth_config.issuer;
        let keys = self.key_service.key_repo();
        if keys
            .issuer_keys(issuer, 0)
            .await
            .map_err(io::Error::other)?
            .is_empty()
        {
            self.verify_prepared_signer(binding, public)?;
            keys.install_initial_issuer_key(issuer, public)
                .await
                .map_err(io::Error::other)?;
        }
        Ok(())
    }
}
