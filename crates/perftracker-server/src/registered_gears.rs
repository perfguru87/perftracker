//! A gear registers itself when its crate is linked, so every crate must be used here
use api_gateway as _;
use authn_resolver as _;
use authz_resolver as _;
use cluster as _;
use event_broker as _;
use license_resolver as _;
use perftracker as _;
use pt_bench as _;
use service_discovery as _;
use single_tenant_tr_plugin as _;
use static_authn_plugin as _;
use static_authz_plugin as _;
use static_license_plugin as _;
use tenant_resolver as _;
use types_registry as _;
