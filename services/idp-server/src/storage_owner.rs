use of_model::idp::contract::{
    error_code::ErrorCode, error_response::ErrorResponse,
    introspection_response::IntrospectionResponse,
};
use of_model::storage::resource_catalog::ResourceKind;

use crate::router::{
    middleware::authorization::authorize_bearer_any_principal, state::RouterState,
};

pub(crate) async fn authorize_storage_bearer(
    state: &RouterState,
    bearer: &str,
) -> Result<IntrospectionResponse, ErrorResponse> {
    let inspected = authorize_bearer_any_principal(state, bearer).await?;
    if ![
        ResourceKind::Sql,
        ResourceKind::Kv,
        ResourceKind::FileSystem,
    ]
    .iter()
    .any(|kind| kind.storage_audience() == inspected.claims.aud)
    {
        return Err(ErrorResponse::new(ErrorCode::NotAuthorized));
    }

    Ok(IntrospectionResponse {
        claims: inspected.claims,
        application_id: inspected.application_id.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use of_model::contract::authorization_details::{
        AuthorizationDetail, StorageAuthorizationAction, StorageAuthorizationDetail,
    };

    use super::authorize_storage_bearer;
    use crate::owner_test_fixture::{owner_fixture, user_token, user_token_with_details};

    #[tokio::test]
    async fn storage_owner_accepts_kv_exchange_with_requested_actions() {
        let fixture = owner_fixture().await;
        let details = Some(vec![AuthorizationDetail::Storage(
            StorageAuthorizationDetail {
                actions: vec![StorageAuthorizationAction::Read],
            },
        )]);
        let token = user_token_with_details(&fixture, "storage:kv", details.clone()).await;
        let inspected = authorize_storage_bearer(&fixture.state, &token)
            .await
            .expect("issued KV access token");
        assert_eq!(inspected.claims.aud, "storage:kv");
        assert_eq!(inspected.claims.resource.as_deref(), Some("storage:kv"));
        assert_eq!(inspected.claims.sub, fixture.owner.to_string());
        assert_eq!(inspected.claims.authorization_details, details);

        let other = user_token(&fixture, "storage:other").await;
        assert!(
            authorize_storage_bearer(&fixture.state, &other)
                .await
                .is_err()
        );
        fixture.server.endpoint().close().await;
        let root = fixture.root.clone();
        drop(fixture);
        std::fs::remove_dir_all(root).expect("remove isolated owner fixture");
    }
}
