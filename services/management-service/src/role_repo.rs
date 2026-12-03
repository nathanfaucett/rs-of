use alloc::vec::Vec;

use of_model::id::Id;

use of_model::idp::model::permission::Permission;

use of_model::idp::model::role::Role;

use of_model::management_error::ManagementResult;

pub trait RoleRepo {
    fn upgrade_storage_catalog_permission(
        &self,
        management_application: Id,
    ) -> impl Future<Output = ManagementResult<()>>;

    fn installation_policy_application(&self) -> impl Future<Output = ManagementResult<Id>>;

    fn list_roles(
        &self,
        application_id: Id,
        offset: u32,
        limit: u32,
    ) -> impl Future<Output = ManagementResult<Vec<Role>>>;

    fn create_role(
        &self,
        application_id: Id,
        name: &str,
        description: Option<&str>,
    ) -> impl Future<Output = ManagementResult<Role>>;

    fn update_role(&self, role: Role) -> impl Future<Output = ManagementResult<Role>>;

    fn find_role_by_id(
        &self,
        application_id: Id,
        role_id: Id,
    ) -> impl Future<Output = ManagementResult<Option<Role>>>;

    fn delete_role_by_id(
        &self,
        application_id: Id,
        role_id: Id,
    ) -> impl Future<Output = ManagementResult<()>>;

    fn add_role_to_user(
        &self,
        application_id: Id,
        user_id: Id,
        role_id: Id,
    ) -> impl Future<Output = ManagementResult<()>>;

    fn remove_role_from_user(
        &self,
        application_id: Id,
        user_id: Id,
        role_id: Id,
    ) -> impl Future<Output = ManagementResult<()>>;

    fn list_user_roles(
        &self,
        application_id: Id,
        user_id: Id,
    ) -> impl Future<Output = ManagementResult<Vec<Role>>>;

    fn list_user_roles_across_applications(
        &self,
        user_id: Id,
    ) -> impl Future<Output = ManagementResult<Vec<Role>>>;

    fn list_user_permissions(
        &self,
        application_id: Id,
        user_id: Id,
    ) -> impl Future<Output = ManagementResult<Vec<Permission>>>;

    fn has_user_application_permission(
        &self,
        user_id: Id,
        application_id: Id,
        permission_name: &str,
    ) -> impl Future<Output = ManagementResult<bool>>;
}
