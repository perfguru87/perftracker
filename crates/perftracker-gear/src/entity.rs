//! The tables of PerfTracker. `models.json` has the same ones with more details, see `commands/make.rs`.
//!
//! Each of them has the column `tenant_id`, and every query is limited to the tenants of its `AccessScope`. The users and the
//! sessions have the tables of Django: they are found by a name or by a secret key before the tenant is known

pub mod user {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "auth_user")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub password: String,
        pub last_login: Option<crate::dbtypes::Time>,
        pub is_superuser: bool,
        pub username: String,
        pub first_name: String,
        pub last_name: String,
        pub email: String,
        pub is_staff: bool,
        pub is_active: bool,
        pub date_joined: crate::dbtypes::Time,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod session {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "django_session")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub session_key: String,
        pub session_data: String,
        pub expire_date: crate::dbtypes::Time,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod group {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "auth_group")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod group_permission {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "auth_group_permissions")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub group_id: i32,
        pub permission_id: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod permission {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "auth_permission")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub content_type_id: i32,
        pub codename: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod user_group {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "auth_user_groups")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub user_id: i32,
        pub group_id: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod user_permission {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "auth_user_user_permissions")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub user_id: i32,
        pub permission_id: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod content_type {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "django_content_type")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub app_label: String,
        pub model: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod log_entry {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "django_admin_log")]
    #[secure(unrestricted)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub action_time: crate::dbtypes::Time,
        pub object_id: Option<String>,
        pub object_repr: String,
        pub action_flag: i16,
        pub change_message: String,
        pub content_type_id: Option<i32>,
        pub user_id: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod artifact_link {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_artifactlinkmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub linked_uuid: crate::dbtypes::Uuid,
        pub deleted: bool,
        pub artifact_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod artifact_log_errors {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_artifactlogerrorsmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub artifact_id: i32,
        pub uploaded_dt: crate::dbtypes::Time,
        pub times: Vec<u8>,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod artifact {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_artifactmetamodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub uuid: crate::dbtypes::Uuid,
        pub filename: String,
        pub description: String,
        pub mime: String,
        pub deleted: bool,
        pub uploaded_dt: crate::dbtypes::Time,
        pub ttl_days: i32,
        pub deleted_dt: Option<crate::dbtypes::Time>,
        pub expires_dt: crate::dbtypes::Time,
        pub size: i32,
        pub compression: bool,
        pub inline: bool,
        pub kind: String,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod comparison {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_comparisonmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub title: String,
        pub author: Option<String>,
        pub updated: crate::dbtypes::Time,
        pub is_public: bool,
        pub charts_type: i32,
        pub tables_type: i32,
        pub tests_type: i32,
        pub values_type: i32,
        pub project_id: i32,
        pub deleted: bool,
        #[sea_orm(column_name = "_job_ids")]
        pub job_ids: String,
        pub baseline_id: Option<i32>,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod comparison_job {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_comparisonmodel__jobs")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub comparisonmodel_id: i32,
        pub jobmodel_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod env_node {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_envnodemodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub uuid: crate::dbtypes::Uuid,
        pub version: String,
        pub ip: String,
        pub hostname: String,
        pub params: Option<String>,
        pub cpus: Option<i32>,
        pub ram_mb: Option<i32>,
        pub disk_gb: Option<i32>,
        pub links: String,
        pub hw_chassis_id: Option<i32>,
        pub job_id: i32,
        pub node_type_id: Option<i32>,
        pub parent_id: Option<i32>,
        pub cpus_topology: Option<String>,
        pub hw_node_id: Option<i32>,
        pub disk_iops: Option<i32>,
        pub disk_mbps: Option<i32>,
        pub disk_read_iops: Option<i32>,
        pub disk_write_iops: Option<i32>,
        pub software: Json,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod env_node_type {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_envnodetypemodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub css: Option<String>,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod hw_chassis {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_hwchassismodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub model: Option<String>,
        pub hw_uuid: Option<String>,
        pub serial_num: Option<String>,
        pub numa_nodes: Option<i32>,
        pub ram_info: Option<String>,
        pub cpu_info: String,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod lock {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_hwfarmnodelockmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub title: String,
        pub owner: String,
        pub begin: crate::dbtypes::Time,
        pub end: Option<crate::dbtypes::Time>,
        pub manual: bool,
        pub deleted: bool,
        pub planned_dur_hrs: i32,
        pub lock_type_id: Option<i32>,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod lock_host {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_hwfarmnodelockmodel_hw_nodes")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub hwfarmnodelockmodel_id: i32,
        pub hwfarmnodemodel_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod lock_type {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_hwfarmnodelocktypemodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub bg_color: String,
        pub fg_color: String,
        pub order: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod host {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_hwfarmnodemodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub hostname: String,
        pub hidden: bool,
        pub order: i32,
        pub ssh_user: String,
        pub ssh_passwd: String,
        pub ipmi_ip: String,
        pub ipmi_user: String,
        pub ipmi_passwd: String,
        pub icon_url: String,
        pub dashboard: String,
        pub details_url: String,
        pub notes: String,
        pub description: String,
        pub inv_id: String,
        pub phys_location: String,
        pub vendor: String,
        pub model: String,
        pub os: String,
        pub cpus_count: Option<i32>,
        pub ram_gb: Option<f64>,
        pub network_gbs: Option<f64>,
        pub storage_tb: Option<f64>,
        pub cpu_info: String,
        pub ram_info: String,
        pub network_info: String,
        pub storage_info: String,
        pub cpu_score_up: Option<f64>,
        pub ram_score_up: Option<f64>,
        pub disk_score_up: Option<f64>,
        pub network_score_up: Option<f64>,
        pub storage_flush_per_sec_up: Option<i32>,
        pub locked_by_id: Option<i32>,
        pub ip: String,
        pub numa_nodes: Option<i32>,
        pub cpu_score_smp: Option<f64>,
        pub disk_score_smp: Option<f64>,
        pub network_score_smp: Option<f64>,
        pub ram_score_smp: Option<f64>,
        pub storage_flush_per_sec_smp: Option<i32>,
        pub purpose: Option<String>,
        pub hw_uuid: Option<crate::dbtypes::Uuid>,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod host_project {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_hwfarmnodemodel_projects")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub hwfarmnodemodel_id: i32,
        pub projectmodel_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod job {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_jobmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub title: String,
        pub cmdline: Option<String>,
        pub uuid: crate::dbtypes::Uuid,
        pub suite_name: String,
        pub suite_ver: String,
        pub lib_ver: String,
        pub suite_info: Option<Json>,
        pub author: Option<String>,
        pub product_name: Option<String>,
        pub product_ver: Option<String>,
        pub begin: Option<crate::dbtypes::Time>,
        pub end: Option<crate::dbtypes::Time>,
        #[sea_orm(column_type = "custom(\"interval\")", select_as = "text", save_as = "interval")]
        pub duration: String,
        pub upload: crate::dbtypes::Time,
        pub links: Option<String>,
        pub tests_total: i32,
        pub tests_completed: i32,
        pub tests_failed: i32,
        pub tests_errors: i32,
        pub tests_warnings: i32,
        pub project_id: i32,
        pub deleted: bool,
        pub regression_linked_id: Option<i32>,
        pub regression_original_id: Option<i32>,
        pub testcases_total: i32,
        pub testcases_errors: i32,
        pub eta: Option<f64>,
        pub heartbeat: Option<crate::dbtypes::Time>,
        pub heartbeat_session: Option<crate::dbtypes::Uuid>,
        pub progress_done: Option<f64>,
        pub progress_total: Option<f64>,
        pub status: String,
        pub status_msg: String,
        pub planned_tests: Json,
        pub current_test: Option<Json>,
        pub env_charts: Option<Json>,
        pub env_profile: Option<Json>,
        pub deployment: Option<Json>,
        pub volume: Option<Json>,
        pub can_stop: bool,
        pub stop_request: Option<Json>,
        pub can_pause: bool,
        pub pause_request: Option<Json>,
        pub dashboards: Option<Json>,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod dashboard {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_dashboardmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub uid: String,
        pub title: String,
        pub content: String,
        pub hash: String,
        pub pushed: String,
        pub error: String,
        pub updated: crate::dbtypes::Time,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod job_config {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_jobconfigmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub component: String,
        pub name: String,
        pub source: String,
        pub node: Option<crate::dbtypes::Uuid>,
        pub file: Option<crate::dbtypes::Uuid>,
        pub fingerprint: String,
        pub total: i32,
        pub changed: i32,
        pub settings: Json,
        pub job_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod job_output {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_joboutputmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub seq: i32,
        pub stream: String,
        pub time: crate::dbtypes::Time,
        pub text: String,
        pub end: i64,
        pub job_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod run_lock {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_runlockmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub scope: String,
        pub key: String,
        pub name: String,
        pub job_uuid: crate::dbtypes::Uuid,
        pub title: String,
        pub begin: crate::dbtypes::Time,
        pub heartbeat: crate::dbtypes::Time,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod chart_settings {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_chartsettingsmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub scope: String,
        pub key: String,
        pub settings: Json,
        pub author: String,
        pub updated: crate::dbtypes::Time,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod note {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_notemodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub project_id: Option<i32>,
        pub suite: String,
        pub job_id: Option<i32>,
        pub group: String,
        pub tag: String,
        pub category: String,
        pub text: String,
        pub author: String,
        pub source: String,
        pub created: crate::dbtypes::Time,
        pub updated: crate::dbtypes::Time,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod problem {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_problemmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub kind: String,
        pub status: String,
        pub title: String,
        pub description: String,
        pub links: Json,
        pub author: String,
        pub created: crate::dbtypes::Time,
        pub updated: crate::dbtypes::Time,
        pub project_id: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod problem_test {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_problemtestmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub group: String,
        pub tag: String,
        pub job_id: i32,
        pub problem_id: i32,
        pub tenant_id: Uuid,
        pub reason: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod project {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_projectmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub name: String,
        pub description: String,
        pub nav_prio: i32,
        pub nav_visible: bool,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod regression {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_regressionmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub title: String,
        pub tag: String,
        pub deleted: bool,
        pub first_job_id: Option<i32>,
        pub last_job_id: Option<i32>,
        pub project_id: i32,
        pub jobs: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod test_group {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_testgroupmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub tag: String,
        pub title: String,
        pub glyphicon: String,
        pub icon: String,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod test {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_testmodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub seq_num: i32,
        pub uuid: crate::dbtypes::Uuid,
        pub tag: String,
        pub binary: String,
        pub cmdline: String,
        pub group: String,
        pub description: String,
        pub scores: String,
        pub scores_rejected: i32,
        pub deviations: String,
        pub deviations_rejected: i32,
        pub category: String,
        pub metrics: String,
        pub links: String,
        pub less_better: bool,
        pub expected: String,
        pub threshold: Option<f64>,
        pub strict: bool,
        pub tolerance: Option<f64>,
        pub score_limit: Option<f64>,
        pub style: Option<Json>,
        pub speedup: Option<Json>,
        pub expectations: Option<Json>,
        pub rules: Option<Json>,
        pub background_load: Option<Json>,
        pub errors: i32,
        pub warnings: i32,
        pub begin: Option<crate::dbtypes::Time>,
        pub end: Option<crate::dbtypes::Time>,
        pub loops: Option<i32>,
        #[sea_orm(column_type = "custom(\"interval\")", select_as = "text", save_as = "interval")]
        pub duration: String,
        pub status: String,
        pub avg_score: Option<f64>,
        pub min_score: Option<f64>,
        pub max_score: Option<f64>,
        pub avg_dev: Option<f64>,
        pub min_dev: Option<f64>,
        pub max_dev: Option<f64>,
        pub job_id: i32,
        pub samples: i32,
        pub avg_plusmin: Option<f64>,
        pub max_plusmin: Option<f64>,
        pub min_plusmin: Option<f64>,
        pub attribs: String,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

pub mod train_data {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_traindatamodel")]
    #[secure(tenant_col = "tenant_id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i32,
        pub data: String,
        pub fails: Option<String>,
        pub less_better: String,
        pub function_type: Option<i32>,
        pub outliers: Option<i32>,
        pub deviation: Option<i32>,
        pub anomaly: Option<i32>,
        pub job_id: i32,
        pub section_id: i32,
        pub chart_is_ok: i32,
        pub tenant_id: Uuid,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The tenants that this server knows. It is not a table of Django
pub mod tenant {
    use sea_orm::entity::prelude::*;
    use toolkit_db::secure::Scopable;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel, Scopable)]
    #[sea_orm(table_name = "perftracker_tenant")]
    #[secure(tenant_col = "id", no_resource, no_owner, no_type)]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: Uuid,
        pub name: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
