#![cfg(unix)]

mod owner_composition_tests;
#[path = "owner_boundaries/permission_http_tests.rs"]
mod permission_http_tests;

#[path = "owner_boundaries/residency_http_tests.rs"]
mod residency_http_tests;
mod support;

#[path = "owner_boundaries/native_api_tests.rs"]
mod native_api_tests;

#[path = "owner_boundaries/sql_http_tests.rs"]
mod sql_http_tests;
