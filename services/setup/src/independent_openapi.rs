use utoipa::openapi::{
    OpenApi as Document,
    security::{ApiKey, ApiKeyValue, SecurityScheme},
};
use utoipa::{Modify, ToSchema};

#[derive(ToSchema)]
#[allow(dead_code, reason = "used in OpenAPI schema generation only")]
pub struct OwnerSetupStatus {
    stage: String,
    state: String,
    ready: bool,
    owners: Vec<String>,
}

pub struct SetupSecurity;
impl Modify for SetupSecurity {
    #[allow(
        clippy::renamed_function_params,
        reason = "trait method signature requires this name"
    )]
    fn modify(&self, document: &mut Document) {
        document
            .components
            .as_mut()
            .expect("setup schemas")
            .add_security_scheme(
                "setup_code",
                SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                    "Authorization",
                    "Setup <this owner's host-generated code>; never OAuth or another owner's code",
                ))),
            );
    }
}
#[must_use]
pub fn owner_setup_openapi() -> Document {
    #[allow(clippy::absolute_paths, reason = "internal crate reference")]
    let mut document = crate::independent_create::setup_routes()
        .get_openapi()
        .clone();
    document.info.title = "Owner setup".into();
    SetupSecurity.modify(&mut document);
    document
}

#[cfg(test)]
mod tests {
    #[test]
    fn complete_routes_include_operation_bound_handoffs() {
        let document = super::owner_setup_openapi();
        let paths = document.paths.paths;
        assert_eq!(paths.len(), 8);
        for path in [
            "/setup/owner/status",
            "/setup/owner/admission",
            "/setup/owner/create",
            "/setup/owner/intent",
            "/setup/owner/cancel",
            "/setup/owner/public",
        ] {
            assert!(paths.contains_key(path), "actual public route {path}");
        }
        for path in ["/setup/owner/challenge", "/setup/owner/register"] {
            assert!(
                paths.contains_key(path),
                "worker handoff is part of the contract"
            );
        }
    }
}
